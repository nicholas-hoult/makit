//! 启动流程 + 根视图。
//!
//! 启动：读持久化（首启从 WebKit localStorage 导入）→ 装 Theme 全局 → 建 AppState 全局 →
//! 绑整张快捷键表 → 开窗口，根视图 = 侧栏 + 工作区。
//!
//! 根视图是全局 action 的落脚点：焦点在哪都能收到（GPUI 沿焦点链冒泡到根）。
//! 工作区 action 转发给 `WorkspaceView`；还没实现的 action 挂占位（打一行日志，写明归哪个包）——
//! 各包实现时删掉对应占位，在自己的视图上 `.on_action`。

use crate::ts;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, size, App, Application, Bounds, Context, Entity, SharedString, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};

use crate::actions::{self, app as app_act, notify as notify_act, overlays as ov, sidebar as sb, terminal as term_act};
use crate::overlays::OverlayHost;
use crate::persist;
use crate::perf;
use crate::sidebar::{SidebarEvent, SidebarView};
use crate::state::AppState;
use crate::theme::{ActiveTheme, Theme};
use crate::workspace::{self, WorkspaceView};

pub struct Root {
    state: Entity<AppState>,
    sidebar: Entity<SidebarView>,
    workspace: Entity<WorkspaceView>,
    /// D 浮层：铺满窗口的最上层（右键菜单、toast、⌘K、设置……）
    overlays: Entity<OverlayHost>,
    /// First-run quick setup card (#356): painted only while `prefs.onboarding_done` is false
    onboarding: Entity<crate::onboarding::OnboardingCard>,
    /// 兜底焦点：窗口里什么都没聚焦时（空工作区、浮层刚关掉）键盘事件的派发路径只有根节点，
    /// 挂在根 div 上的全局 action（⌘K、⌘T……）收不到。给根 div 一个焦点、没人聚焦时落到它上
    focus: gpui::FocusHandle,
    first_frame_marked: bool,
    startup_reported: bool,
}

impl Root {
    /// 工作区视图（自检 / 别的包要调工作区方法时用，比如 E 包从通知跳转后闪牌）
    pub fn workspace_view(&self) -> Entity<WorkspaceView> {
        self.workspace.clone()
    }

    fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let sidebar = cx.new(|cx| SidebarView::new(state.clone(), cx));
        let workspace = cx.new(|cx| WorkspaceView::new(state.clone(), cx));
        let overlays = OverlayHost::install(state.clone(), workspace.clone(), cx);
        let onboarding = cx.new(|cx| crate::onboarding::OnboardingCard::new(state.clone(), cx));
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        // B 侧栏：Esc 把焦点还给当前终端
        cx.subscribe(&sidebar, |this: &mut Self, _, ev: &SidebarEvent, cx| match ev {
            SidebarEvent::ReturnFocus => this.workspace.update(cx, |w, cx| w.refocus(cx)),
        })
        .detach();
        // E 通知跳转：会话在某个标签里 → C 在那个 pane 上闪落点牌；不在 → B 在侧栏定位它（只定位，不打开）
        cx.subscribe(&crate::notify::Notifier::global(cx), |this: &mut Self, _, ev: &crate::notify::NotifyEvent, cx| match ev {
            crate::notify::NotifyEvent::FlashPane { container_id } => {
                this.workspace.update(cx, |w, cx| w.flash_container(container_id, cx));
            }
            crate::notify::NotifyEvent::RevealSession { session_id } => {
                this.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.sidebar.collapsed = false));
                let id = Some(session_id.clone());
                this.sidebar.update(cx, |s, cx| s.reveal_session(id, cx));
            }
        })
        .detach();
        wire_search(workspace.clone(), cx);
        Self { state, sidebar, workspace, overlays, onboarding, focus: cx.focus_handle(), first_frame_marked: false, startup_reported: false }
    }
}

