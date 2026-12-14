//! 自绘全局标题栏（App.tsx `.app-titlebar` + App.css 同名段落）。
//!
//! 窗口用 `appears_transparent` 标题栏（= Tauri 的 `titleBarStyle: Overlay` + `hiddenTitle`）：
//! 红绿灯留在系统原位，内容从 y=0 画起，标题栏这一条由这里画。
//!
//! ```text
//! 侧栏展开：| 宽 = 侧栏宽 + 2px 分隔 |（只在侧栏上方）；工作区一直顶到窗口上沿（#350）
//! 侧栏折叠：| 全宽，左边留给红绿灯和按钮，右边是空的底色 |
//!          ↑ x=78 起绝对定位：[折叠侧栏按钮][铃铛挂点][dev 实例名字标签]
//! ```
//! 原来右半边居中的「项目 · 分支」标题和右上角的更新药丸：标题去掉了，更新药丸跟着条走（在侧栏上方 / 折叠时的全宽条的右端）。
//! - 拖动窗口：窗口创建时 `is_movable: false`，原生标题栏条带不再拖窗口（否则工作区顶到上沿后，拖第一排窗格的标签会
//!   拖走整个窗口，#350）。只有这条栏按住拖动超过阈值才把当前鼠标事件交给 `performWindowDragWithEvent:`（GPUI 的
//!   `start_window_move` 在 mac 上是空操作）
//! - 双击：`titlebar_double_click`（按系统「双击标题栏」设置，默认缩放 = TS 的 toggleMaximize）；点在按钮上不算
//! - 右键：什么都不弹（GPUI 没有 WebView 那种默认菜单，天然满足）
//!
//! **挂点**（别的包往标题栏里放东西，不用改这个文件）：
//! - 铃铛（E 通知包）：`crate::notify::bell(cx)`，画在折叠按钮右边；
//!   它的左边界 = `BELL_LEFT`（通知抽屉按这个定位，同 TS 的 `bellBtnRef.getBoundingClientRect().left`）
//! - 侧栏分隔线高亮（B 侧栏包）：拖 / 悬停侧栏 resizer 时 `cx.set_global(TitlebarResizerHot(true))`

use crate::{tr, ts};
use gpui::{div, prelude::*, svg, AnyElement, App, ClickEvent, Entity, Global, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Window};
// #277: design-time sizes go through the whole-interface scale; `sidebar_w` below is a real measured width
// (the user's own resize drag, already in physical pixels) and stays on `gpui::px`, same split as sidebar/render.rs.
use crate::ui_scale::px;

use crate::actions::app as app_act;
use crate::state::AppState;
use crate::theme::ActiveTheme;

pub const TITLEBAR_H: f32 = 32.0;
/// 侧栏折叠时左段只留红绿灯的宽度
pub const TRAFFIC_LIGHTS_W: f32 = 78.0;
/// 按钮组的左边界。红绿灯绿灯右边缘约在 70；图标在 20px 按钮框里居中，图标左边约为 +3，取 78 得到约 11px 间距（68 太近，84 太远）
pub const CONTROLS_LEFT: f32 = 78.0;
/// 标题栏图标按钮 20×22（TS 版是 24×22，#238 起图标之间收紧）
pub const ICON_BTN_W: f32 = 20.0;
pub const ICON_BTN_H: f32 = 22.0;
/// 两个图标按钮之间的间距（原来是 0，紧贴；照 render.rs 同类图标按钮的 `ml(px(2.))` 补上）
pub const ICON_BTN_GAP: f32 = 0.0;
/// 铃铛按钮的左边界（窗口坐标）：折叠按钮右边 + 间距
pub const BELL_LEFT: f32 = CONTROLS_LEFT + ICON_BTN_W + ICON_BTN_GAP;

/// B 侧栏包：侧栏 resizer 悬停 / 拖动中
#[derive(Clone, Copy, Default)]
pub struct TitlebarResizerHot(pub bool);
impl Global for TitlebarResizerHot {}

/// How far (px) the pointer must travel, button held, before a press on the bar becomes a window drag: a plain click on a button
/// in the bar must stay a click.
const WINDOW_DRAG_THRESHOLD: f32 = 4.0;

/// The AppKit mouse-down event of the press (macOS keeps it for `performWindowDragWithEvent:`, which wants the event the button
/// went down with; handing it a mouse-dragged event starts nothing).
#[cfg(target_os = "macos")]
type NativeDown = Option<objc2::rc::Retained<objc2::runtime::AnyObject>>;
#[cfg(not(target_os = "macos"))]
type NativeDown = ();

/// Where the left button went down on the bar (and with which native event), until it is released or the drag has started.
#[derive(Default)]
struct WindowDragArm {
    down: Option<(f32, f32)>,
    native: NativeDown,
}
impl Global for WindowDragArm {}

