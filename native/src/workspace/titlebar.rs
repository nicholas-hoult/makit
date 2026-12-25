//! Custom-drawn global titlebar (App.tsx `.app-titlebar` + the section of the same name in App.css).
//!
//! The window uses an `appears_transparent` titlebar (= Tauri's `titleBarStyle: Overlay` + `hiddenTitle`):
//! the traffic lights stay where the system puts them, content is drawn from y=0, and this module draws the titlebar strip.
//!
//! ```text
//! Sidebar expanded:  | width = sidebar width + 2px divider | (only above the sidebar); the workspace goes up to the window's top edge (#350)
//! Sidebar collapsed: | only a corner block: traffic lights, [collapse sidebar button][bell slot][dev name tag][update pill] | (#365);
//!                    the workspace goes up to the top edge and the top-left pane's tab strip starts after the block
//! ```
//! The "project · branch" title that used to be centred on the right half and the update pill in the top-right: the title is gone, the update pill sits at the right end of the bar above the sidebar, or at the end of the corner block when collapsed.
//! - Dragging the window: the window is created with `is_movable: false`, so the native title strip no longer drags it (otherwise, with the workspace up at the top edge, dragging a tab in the top row of panes
//!   would drag the whole window, #350). Only a press on this bar dragged past a threshold hands the current mouse event to `performWindowDragWithEvent:` (GPUI's
//!   `start_window_move` is a no-op on mac)
//! - Double click: `titlebar_double_click` (follows the system "double-click a window's title bar" setting, default zoom = the TS toggleMaximize); clicks on buttons don't count
//! - Right click: nothing pops up (GPUI has no default menu like a WebView, so this holds by default)
//!
//! **Slots** (other packages put things in the titlebar without editing this file):
//! - Bell (E notification package): `crate::notify::bell(cx)`, drawn right of the collapse button;
//!   its left edge = `BELL_LEFT` (the notification drawer positions itself by this, like the TS `bellBtnRef.getBoundingClientRect().left`)
//! - Sidebar divider highlight (B sidebar package): `cx.set_global(TitlebarResizerHot(true))` while dragging / hovering the sidebar resizer

use crate::{tr, ts};
use gpui::{div, prelude::*, svg, AnyElement, App, ClickEvent, Entity, Global, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Window};
// #277: design-time sizes go through the whole-interface scale; `sidebar_w` below is a real measured width
// (the user's own resize drag, already in physical pixels) and stays on `gpui::px`, same split as sidebar/render.rs.
use crate::ui_scale::px;

use crate::actions::app as app_act;
use crate::state::AppState;
use crate::theme::ActiveTheme;

pub const TITLEBAR_H: f32 = 32.0;
/// Height of the update pill (#370), design px
const PILL_H: f32 = 16.0;
/// Height of the row that holds the titlebar's buttons / name tag / update pill (#370). Its centre line (14) is the traffic lights'
/// centre, so everything in the row lines up with the red / yellow / green dots; centring in the full 32px bar put them ~2px lower.
const CONTROLS_H: f32 = 28.0;
/// Left edge of the button group. The green light's right edge is at about 70; the icon is centred in a 22px button box, so its left is about +3; 78 gives about 11px of gap (68 too close, 84 too far)
pub const CONTROLS_LEFT: f32 = 78.0;
/// Titlebar icon buttons are 22×24 (24×22 in the TS version; tightened between icons since #238; 20×22 until #370 made the icons 16px)
pub const ICON_BTN_W: f32 = 22.0;
pub const ICON_BTN_H: f32 = 24.0;
/// Gap between two icon buttons (0: they touch, each button's own padding separates the icons)
pub const ICON_BTN_GAP: f32 = 0.0;
/// Left edge of the bell button (window coordinates): right of the collapse button + the gap
pub const BELL_LEFT: f32 = CONTROLS_LEFT + ICON_BTN_W + ICON_BTN_GAP;

/// B sidebar package: the sidebar resizer is hovered / being dragged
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