impl Root {
    /// 自检用（selftest.rs 的 sidebar 模式）
    pub fn sidebar(&self) -> Entity<SidebarView> {
        self.sidebar.clone()
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.first_frame_marked {
            self.first_frame_marked = true;
            window.on_next_frame(|_, _| perf::mark("first frame"));
        }
        let (loaded, n, collapsed, onboarding_pending) = {
            let s = self.state.read(cx);
            (s.loaded, s.sessions.len(), s.prefs.sidebar.collapsed, !s.prefs.onboarding_done)
        };
        if loaded && !self.startup_reported {
            self.startup_reported = true;
            window.on_next_frame(move |_, _| {
                perf::mark("sidebar has data");
                perf::report_startup(n);
            });
        }
        if window.focused(cx).is_none() {
            window.focus(&self.focus);
        }
        let theme = cx.theme().clone();
        let state = self.state.clone();
        let load_error = state.read(cx).load_error.clone();
        let el = div()
            .id("root")
            .key_context("Root")
            .track_focus(&self.focus)
            .flex()
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(".SystemUIFont")
            // ---- F0 已实现 ----
            .on_action(|_: &app_act::Quit, _, cx| cx.quit())
            .on_action({
                let state = state.clone();
                move |_: &app_act::Refresh, _, cx| state.update(cx, |s, cx| s.refresh(cx))
            })
            // ---- E 通知 ----
            .on_action(|_: &notify_act::ToggleNotificationCenter, window, cx| {
                crate::notify::Notifier::global(cx).update(cx, |n, cx| n.toggle(window, cx))
            })
            .on_action({
                let state = state.clone();
                move |_: &app_act::ToggleSidebar, _, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.sidebar.collapsed = !p.sidebar.collapsed))
            })
            // ---- A 终端字号：全局键。焦点在终端里时终端自己先处理；焦点在侧栏 / 面板 / 空工作区时转给当前标签的终端（同 Tauri）----
            .on_action({
                let ws = self.workspace.clone();
                move |_: &term_act::FontIncrease, _, cx| zoom_active(&ws, crate::terminal::zoom::Zoom::In, cx)
            })
            .on_action({
                let ws = self.workspace.clone();
                move |_: &term_act::FontDecrease, _, cx| zoom_active(&ws, crate::terminal::zoom::Zoom::Out, cx)
            })
            .on_action({
                let ws = self.workspace.clone();
                move |_: &term_act::FontReset, _, cx| zoom_active(&ws, crate::terminal::zoom::Zoom::Reset, cx)
            })
            // ---- 整体缩放（#277）：偏好变化会让侧栏等重新算尺寸 ----
            .on_action({
                let state = state.clone();
                move |_: &app_act::UiScaleIn, _, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.ui_scale = crate::ui_scale::next(p.ui_scale, crate::ui_scale::Step::In)))
            })
            .on_action({
                let state = state.clone();
                move |_: &app_act::UiScaleOut, _, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.ui_scale = crate::ui_scale::next(p.ui_scale, crate::ui_scale::Step::Out)))
            })
            .on_action({
                let state = state.clone();
                move |_: &app_act::UiScaleReset, _, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.ui_scale = crate::ui_scale::next(p.ui_scale, crate::ui_scale::Step::Reset)))
            })
            // ---- D 浮层 ----
            .on_action({
                let host = self.overlays.clone();
                move |_: &ov::TogglePalette, window, cx| host.update(cx, |o, cx| o.toggle_palette(window, cx))
            })
            .on_action({
                let host = self.overlays.clone();
                move |_: &ov::FindInTerminal, window, cx| host.update(cx, |o, cx| o.toggle_search(window, cx))
            })
            .on_action({
                let host = self.overlays.clone();
                move |_: &ov::OpenSettings, window, cx| host.update(cx, |o, cx| o.toggle_settings(window, cx))
            })
            // ---- B 侧栏：先展开侧栏（折叠时侧栏不渲染，收不到 action），再转给侧栏 ----
            .on_action({
                let (state, sidebar) = (state.clone(), self.sidebar.clone());
                move |_: &sb::FocusSearch, _, cx| {
                    state.update(cx, |s, cx| s.update_prefs(cx, |p| p.sidebar.collapsed = false));
                    sidebar.update(cx, |s, cx| s.request_focus_search(cx));
                }
            })
            .on_action({
                let (state, sidebar) = (state.clone(), self.sidebar.clone());
                move |_: &sb::RevealActive, _, cx| {
                    state.update(cx, |s, cx| s.update_prefs(cx, |p| p.sidebar.collapsed = false));
                    sidebar.update(cx, |s, cx| s.reveal_active(cx));
                }
            })
            .on_action({
                let (state, sidebar) = (state.clone(), self.sidebar.clone());
                move |_: &sb::ToggleAllGroups, _, cx| {
                    state.update(cx, |s, cx| s.update_prefs(cx, |p| p.sidebar.collapsed = false));
                    sidebar.update(cx, |s, cx| s.toggle_all_groups(cx));
                }
            });
        // A 终端：⌘= / ⌘- / ⌘0 由 TerminalView 自己处理（快捷键表里限定在 Terminal 上下文），不再挂占位
        let el = workspace::register_actions(el, self.workspace.clone(), cx);
        // C 工作区：自绘标题栏在最上面一条（红绿灯 / 折叠按钮 / 标题），下面是侧栏 + 工作区
        let titlebar = workspace::titlebar::render_titlebar(&self.state, window, cx);
        el.flex_col()
            // 会话扫描失败：不能吞掉，吞了界面上就是一片「什么都没有」（同 Tauri App.tsx 的 .error 横幅）
            .when_some(load_error, |d, e| {
                d.child(
                    div()
                        .flex_none()
                        .px(px(12.0))
                        .py(px(8.0))
                        .bg(theme.bg_soft)
                        .border_b_1()
                        .border_color(theme.border)
                        .text_color(theme.danger)
                        .child(ts!("app.load_failed", error = e)),
                )
            })
            // Collapsed sidebar: a full-width titlebar over the workspace (the traffic lights must not sit on a card).
            // Expanded: the titlebar is only the strip above the sidebar and the workspace runs all the way to the top (#350).
            .child(if collapsed {
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(titlebar)
                    .child(div().flex_1().min_h_0().w_full().child(self.workspace.clone()))
            } else {
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(div().flex_none().h_full().flex().flex_col().child(titlebar).child(div().flex_1().min_h_0().child(self.sidebar.clone())))
                    .child(div().flex_1().min_w_0().h_full().child(self.workspace.clone()))
            })
            // First-run quick setup card (#356): floats bottom-right, above the workspace, below menus and the notification drawer
            .when(onboarding_pending, |d| d.child(self.onboarding.clone()))
            // E 通知：⌘I 抽屉 + 窗口闪一下（deferred 浮层）
            .child(crate::notify::layer(window, cx))
            .child(self.overlays.clone())
    }
}