/// Has the pointer moved far enough from where it went down to count as dragging?
pub fn window_drag_started(down: (f32, f32), now: (f32, f32)) -> bool {
    let (dx, dy) = (now.0 - down.0, now.1 - down.1);
    (dx * dx + dy * dy).sqrt() > WINDOW_DRAG_THRESHOLD
}

/// The event AppKit is dispatching right now; inside a GPUI mouse-down handler that is the mouse-down event.
#[cfg(target_os = "macos")]
fn current_native_event() -> NativeDown {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    let cls = AnyClass::get(c"NSApplication")?;
    // SAFETY: `sharedApplication` / `currentEvent` return autoreleased objects or nil; nil is handled and the event is retained
    unsafe {
        let app: *mut AnyObject = msg_send![cls, sharedApplication];
        if app.is_null() {
            return None;
        }
        let ev: *mut AnyObject = msg_send![app, currentEvent];
        Retained::retain(ev)
    }
}

#[cfg(not(target_os = "macos"))]
fn current_native_event() -> NativeDown {}

/// Hands the press's mouse-down event to AppKit, which then moves the window until the button is released. The window is created
/// with `is_movable: false` (see `app.rs`), so only the bar above the sidebar drags it: with the native title strip movable, a drag
/// on a tab in the top row of panes moved the whole window (#350).
#[cfg(target_os = "macos")]
fn start_window_drag(down: NativeDown) {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    log::info!(target: "window", "window drag started from the titlebar (native event: {})", down.is_some());
    let Some(ev) = down else { return };
    let ev_ptr = Retained::as_ptr(&ev) as *mut AnyObject;
    // SAFETY: `ev` is a live NSEvent (retained above); `window` returns an object or nil (checked)
    unsafe {
        let win: *mut AnyObject = msg_send![ev_ptr, window];
        if win.is_null() {
            return;
        }
        let _: () = msg_send![win, performWindowDragWithEvent: ev_ptr];
    }
}

#[cfg(not(target_os = "macos"))]
fn start_window_drag(_down: NativeDown) {}

/// 标题栏图标按钮的外壳（24×22、圆角 4、0.5 透明度，hover 到 1 并加底色）。给 E 包画铃铛也可以用
pub fn icon_button(id: &'static str, icon: &'static str, size: f32, cx: &App) -> gpui::Stateful<gpui::Div> {
    let t = cx.theme();
    div()
        .id(id)
        .relative()
        .w(px(ICON_BTN_W))
        .h(px(ICON_BTN_H))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.0))
        .cursor_pointer()
        .opacity(0.5)
        .hover(|s| s.opacity(1.0).bg(t.bg_hover))
        .child(svg().path(icon).size(px(size)).text_color(t.fg_muted))
}