/// Left button went down on a spot that should drag the window (the bar above the sidebar, the corner block, the empty part of a
/// pane's tab strip, #350 / #371): remember where, until the pointer has moved far enough or the button is released.
pub fn arm_window_drag(ev: &MouseDownEvent, cx: &mut App) {
    cx.set_global(WindowDragArm { down: Some((f32::from(ev.position.x), f32::from(ev.position.y))), native: current_native_event() });
}

/// Pointer moved: when armed and the pointer has travelled far enough, hand the press to AppKit, which moves the window.
pub fn track_window_drag(ev: &MouseMoveEvent, cx: &mut App) {
    let Some(down) = cx.try_global::<WindowDragArm>().and_then(|a| a.down) else { return };
    if ev.pressed_button != Some(MouseButton::Left) {
        cx.set_global(WindowDragArm::default());
    } else if window_drag_started(down, (f32::from(ev.position.x), f32::from(ev.position.y))) {
        let arm = std::mem::take(cx.global_mut::<WindowDragArm>());
        start_window_drag(arm.native);
    }
}

pub fn disarm_window_drag(cx: &mut App) {
    cx.set_global(WindowDragArm::default());
}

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

/// Shell of a titlebar icon button (`ICON_BTN_W`×`ICON_BTN_H`, radius 4, 0.5 opacity, 1 on hover with a background). The E package can use it for the bell too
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
    let _fullscreen = window.is_fullscreen(); // In fullscreen the TS only drops the `.tab` decoration line; the workspace has no such line here, so nothing to change
    if collapsed {
        return render_corner(&t, bell, cx);
    }

    div()
        .id("app-titlebar")
        .relative()
        .flex()
        .flex_none()
        .h(px(TITLEBAR_H))
        // Only the strip above the sidebar (the workspace goes all the way up, #350); collapsed is `render_corner`
        .w(gpui::px(sidebar_w + 2.0))
        .on_click(|ev: &ClickEvent, window, _| {
            if ev.click_count() == 2 {
                window.titlebar_double_click();
            }
        })
        // Dragging the bar moves the window (the native drag is off, see `start_window_drag`)
        .on_mouse_down(MouseButton::Left, |ev: &MouseDownEvent, _, cx| arm_window_drag(ev, cx))
        .on_mouse_move(|ev: &MouseMoveEvent, _, cx| track_window_drag(ev, cx))
        .on_mouse_up(MouseButton::Left, |_: &MouseUpEvent, _, cx| disarm_window_drag(cx))
        // Left segment: mirrors the sidebar width and continues the sidebar's right border, so the vertical line runs from y=0
        .child(
            div()
                .flex_none()
                .h_full()
                .w(gpui::px(sidebar_w))
                .bg(t.bg_soft),
        )
        .child(div().flex_none().w(px(2.0)).h_full().when(hot, |d| d.bg(t.accent)))
        .when(crate::app::is_dev_instance(), |d| {
            d.child(div().absolute().left(px(BELL_LEFT + ICON_BTN_W + 14.0)).top_0().h(px(CONTROLS_H)).flex().items_center().child(dev_tag(&t)))
        })
        // Update pill (#200): right end of the titlebar, only while a newer release is waiting
        .when_some(update_pill(&t, cx), |d, pill| d.child(div().absolute().right(px(10.0)).top_0().h(px(CONTROLS_H)).flex().items_center().child(pill)))
        // Button group: absolutely positioned, visible with the sidebar expanded or collapsed
        .child(
            div()
                .absolute()
                .left(px(CONTROLS_LEFT))
                .top_0()
                .h(px(CONTROLS_H))
                .flex()
                .items_center()
                .gap(px(ICON_BTN_GAP))
                .child(
                    icon_button("titlebar-sidebar-toggle", "icons/titlebar-sidebar-toggle.svg", 16.0, cx)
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

/// Width (window px) of the collapsed-sidebar corner block -- traffic lights, buttons, update pill -- as drawn last frame. The pane in
/// the top-left corner starts its tab strip after it (#365); 0 while the sidebar is expanded.
#[derive(Default, Clone, Copy)]
pub struct CornerInset(pub f32);
impl Global for CornerInset {}

/// Gap between the last thing in the corner block and the first tab (design px)
const CORNER_TRAILING_GAP: f32 = 6.0;

/// Sidebar collapsed (#365): no full-width bar any more. The traffic lights, the buttons and the update pill sit in a block in the
/// top-left corner, over the top-left pane's tab strip, which starts after it; the rest of the top row is the panes' own tab strips.
/// Dragging the block moves the window, like the empty part of a tab strip does (#350).
fn render_corner(t: &crate::theme::Theme, bell: AnyElement, cx: &mut App) -> AnyElement {
    div()
        .id("app-titlebar")
        .absolute()
        .top_0()
        .left_0()
        .h(px(CONTROLS_H))
        .flex()
        .items_center()
        .on_click(|ev: &ClickEvent, window, _| {
            if ev.click_count() == 2 {
                window.titlebar_double_click();
            }
        })
        .on_mouse_down(MouseButton::Left, |ev: &MouseDownEvent, _, cx| arm_window_drag(ev, cx))
        .on_mouse_move(|ev: &MouseMoveEvent, _, cx| track_window_drag(ev, cx))
        .on_mouse_up(MouseButton::Left, |_: &MouseUpEvent, _, cx| disarm_window_drag(cx))
        .child(div().flex_none().w(px(CONTROLS_LEFT)).h_full())
        .child(
            icon_button("titlebar-sidebar-toggle", "icons/titlebar-sidebar-toggle.svg", 16.0, cx)
                .tooltip(crate::tooltip::tip(ts!("titlebar.collapse_sidebar")))
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    window.dispatch_action(Box::new(app_act::ToggleSidebar), cx);
                }),
        )
        .child(bell)
        .when(crate::app::is_dev_instance(), |d| d.child(div().flex_none().ml(px(8.0)).child(dev_tag(t))))
        .when_some(update_pill(t, cx), |d, pill| d.child(div().flex_none().ml(px(8.0)).child(pill)))
        .child(div().flex_none().w(px(CORNER_TRAILING_GAP)).h_full())
        // Measure the block for the corner pane's tab strip. A change is seen one frame late, so ask for that frame
        .child(
            gpui::canvas(
                |b, window, cx| {
                    let w = f32::from(b.size.width);
                    if cx.try_global::<CornerInset>().map(|c| c.0) != Some(w) {
                        cx.set_global(CornerInset(w));
                        window.refresh();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .into_any_element()
}

/// dev instance (dev.sh passes MAKIT_APP_NAME): a loud name tag next to the buttons, so a dev window is never mistaken for the real one (#242)
fn dev_tag(t: &crate::theme::Theme) -> gpui::Div {
    div()
        .flex_none()
        .px(px(6.0))
        .rounded(px(4.0))
        .bg(t.warning)
        .text_color(t.bg)
        .text_size(px(11.0))
        .font_weight(gpui::FontWeight::BOLD)
        .child(crate::app::app_name())
}

/// The update pill (#200), only while a newer release is waiting.
fn update_pill(t: &crate::theme::Theme, cx: &App) -> Option<AnyElement> {
    let release = crate::update::available(cx)?;
    let busy = matches!(crate::update::status(cx), crate::update::Status::Installing(_));
    let label: gpui::SharedString = if busy { tr!("update.pill_installing").into() } else { ts!("update.pill", version = release.version.clone()).into() };
    let tip = ts!("update.pill_tip", version = release.version.clone());
    let theme = t.clone();
    Some(
        div()
            .id("update-pill")
            // Smaller (#370): 16px high instead of 20, so it no longer fills the bar up to the window's top edge
            .px(px(7.0))
            .h(px(PILL_H))
            .flex()
            .items_center()
            .rounded_full()
            .bg(theme.accent)
            .text_color(theme.accent_fg)
            .text_size(px(10.0))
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
            })
            .into_any_element(),
    )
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