/// (Re)write the settings file the `claude` function in makit terminals passes with `--settings` (#340, #351): the status line, the
/// notification hooks, and the optional makit note for the session's context. Called at startup and when the note's switch changes;
/// sessions started afterwards pick it up.
pub fn refresh_session_settings(state: &Entity<AppState>, cx: &App) {
    let extras = makit_core::statusline_store::SessionExtras { hooks: true, context: state.read(cx).prefs.session_context };
    if let (Some(home), Ok(exe)) = (dirs::home_dir(), std::env::current_exe()) {
        makit_core::statusline_store::install_settings(&home, &exe, extras);
    }
}

fn zoom_active(ws: &Entity<WorkspaceView>, z: crate::terminal::zoom::Zoom, cx: &mut App) {
    if let Some(t) = ws.read(cx).active_terminal(cx) {
        t.update(cx, |t, cx| t.zoom(z, cx));
    }
}

/// D 的 ⌘F 搜索条 → A 当前终端的搜索引擎；搜索条贴当前 pane（C）的右上角
fn wire_search(ws: Entity<WorkspaceView>, cx: &mut App) {
    use crate::overlays::search_bar::{set_hooks, SearchDir, SearchHooks};
    let (w1, w2, w3) = (ws.clone(), ws.clone(), ws);
    set_hooks(
        SearchHooks {
            search: std::rc::Rc::new(move |q: &str, dir, _, cx| {
                let Some(t) = w1.read(cx).active_terminal(cx) else { return };
                t.update(cx, |t, cx| match dir {
                    SearchDir::Incremental => t.search_set_query(q, cx),
                    SearchDir::Next => t.search_step(true, cx),
                    SearchDir::Prev => t.search_step(false, cx),
                });
            }),
            clear: std::rc::Rc::new(move |_, cx| {
                if let Some(t) = w2.read(cx).active_terminal(cx) {
                    t.update(cx, |t, cx| t.search_clear(cx));
                }
            }),
            anchor: std::rc::Rc::new(move |cx| w3.read(cx).active_pane_bounds(cx)),
        },
        cx,
    );
}