pub fn render_titlebar(state: &Entity<AppState>, window: &mut Window, cx: &mut App) -> AnyElement {
    let t = cx.theme().clone();
    let s = state.read(cx);
    let collapsed = s.prefs.sidebar.collapsed;
    let sidebar_w = s.prefs.sidebar.width;
    let hot = cx.try_global::<TitlebarResizerHot>().map(|h| h.0).unwrap_or(false);
    let bell = crate::notify::bell(cx);
    let _fullscreen = window.is_fullscreen(); // 全屏时 TS 只去掉 `.tab` 的装饰线，工作区这边没有对应的线，不用改

    div()
        .id("app-titlebar")
        .relative()
        .flex()
        .flex_none()
        .h(px(TITLEBAR_H))
        // Expanded: only the strip above the sidebar (the workspace goes all the way up, #350). Collapsed: the whole width, so the
        // traffic lights and the buttons are not drawn over a card.
        .when(collapsed, |d| d.w_full())
        .when(!collapsed, |d| d.w(gpui::px(sidebar_w + 2.0)))
        .on_click(|ev: &ClickEvent, window, _| {
            if ev.click_count() == 2 {
                window.titlebar_double_click();
            }
        })
        // Dragging the bar moves the window (the native drag is off, see `start_window_drag`)
        .on_mouse_down(MouseButton::Left, |ev: &MouseDownEvent, _, cx| {
            cx.set_global(WindowDragArm { down: Some((f32::from(ev.position.x), f32::from(ev.position.y))), native: current_native_event() });
        })
        .on_mouse_move(|ev: &MouseMoveEvent, _, cx| {
            let Some(down) = cx.try_global::<WindowDragArm>().and_then(|a| a.down) else { return };
            if ev.pressed_button != Some(MouseButton::Left) {
                cx.set_global(WindowDragArm::default());
            } else if window_drag_started(down, (f32::from(ev.position.x), f32::from(ev.position.y))) {
                let arm = std::mem::take(cx.global_mut::<WindowDragArm>());
                start_window_drag(arm.native);
            }
        })
        .on_mouse_up(MouseButton::Left, |_: &MouseUpEvent, _, cx| cx.set_global(WindowDragArm::default()))
        // 左段：镜像侧栏宽度，承接侧栏的右边框，让竖线从 y=0 贯穿
        .child(
            div()
                .flex_none()
                .h_full()
                .w(if collapsed { px(TRAFFIC_LIGHTS_W) } else { gpui::px(sidebar_w) })
                .bg(t.bg_soft),
        )
        .when(!collapsed, |d| d.child(div().flex_none().w(px(2.0)).h_full().when(hot, |d| d.bg(t.accent))))
        // Collapsed: the rest of the bar is just chrome. The "project · branch" title that used to be centred here is gone (#350): the
        // tab strip and the sidebar already say it.
        .when(collapsed, |d| d.child(div().flex_1().min_w_0().h_full().bg(t.bg_soft)))
        // dev instance (dev.sh passes MAKIT_APP_NAME): a loud name tag next to the buttons, so a dev window is never mistaken for the real one (#242)
        .when(crate::app::is_dev_instance(), |d| {
            d.child(
                div().absolute().left(px(BELL_LEFT + ICON_BTN_W + 14.0)).top_0().h(px(TITLEBAR_H)).flex().items_center().child(
                    div()
                        .flex_none()
                        .px(px(6.0))
                        .rounded(px(4.0))
                        .bg(t.warning)
                        .text_color(t.bg)
                        .text_size(px(11.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(crate::app::app_name()),
                ),
            )
        })
        // Update pill (#200): right end of the titlebar, only while a newer release is waiting
        .when_some(crate::update::available(cx), |d, release| {
            let busy = matches!(crate::update::status(cx), crate::update::Status::Installing(_));
            let label: gpui::SharedString = if busy { tr!("update.pill_installing").into() } else { ts!("update.pill", version = release.version.clone()).into() };
            let tip = ts!("update.pill_tip", version = release.version.clone());
            let theme = t.clone();
            d.child(
                div()
                    .absolute()
                    .right(px(10.0))
                    .top_0()
                    .h(px(TITLEBAR_H))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id("update-pill")
                            .px(px(9.0))
                            .h(px(20.0))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .bg(theme.accent)
                            .text_color(theme.accent_fg)
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .when(!busy, |d| d.cursor_pointer().hover(|s| s.opacity(0.85)))
                            .tooltip(crate::tooltip::tip(tip))
                            .child(label)
                            .on_click(move |ev: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                if busy {
                                    return;
                                }
                                let release = release.clone();
                                crate::overlays::show_context_menu(ev.position(), window, cx, move |_| {
                                    let (r_install, r_notes, r_skip) = (release.clone(), release.clone(), release.clone());
                                    vec![
                                        crate::overlays::MenuItem::header(ts!("update.menu.title", version = release.version.clone())),
                                        crate::overlays::MenuItem::action(tr!("update.menu.install"), move |_, cx| crate::update::install(r_install.clone(), cx)),
                                        crate::overlays::MenuItem::action(tr!("update.menu.notes"), move |_, cx| cx.open_url(&r_notes.page_url)),
                                        crate::overlays::MenuItem::separator(),
                                        crate::overlays::MenuItem::action(tr!("update.menu.skip"), move |_, cx| crate::update::skip(&r_skip.version, cx)),
                                    ]
                                });
                            }),
                    ),
            )
        })
        // 按钮组：绝对定位，侧栏展开 / 折叠都看得见
        .child(
            div()
                .absolute()
                .left(px(CONTROLS_LEFT))
                .top_0()
                .h(px(TITLEBAR_H))
                .flex()
                .items_center()
                .gap(px(ICON_BTN_GAP))
                .child(
                    icon_button("titlebar-sidebar-toggle", "icons/titlebar-sidebar-toggle.svg", 14.0, cx)
                        .tooltip(crate::tooltip::tip(ts!("titlebar.collapse_sidebar")))
                        .on_click(|_, window, cx| {
                            cx.stop_propagation();
                            window.dispatch_action(Box::new(app_act::ToggleSidebar), cx);
                        }),
                )
                .child(bell),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why: a click on a button in the bar must stay a click; only a real drag may hand the mouse to AppKit. Wrong threshold = the
    /// collapse button or the bell moves the window instead of acting, or the bar needs a long drag before the window follows.
    #[test]
    fn a_press_becomes_a_window_drag_only_after_the_pointer_has_travelled() {
        assert!(!window_drag_started((100.0, 10.0), (100.0, 10.0)), "no movement: a click");
        assert!(!window_drag_started((100.0, 10.0), (102.0, 11.0)), "a jittery click is still a click");
        assert!(window_drag_started((100.0, 10.0), (110.0, 10.0)), "10 px sideways");
        assert!(window_drag_started((100.0, 10.0), (100.0, 20.0)), "10 px down");
        assert!(window_drag_started((100.0, 10.0), (97.0, 14.0)) == (5.0f32 > WINDOW_DRAG_THRESHOLD), "diagonal uses the distance");
    }
}
