//! Unattended self-tests (with the screen locked nothing is visible; these verify the logic and that the render code doesn't panic).
//!
//! - `MAKIT_NATIVE_SELFTEST=layout`: wait for the session list to load, then with real keystrokes (`window.dispatch_keystroke`,
//!   through the whole shortcut table) open tabs, split left/right, split top/bottom, switch tabs, move between panes geometrically, maximize / restore, close a tab,
//!   then resume the first session from the sidebar (if any); print a layout summary at each step, then save and quit.
//! - `MAKIT_NATIVE_SELFTEST=sidebar`: sidebar (package B) keys / grouping / performance self-test, see `sidebar/selftest.rs`.
//! - `MAKIT_NATIVE_SELFTEST=workspace`: self-test of workspace package C, see `workspace/selftest.rs`.
//! - `MAKIT_NATIVE_SELFTEST=logging`: logging (#254) end to end: write a log line containing the home path, really panic in a child thread, then read the log file back to check it was written / redacted / the panic recorded.
//! - `MAKIT_NATIVE_SELFTEST=window`: window position / size (#256 A7): print the window position and size after opening; `MAKIT_SELFTEST_RESIZE=WxH` resizes once more, then quits normally (going through the save logic).
//! - `MAKIT_NATIVE_SELFTEST=restore`: after startup print the restored layout summary and quit (paired with the previous step to verify the layout is saved / restored).
//!
//! Use with `MAKIT_NATIVE_FORCE_DRAW=1` (forces GPUI to draw every frame while locked) and `MAKIT_NATIVE_DUMP=<file>` (terminal grid dump).
//! Every output line starts with `[selftest]` and the run ends with `[selftest] 通过` (pass) / `[selftest] 失败：…` (fail).

use std::time::Duration;

use gpui::{App, AppContext, Entity, Keystroke, WindowHandle};

use crate::app::Root;
use crate::state::AppState;
use crate::workspace::model::{collect_containers, LayoutNode};

/// Layout summary: `V(C[t,t*] | H(C[t] / C[t]))`; `*` is the active tab, `!` the active pane, `^` maximized
pub fn summary(s: &AppState) -> String {
    fn node(n: &LayoutNode, active: &str, max: Option<&str>) -> String {
        match n {
            LayoutNode::Container(c) => {
                let tabs: Vec<String> = c.tabs.iter().map(|t| format!("{:?}{}", t.kind, if t.id == c.active_tab_id { "*" } else { "" })).collect();
                format!("C{}{}[{}]", if c.id == active { "!" } else { "" }, if Some(c.id.as_str()) == max { "^" } else { "" }, tabs.join(","))
            }
            LayoutNode::Split(sp) => {
                let (op, sep) = if sp.dir == crate::workspace::model::Dir::V { ("V", " | ") } else { ("H", " / ") };
                format!("{op}({}{sep}{})", node(&sp.a, active, max), node(&sp.b, active, max))
            }
        }
    }
    let w = &s.workspace.state;
    node(&w.root, &w.active_container_id, w.maximized_container_id.as_deref())
}

/// `MAKIT_NATIVE_SELFTEST=logging`: really go through "write log -> redact -> panic written to disk", then read the log file back and check
fn logging_selftest() -> Vec<String> {
    let mut fails = Vec::new();
    let home = dirs::home_dir().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
    log::warn!(target: "selftest", "读 {home}/.claude/x.json 失败（这行用来检查家目录会被替换成 ~）");
    let _ = std::thread::spawn(|| panic!("日志自检：故意 panic")).join();
    let text = crate::logging::log_dir()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "log"))
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect::<String>();
    let mut check = |ok: bool, what: &str| {
        eprintln!("[selftest] {} {what}", if ok { "✓" } else { "✗" });
        if !ok {
            fails.push(what.to_string());
        }
    };
    check(!text.is_empty(), "日志文件写出来了（~/.claude/makit/logs/makit.<日期>.log）");
    check(text.contains("启动："), "有启动横幅（版本 + 系统）");
    check(text.contains("读 ~/.claude/x.json 失败"), "家目录被替换成 ~");
    check(!home.is_empty() && !text.contains(&home), "日志里任何地方都没有家目录原文");
    check(text.contains("panic：日志自检：故意 panic"), "panic 落盘了，带消息");
    check(text.contains("selftest.rs"), "panic 带位置");
    fails
}