/// E 通知 → D 设置页：授权状态、请求授权、测试通知
fn wire_notify_settings(cx: &mut App) {
    use crate::notify::{system::Permission, Notifier};
    crate::overlays::settings::set_notify_hooks(
        crate::overlays::settings::NotifyHooks {
            permission: std::rc::Rc::new(|cx: &App| match Notifier::global(cx).read(cx).permission {
                Permission::Unknown => None,
                Permission::Granted => Some(true),
                _ => Some(false),
            }),
            request_permission: std::rc::Rc::new(|_, cx| Notifier::global(cx).read(cx).request_permission()),
            send_test: std::rc::Rc::new(|window, cx| {
                if !Notifier::global(cx).read(cx).send_test(cx) {
                    // Tauri 版：总开关关着 / 没授权时弹 warning，不静默
                    let _ = window.prompt(
                        gpui::PromptLevel::Warning,
                        &ts!("app.test_notify.none"),
                        Some(&ts!("app.test_notify.hint")),
                        &[ts!("common.ok").as_str()],
                        cx,
                    );
                }
            }),
        },
        cx,
    );
}

/// 应用入口（main.rs 只调这个）
/// 当前的显示器列表（主屏在最前）。`MAKIT_DISPLAY=1280x800` 可覆盖，dev 里不用真换屏
fn display_rects(cx: &App) -> Vec<crate::window_placement::Rect> {
    if let Some(v) = std::env::var("MAKIT_DISPLAY").ok().and_then(|v| crate::window_placement::parse_displays(&v)) {
        return v;
    }
    let primary = cx.primary_display().map(|d| d.id());
    let mut displays = cx.displays();
    displays.sort_by_key(|d| Some(d.id()) != primary); // false 排前面：主屏第一
    displays
        .iter()
        .map(|d| {
            let b = d.bounds();
            crate::window_placement::Rect { x: f32::from(b.origin.x), y: f32::from(b.origin.y), w: f32::from(b.size.width), h: f32::from(b.size.height) }
        })
        .collect()
}

/// 把窗口现在的位置和大小存进偏好（没变就不写）。全屏只存还原大小，不记全屏本身（TRD #256 §5.3）
fn save_window(state: &Entity<AppState>, window: &Window, cx: &mut App) {
    let (b, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) => (b, true),
        WindowBounds::Fullscreen(b) => (b, false),
    };
    let saved = crate::persist::state::SavedWindow {
        x: f32::from(b.origin.x),
        y: f32::from(b.origin.y),
        w: f32::from(b.size.width),
        h: f32::from(b.size.height),
        maximized,
    };
    if state.read(cx).prefs.window != Some(saved) {
        state.update(cx, |s, cx| s.update_prefs(cx, |p| p.window = Some(saved)));
    }
}

/// Only one instance per app name may run on a data directory (#291): two of them fight over `hook.sock` and
/// overwrite each other's state files. Takes a lock that lives as long as the returned value; if another instance
/// with the same name holds it, brings that one to the front and exits at once. Self-tests are not limited.
fn guard_single_instance() -> Option<makit_core::instance::InstanceLock> {
    use makit_core::instance::{acquire, holder_pid, lock_file_name, Acquire};
    if std::env::var_os("MAKIT_NATIVE_SELFTEST").is_some() {
        return None;
    }
    // one lock per app name: the shipped makit and a makit-dev run side by side, two of the same name do not
    let path = persist::state_path()?.with_file_name(lock_file_name(app_name()));
    // no waiting: a second launch must not sit there invisible. The update helper only starts the new version
    // after the old process has exited (`update::apply`), so an update restart never meets a held lock
    match acquire(&path, Duration::ZERO) {
        Acquire::Acquired(lock) => Some(lock),
        Acquire::Held => {
            let pid = holder_pid(&path);
            let activated = pid.is_some_and(activate_pid);
            log::info!(target: "app", "{} is already running (pid {pid:?}, brought to front: {activated}): exiting", app_name());
            if !activated {
                if let Some(bundle) = std::env::current_exe().ok().and_then(|exe| crate::update::apply::app_bundle_of(&exe)) {
                    // LaunchServices activates the running instance of the same bundle instead of starting another
                    let _ = std::process::Command::new("open").arg(bundle).spawn();
                }
            }
            std::process::exit(0);
        }
        Acquire::Unavailable(why) => {
            // never refuse to start because the guard itself is broken
            log::info!(target: "app", "single-instance guard unavailable, starting anyway: {why}");
            None
        }
    }
}

