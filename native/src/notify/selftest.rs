//! `MAKIT_NATIVE_SELFTEST=notify`: unattended self-test of the notification chain (works with the screen locked).
//!
//! **Must run with a fake HOME** (the hook socket is at `$HOME/.claude/makit/hook.sock`; under the real HOME it would steal the hook from the makit in use):
//! ```sh
//! mkdir -p /tmp/mke/h && env -u ZDOTDIR HOME=/tmp/mke/h MAKIT_NATIVE_SELFTEST=notify MAKIT_NATIVE_FORCE_DRAW=1 target/debug/makit-native
//! ```
//! Writes real Claude Code hook JSON into the hook socket and walks through: classify -> dedup -> record -> unread count / Dock badge ->
//! ⌘I opens the drawer, ↓ / Esc / Enter keys -> jump -> UserPromptSubmit clears -> a session being watched only flashes without a record -> save.
//! A bare binary has no app identity and sends no system banner (the log has a "banner not sent" line).

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use gpui::{AnyWindowHandle, App, AppContext, AsyncApp, Entity, Keystroke};

use crate::state::AppState;

use super::center::Notifier;
use super::model::Kind;

const A: &str = "selftest-aaaaaaaa-0000";
const B: &str = "selftest-bbbbbbbb-0000";
const C: &str = "selftest-cccccccc-0000";

fn send_hook(line: String) -> Result<String, String> {
    let path = makit_core::hook::socket_path().ok_or("没有 HOME")?;
    let mut s = UnixStream::connect(&path).map_err(|e| format!("连不上 {}：{e}", path.display()))?;
    s.write_all(line.as_bytes()).and_then(|_| s.write_all(b"\n")).map_err(|e| e.to_string())?;
    s.shutdown(std::net::Shutdown::Write).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    s.read_to_string(&mut reply).map_err(|e| e.to_string())?;
    Ok(reply)
}