pub fn run(mode: String, handle: WindowHandle<Root>, state: Entity<AppState>, cx: &mut App) {
    if mode == "window" {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_millis(1200)).await;
            let report = |label: &str, cx: &mut gpui::AsyncApp| {
                let _ = handle.update(cx, |_, window, _| {
                    let b = window.bounds();
                    eprintln!(
                        "[selftest] window {label} x={:.0} y={:.0} w={:.0} h={:.0} maximized={}",
                        f32::from(b.origin.x),
                        f32::from(b.origin.y),
                        f32::from(b.size.width),
                        f32::from(b.size.height),
                        matches!(window.window_bounds(), gpui::WindowBounds::Maximized(_))
                    );
                });
            };
            report("打开后", cx);
            if let Some((w, h)) = std::env::var("MAKIT_SELFTEST_RESIZE").ok().and_then(|v| {
                let (w, h) = v.split_once('x')?;
                Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
            }) {
                let _ = handle.update(cx, |_, window, _| window.resize(gpui::size(gpui::px(w), gpui::px(h))));
                cx.background_executor().timer(Duration::from_millis(600)).await;
                report("改大小后", cx);
            }
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
        return;
    }
    if mode == "logging" {
        let fails = logging_selftest();
        if fails.is_empty() {
            eprintln!("[selftest] 通过");
        } else {
            eprintln!("[selftest] 失败：{}", fails.join("；"));
        }
        cx.quit();
        return;
    }
    // Sidebar B: `MAKIT_NATIVE_SELFTEST=sidebar` (see sidebar/selftest.rs)
    // Whether Chinese gets drawn as other glyphs in the monospace font (#239 garbled text): shape the same text once with "Menlo only" and once with mono_font,
    // print the font and glyph ids of each run, and compare with the glyph ids from shaping with PingFang directly
    if mode == "fonts" {
        let _ = handle.update(cx, |_, window, _| {
            let ts = window.text_system().clone();
            let text = "重建原目录";
            let shape = |f: gpui::Font| {
                let run = gpui::TextRun { len: text.len(), font: f, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
                let l = ts.layout_line(text, gpui::px(12.0), &[run], None);
                l.runs
                    .iter()
                    .map(|r| {
                        let fam = format!("{:?}:{}", r.font_id, ts.get_font_for_id(r.font_id).map(|f| f.family.to_string()).unwrap_or_default());
                        let ids: Vec<String> = r.glyphs.iter().map(|g| format!("{:?}", g.id)).collect();
                        format!("{fam}{ids:?}")
                    })
                    .collect::<Vec<_>>()
                    .join(" + ")
            };
            eprintln!("[selftest] 只有 Menlo      : {}", shape(gpui::font("Menlo")));
            eprintln!("[selftest] mono_font       : {}", shape(crate::overlays::style::mono_font()));
            eprintln!("[selftest] 直接用 PingFang SC: {}", shape(gpui::font("PingFang SC")));
            eprintln!("[selftest] 终端字体 text_font: {}", shape(crate::terminal::text_font(window)));
            let mut jb = gpui::font("JetBrains Mono");
            eprintln!("[selftest] 只有 JetBrains Mono: {}", shape(jb.clone()));
            jb.fallbacks = Some(gpui::FontFallbacks::from_fonts(vec!["PingFang SC".into()]));
            eprintln!("[selftest] JetBrains+苹方   : {}", shape(jb));
            // Verdict: the UI monospace font must shape exactly like the terminal font (Chinese in the terminal is correct on real hardware, so it is the reference)
            let (ui, term) = (shape(crate::overlays::style::mono_font()), shape(crate::terminal::text_font(window)));
            if ui == term {
                eprintln!("[selftest] 通过：mono_font 和终端字体一致");
            } else {
                eprintln!("[selftest] 失败：mono_font 和终端字体不一致：{ui} ≠ {term}");
            }
            for fam in ["Menlo", "JetBrains Mono", "PingFang SC", "PingFang TC", "Hiragino Sans", "Apple SD Gothic Neo", ".AppleSystemUIFont"] {
                eprintln!("[selftest] 字体编号 {fam:20} = {:?}", ts.resolve_font(&gpui::font(fam)));
            }
        });
        cx.quit();
        return;
    }
    if mode == "sidebar" {
        crate::sidebar::selftest::run(handle, state, cx);
        return;
    }
    // Overlays (package D) own self-test (overlays/selftest.rs)
    if mode == "overlays" {
        return crate::overlays::selftest::run(handle, state, cx);
    }
    #[cfg(unix)]
    if mode == "notify" {
        return crate::notify::selftest::run(handle.into(), state, cx);
    }
    // Self-test of workspace package C (title bar / flash badge / dividers / context menu / maximize)
    if mode == "workspace" {
        if let Ok(ws) = handle.read_with(cx, |root, _| root.workspace_view()) {
            crate::workspace::selftest::run(handle, state, ws, cx);
        }
        return;
    }
    cx.spawn(async move |cx| {
        let ex = cx.background_executor().clone();
        let pause = move |ms| ex.timer(Duration::from_millis(ms));
        // Wait for the session list
        for _ in 0..600 {
            pause(100).await;
            if cx.read_entity(&state, |s, _| s.loaded).unwrap_or(false) {
                break;
            }
        }
        let print = |cx: &mut gpui::AsyncApp, step: &str| {
            let line = cx.read_entity(&state, |s, _| format!("{}（{} 个会话）", summary(s), s.sessions.len())).unwrap_or_default();
            eprintln!("[selftest] {step}：{line}");
            line
        };
        let press = |cx: &mut gpui::AsyncApp, keys: &str| {
            let ks = Keystroke::parse(keys).expect("键位写错了");
            // Use AnyWindowHandle: a typed handle's update holds the Root entity for the whole closure,
            // so a redraw triggered mid-dispatch (which updates Root) panics with "already being updated"
            let any: gpui::AnyWindowHandle = handle.into();
            let _ = cx.update_window(any, |_, window, cx| window.dispatch_keystroke(ks, cx));
        };
        let mut failures: Vec<String> = Vec::new();
        if mode == "restore" {
            pause(1500).await;
            print(cx, "恢复出来的布局");
        } else {
            print(cx, "初始");
            let steps: [(&str, &str); 11] = [
                ("cmd-t", "⌘T 新建标签"),
                ("cmd-t", "⌘T 再建一个"),
                ("cmd-d", "⌘D 左右分屏"),
                ("cmd-shift-d", "⌘⇧D 上下分屏"),
                ("alt-cmd-left", "⌥⌘← 切到左边"),
                ("cmd-1", "⌘1 第一个标签"),
                ("ctrl-tab", "⌃Tab 下一个标签"),
                ("alt-cmd-enter", "⌥⌘↩ 最大化"),
                ("alt-cmd-right", "⌥⌘→ 最大化时切 pane（放大跟着走）"),
                ("alt-cmd-enter", "⌥⌘↩ 还原"),
                ("cmd-w", "⌘W 关当前标签"),
            ];
            let mut last = String::new();
            for (keys, name) in steps {
                press(cx, keys);
                pause(700).await;
                let now = print(cx, name);
                if now == last && keys != "cmd-1" {
                    failures.push(format!("{name} 没有改变布局"));
                }
                last = now;
            }
            let first = cx.read_entity(&state, |s, _| s.sessions.first().map(|m| m.session_id.clone())).ok().flatten();
            if let Some(sid) = first {
                let _ = state.update(cx, |s, cx| {
                    let m = s.session(&sid).cloned().expect("刚读到的会话");
                    s.workspace.open_session(&m.session_id, &m.short_id, &m.cwd, None, None, None);
                    s.workspace_changed(cx);
                });
                pause(1500).await;
                print(cx, "恢复第一个会话");
            }
            let tabs = cx.read_entity(&state, |s, _| collect_containers(&s.workspace.state.root).iter().map(|c| c.tabs.len()).sum::<usize>()).unwrap_or(0);
            if tabs < 3 {
                failures.push(format!("最后只剩 {tabs} 个标签，预期至少 3 个"));
            }
        }
        let _ = cx.read_entity(&state, |s, _| s.flush());
        if failures.is_empty() {
            eprintln!("[selftest] 通过");
        } else {
            eprintln!("[selftest] 失败：{}", failures.join("；"));
        }
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

// ---- Frame time stats (recorded only in the MAKIT_NATIVE_FORCE_DRAW forced draw loop; self-tests use it to measure "how long each frame takes during an animation") ----

static FRAME_MS: std::sync::Mutex<Vec<f64>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn record_frame(ms: f64) {
    if let Ok(mut v) = FRAME_MS.lock() {
        v.push(ms);
    }
}

/// Take and clear the frame times collected so far; returns (frame count, mean ms, p95 ms, max ms)
pub(crate) fn take_frame_stats() -> (usize, f64, f64, f64) {
    let mut v = FRAME_MS.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default();
    if v.is_empty() {
        return (0, 0.0, 0.0, 0.0);
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let avg = v.iter().sum::<f64>() / v.len() as f64;
    (v.len(), avg, v[(v.len() * 95 / 100).min(v.len() - 1)], *v.last().unwrap())
}