/// Bring the running instance with this pid to the front (works for a bare dev binary too, unlike `open <.app>`)
#[cfg(target_os = "macos")]
fn activate_pid(pid: u32) -> bool {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    let Some(cls) = AnyClass::get(c"NSRunningApplication") else { return false };
    // SAFETY: class method returning an autoreleased object or nil; `activateWithOptions:` takes an NSUInteger
    unsafe {
        let app: *mut AnyObject = msg_send![cls, runningApplicationWithProcessIdentifier: pid as i32];
        if app.is_null() {
            return false;
        }
        // NSApplicationActivateAllWindows
        msg_send![app, activateWithOptions: 1usize]
    }
}

#[cfg(not(target_os = "macos"))]
fn activate_pid(_pid: u32) -> bool {
    false
}

pub fn run() {
    crate::logging::init();
    // held until `run` returns, which is when the app quits
    let _single_instance = guard_single_instance();
    perf::mark("main start");
    // Raise the fd soft limit before anything else opens a file or socket (#D-2090, #317): the incident this
    // guards against (EMFILE across link accept, archive reads, scan-cache writes) comes from the OS default
    // ceiling, not from any one subsystem leaking descriptors, so this has to happen before any of them run.
    match crate::state::resources::raise_fd_limit() {
        Some((old, new)) if new != old => log::info!(target: "resources", "raised the fd soft limit from {old} to {new}"),
        Some((old, _)) => log::info!(target: "resources", "fd soft limit already {old}, left as is"),
        None => log::warn!(target: "resources", "could not read/raise the fd soft limit"),
    }
    Application::new().with_assets(crate::assets::Assets).run(|cx: &mut App| {
        let mut prefs = match persist::state_path() {
            Some(p) => persist::load_or_default(&p),
            None => persist::NativeState::default(),
        };
        crate::i18n::apply(&prefs.language);
        crate::ui_scale::set(prefs.ui_scale);
        // 选中的主题被撤下了（授权原因，#255/#D-2114）就原地换成色值最接近的现存主题；只有真的在用它
        // （主动选过）才值得启动后弹一次提示，没主动选过的话 id 只是个没用上的记忆，悄悄纠正就行
        let theme_notice = crate::theme::migrate_removed_theme(&mut prefs.theme.id).filter(|_| prefs.theme.chosen);
        // 终端主字体 JetBrains Mono 随程序打包（对标 对标产品 / 对标终端，见 terminal/fonts.rs）
        if let Err(e) = cx.text_system().add_fonts(crate::terminal::fonts::embedded_fonts()) {
            log::warn!(target: "font", "failed to load the bundled fonts: {e}");
        }
        let window_prefs = prefs.window;
        // 没主动选过主题就按系统外观选（#256 A6）
        let startup_dark = crate::theme::auto::system_is_dark(cx);
        let startup_theme = crate::theme::auto::effective_theme_id(prefs.theme.chosen, &prefs.theme.id, startup_dark);
        log::info!(target: "theme", "startup theme: {startup_theme} ({}, system appearance {})", if prefs.theme.chosen { "chosen by the user" } else { "follows the system" }, if startup_dark { "dark" } else { "light" });
        cx.set_global(Theme::by_id(startup_theme, &prefs.theme.imported));
        crate::pulse::start(cx);
        crate::update::start(cx);
        crate::state::resources::start_fd_monitor(cx);
        let saver = persist::state_path().map(persist::Saver::new);
        let state = AppState::init(prefs, saver, cx);
        // #D-2149: registered here, before anything that shuts a terminal down on quit (`WorkspaceView`'s own
        // on_app_quit, registered once `Root`/the window exist, below) -- GPUI runs on_app_quit handlers in
        // registration order, so this snapshot of "what was actually running" is taken before `shutdown_all`
        // kills those sessions' PTYs and flips `running` to false. Registering it any later (as it used to be,
        // alongside `save_window`) meant every session that was running in one of *this* instance's own tabs had
        // already gone `running: false` by the time this read happened -- only sessions running somewhere makit
        // never touches (a separate terminal, say) ever made it into the snapshot.
        let snapshot_state = state.clone();
        cx.on_app_quit(move |cx| {
            // 退出 / 重启 / 升级都走这同一条路：总管靠它决定重启后恢复哪些、按什么顺序（#D-2122）
            let snapshot: Vec<makit_core::last_running::LastRunning> = snapshot_state
                .read(cx)
                .sessions
                .iter()
                .filter(|m| m.running)
                .map(|m| makit_core::last_running::LastRunning { session_id: m.session_id.clone(), name: m.display_name.clone(), cwd: m.cwd.clone(), last_active: m.mtime })
                .collect();
            makit_core::last_running::write(&snapshot);
            async {}
        })
        .detach();
        // The shells opened from now on get `claude --settings <this file>` (shell integration, #340); written before the first
        // terminal exists. Nothing is written when the helper is not next to the executable (development builds).
        refresh_session_settings(&state, cx);
        crate::notify::Notifier::init(state.clone(), cx);
        // 本机会话接口（#299）：默认关，设置里开；开关即时生效
        let link_writes = crate::link_switch::init(&state, cx);
        wire_notify_settings(cx);
        actions::bind_all(cx);

        // 窗口位置和大小（#256 A7）：没记过就按屏幕大小给默认（小屏上收缩），记过就按**当前**显示器校正后还原
        let placement = crate::window_placement::fit_window(window_prefs.as_ref(), &display_rects(cx));
        let r = placement.rect;
        let bounds = Bounds { origin: gpui::point(px(r.x), px(r.y)), size: size(px(r.w), px(r.h)) };
        log::info!(target: "window", "window: {:.0}x{:.0} at ({:.0}, {:.0}){}", r.w, r.h, r.x, r.y, if placement.maximized { ", maximized" } else { "" });
        let root_state = state.clone();
        let handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(if placement.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }),
                    // C 工作区：透明标题栏（= Tauri 的 titleBarStyle Overlay + hiddenTitle），标题栏由 workspace::titlebar 自绘
                    titlebar: Some(TitlebarOptions { title: Some(SharedString::from(app_name())), appears_transparent: true, ..Default::default() }),
                    window_min_size: Some(size(px(900.0), px(560.0))),
                    // macOS: the native title strip must not drag the window, or dragging a tab in the top row of panes moves it (#350);
                    // the bar above the sidebar starts the drag itself (`workspace::titlebar::start_window_drag`)
                    is_movable: !cfg!(target_os = "macos"),
                    // 自检时用：不抢用户正在用的键盘焦点（B 侧栏包加的，见 sidebar/selftest.rs）
                    focus: std::env::var_os("MAKIT_NATIVE_BACKGROUND").is_none(),
                    ..Default::default()
                },
                |_, cx| cx.new(|cx| Root::new(root_state, cx)),
            )
            .expect("failed to create the window");
        perf::mark("window created");
        // 选中的主题因授权原因被撤下、已经原地换成最接近的现存主题（#255/#D-2114）：弹一次系统对话框说清楚，
        // 不是静默换掉——用户选主题是主动行为，换掉却不说一声会显得像个莫名其妙的 bug
        if let Some(m) = theme_notice {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = window.prompt(
                    gpui::PromptLevel::Info,
                    &ts!("theme.removed.title"),
                    Some(&ts!("theme.removed.detail", old = m.from_name, new = m.to_name)),
                    &[gpui::PromptButton::ok(ts!("common.ok"))],
                    cx,
                );
            });
        }
        // 窗口失去焦点时记一下位置和大小（#256 A7）。GPUI 没有公开的「移动 / 缩放」监听，所以用失去焦点 + 退出两个时机
        {
            let window_state = state.clone();
            let _ = handle.update(cx, |_, window, cx| {
                cx.observe_window_activation(window, move |_, window, cx| {
                    if !window.is_window_active() {
                        save_window(&window_state, window, cx);
                    }
                })
                .detach();
            });
        }
        // 系统切深色 / 浅色时，没主动选过主题的用户跟着变；选过的不动（#256 A6）
        {
            let theme_state = state.clone();
            let _ = handle.update(cx, |_, window, _| {
                window
                    .observe_window_appearance(move |_, cx| {
                        if !theme_state.read(cx).prefs.theme.chosen {
                            crate::theme::auto::refresh(&theme_state, cx);
                        }
                    })
                    .detach();
            });
        }
        crate::notify::attach_window(handle, cx);
        // 本机会话接口的写入（回话、批准）要回到主线程写终端（#299）
        crate::link_switch::attach_window(handle, link_writes, cx);
        // `update install` 重启后接上总管指定的那个会话（#D-2122）；绝大多数启动这里什么都不做
        crate::update::after_restart::resume_if_pending(handle, cx);

        // 退出前把防抖中的状态写掉（last_running 快照已经提前注册过了，见上面 #D-2149 的注释）
        let quit_state = state.clone();
        let quit_handle = handle;
        cx.on_app_quit(move |cx| {
            // 先记窗口位置再落盘：Cmd-Q 前没有失去焦点，只靠这一下
            let _ = quit_handle.update(cx, |_, window, cx| save_window(&quit_state, window, cx));
            quit_state.read(cx).flush();
            async {}
        })
        .detach();

        // 调试用：屏幕锁着 / 窗口被挡住时 GPUI 会停掉 display link、一帧都不画。
        // 设了这个变量就每 16ms 手动 draw 一次（不上屏），让布局 / 绘制代码照样跑，好在无人值守时抓 panic
        if std::env::var_os("MAKIT_NATIVE_FORCE_DRAW").is_some() {
            let any: gpui::AnyWindowHandle = handle.into();
            cx.spawn(async move |cx| loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let t0 = std::time::Instant::now();
                if cx.update_window(any, |_, window, cx| window.draw(cx).clear()).is_err() {
                    break;
                }
                crate::selftest::record_frame(t0.elapsed().as_secs_f64() * 1000.0);
            })
            .detach();
        }
        // 调试用：`MAKIT_NATIVE_RESIZE=<毫秒>:<宽>x<高>`，启动后隔一会儿把窗口改成这个大小（复现「启动后拉大窗口」）
        if let Some((ms, w, h)) = std::env::var("MAKIT_NATIVE_RESIZE").ok().and_then(|v| {
            let (ms, wh) = v.split_once(':')?;
            let (w, h) = wh.split_once('x')?;
            Some((ms.parse::<u64>().ok()?, w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
        }) {
            let any: gpui::AnyWindowHandle = handle.into();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_millis(ms)).await;
                let _ = cx.update_window(any, |_, window, _| {
                    let before = window.viewport_size();
                    window.resize(size(px(w), px(h)));
                    log::debug!(target: "debug", "window resize: {before:?} -> requested {w}x{h}, now {:?}", window.viewport_size());
                });
                cx.background_executor().timer(Duration::from_millis(1000)).await;
                let _ = cx.update_window(any, |_, window, _| log::debug!(target: "debug", "viewport after 1s: {:?}", window.viewport_size()));
            })
            .detach();
        }
        if let Ok(mode) = std::env::var("MAKIT_NATIVE_SELFTEST") {
            crate::selftest::run(mode, handle, state, cx);
        }
        cx.on_window_closed(|cx| cx.quit()).detach();
        if std::env::var_os("MAKIT_NATIVE_BACKGROUND").is_none() {
            cx.activate(true);
        }
    });
}

/// 显示用的应用名：线上是 `makit`；`dev.sh` 通过 `MAKIT_APP_NAME` 传 `makit-dev`，用来在窗口上一眼区分 dev 和线上（#242）
pub fn app_name_from(env: Option<String>) -> String {
    env.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "makit".to_string())
}

/// 当前进程的应用名（启动时定一次）
pub fn app_name() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| app_name_from(std::env::var("MAKIT_APP_NAME").ok()))
}

/// 不是线上的默认名 → 是 dev（或别的非正式实例），标题栏要醒目标出来
pub fn is_dev_instance() -> bool {
    app_name() != "makit"
}

#[cfg(test)]
mod app_name_tests {
    use super::*;

    /// 为什么要测：错了在界面上就是「dev 和线上长得一样，关错窗口」，或者线上莫名显示成 dev
    #[test]
    fn default_is_makit_and_dev_name_comes_from_env() {
        assert_eq!(app_name_from(None), "makit");
        assert_eq!(app_name_from(Some(String::new())), "makit", "空值不能把线上变成没有名字");
        assert_eq!(app_name_from(Some("  ".into())), "makit");
        assert_eq!(app_name_from(Some("makit-dev".into())), "makit-dev");
    }
}