pub fn run(window: AnyWindowHandle, state: Entity<AppState>, cx: &mut App) {
    let home = std::env::var("HOME").unwrap_or_default();
    if !home.starts_with("/tmp/") && !home.starts_with("/private/tmp/") {
        eprintln!("[selftest] 失败：notify 自检必须用假 HOME（/tmp/...），现在是 {home} —— 真 HOME 下会抢走正在用的 makit 的 hook");
        cx.quit();
        return;
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        let ex = cx.background_executor().clone();
        let pause = |ms| ex.timer(Duration::from_millis(ms));
        for _ in 0..600 {
            pause(100).await;
            if cx.read_entity(&state, |s, _| s.loaded).unwrap_or(false) {
                break;
            }
        }
        pause(500).await;
        let Ok(n) = cx.update(|cx| Notifier::global(cx)) else { return };
        let mut fails: Vec<String> = Vec::new();
        let mut check = |ok: bool, what: &str| {
            eprintln!("[selftest] {} {what}", if ok { "✓" } else { "✗" });
            if !ok {
                fails.push(what.to_string());
            }
        };
        let hook = |ex: &gpui::BackgroundExecutor, v: serde_json::Value| {
            let line = v.to_string();
            ex.spawn(async move { send_hook(line) })
        };
        let press = |cx: &mut AsyncApp, keys: &str| {
            let ks = Keystroke::parse(keys).expect("键位写错了");
            let _ = cx.update_window(window, |_, w, cx| w.dispatch_keystroke(ks, cx));
        };
        // Opening the drawer = clicking the bell. ⌘I is not used: with F0's skeleton empty workspace nothing in the window has focus, so GPUI dispatches no keys
        // (F0's own layout self-test is stuck on the same thing); the ⌘I "close" while the drawer has focus is tested separately below with key presses
        let open = |cx: &mut AsyncApp| {
            let n = n.clone();
            let _ = cx.update_window(window, |_, w, cx| n.update(cx, |x, cx| x.open(w, cx)));
        };
        let snap = |cx: &mut AsyncApp| {
            cx.read_entity(&n, |x, _| (x.book.records.clone(), x.unread_count(), x.open, x.selected, x.flash_seq)).unwrap()
        };

        // 1. Waiting for approval: hook arrives -> one unread
        let r = hook(&ex, serde_json::json!({"hook_event_name":"Notification","session_id":A,"notification_type":"permission_prompt","message":"Claude needs your permission to use Bash"})).await;
        check(r.as_deref() == Ok("{}\n"), &format!("hook 回 {{}}（{r:?}）"));
        pause(400).await;
        let (recs, unread, ..) = snap(cx);
        check(recs.len() == 1 && recs[0].kind == Kind::NeedsPermission && unread == 1, &format!("等审批进中心、未读 1（{} 条，未读 {unread}）", recs.len()));

        // 2. The same event reported again: no duplicate
        let _ = hook(&ex, serde_json::json!({"hook_event_name":"Notification","session_id":A,"notification_type":"permission_prompt","message":"Claude needs your permission to use Bash"})).await;
        pause(300).await;
        let (recs, unread, ..) = snap(cx);
        check(recs.len() == 1 && unread == 1, "同一件事不重复记");

        // 3. Completed (with original words)
        let _ = hook(&ex, serde_json::json!({"hook_event_name":"Stop","session_id":B,"stop_hook_active":false,"last_assistant_message":"改好了"})).await;
        // A Stop with background tasks still running does not count as completed
        let _ = hook(&ex, serde_json::json!({"hook_event_name":"Stop","session_id":C,"background_tasks":[{"id":"x"}]})).await;
        pause(400).await;
        let (recs, unread, ..) = snap(cx);
        check(recs.len() == 2 && recs[0].session_id == B && recs[0].kind == Kind::TurnComplete && unread == 2, "已完成进中心、最新在前；有后台任务的 Stop 不记");

        // 4. Open the drawer, the first unread is highlighted by default; ↓ wraps; Esc closes; ⌘I closes
        open(cx);
        pause(300).await;
        let (_, _, is_open, sel, _) = snap(cx);
        check(is_open && sel == Some(0), &format!("打开、高亮第一条未读（open={is_open} sel={sel:?}）"));
        press(cx, "down");
        pause(150).await;
        check(snap(cx).3 == Some(1), "↓ 下一条");
        press(cx, "down");
        pause(150).await;
        check(snap(cx).3 == Some(0), "↓ 到底循环回第一条");
        press(cx, "up");
        pause(150).await;
        check(snap(cx).3 == Some(1), "↑ 循环到最后一条");
        press(cx, "escape");
        pause(200).await;
        check(!snap(cx).2, "Esc 关闭");
        open(cx);
        pause(300).await;
        press(cx, "cmd-i");
        pause(200).await;
        check(!snap(cx).2, "抽屉开着时 ⌘I 关闭");

        // 5. Open again, Enter: mark read + jump (session in no tab -> sidebar locate event) + close
        open(cx);
        pause(300).await;
        press(cx, "enter");
        pause(300).await;
        let (recs, unread, is_open, ..) = snap(cx);
        check(!is_open && recs.iter().find(|r| r.session_id == B).is_some_and(|r| r.read) && unread == 1, &format!("Enter 已读并关闭（未读 {unread}）"));

        // 6. The user keeps talking in the terminal (UserPromptSubmit) -> clears A
        let _ = hook(&ex, serde_json::json!({"hook_event_name":"UserPromptSubmit","session_id":A,"prompt":"好"})).await;
        pause(300).await;
        check(snap(cx).1 == 0, "UserPromptSubmit 清除，未读 0");

        // 7. A session being watched enters a wait: only flash the window, no entry in the center
        // Bind the session with a shell tab (not open_session: that would really run claude --resume)
        let _ = state.update(cx, |s, cx| {
            let tid = s.workspace.open_shell("/tmp");
            let cid = s.workspace.state.active_container_id.clone();
            s.workspace.bind_session_to_tab(&cid, &tid, C, "cccccccc", None, None);
            s.workspace_changed(cx);
        });
        let _ = n.update(cx, |x, cx| x.set_window_active(true, cx));
        pause(200).await;
        let flash0 = snap(cx).4;
        let _ = hook(&ex, serde_json::json!({"hook_event_name":"Notification","session_id":C,"notification_type":"permission_prompt","message":"m"})).await;
        pause(300).await;
        let (recs, _, _, _, flash1) = snap(cx);
        check(flash1 == flash0 + 1 && !recs.iter().any(|r| r.session_id == C), "正看着：闪窗口、不进中心");

        // 8. Clear all + save
        let _ = n.update(cx, |x, cx| x.clear_all(cx));
        let _ = hook(&ex, serde_json::json!({"hook_event_name":"Notification","session_id":A,"notification_type":"idle_prompt","message":"Claude is waiting for your input"})).await;
        pause(300).await;
        let (recs, ..) = snap(cx);
        check(recs.is_empty(), "等回答默认关（prefs.notify.user=false）：不记");
        let _ = hook(&ex, serde_json::json!({"hook_event_name":"StopFailure","session_id":B,"error":"529 overloaded"})).await;
        pause(300).await;
        let _ = cx.read_entity(&state, |s, _| s.flush());
        let saved = std::fs::read_to_string(format!("{home}/.claude/makit/native-state.json")).unwrap_or_default();
        check(saved.contains("\"kind\": \"error\"") && saved.contains(B), "出错不受开关控制、记录写进 native-state.json");

        if fails.is_empty() {
            eprintln!("[selftest] 通过");
        } else {
            eprintln!("[selftest] 失败：{}", fails.join("；"));
        }
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}
