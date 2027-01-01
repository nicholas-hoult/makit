//! Overlays (package D): generic context menu, toast, ⌘K command palette, ⌘F search bar, session details, recover-cwd dialog, settings ⌘,.
//!
//! All overlays hang off one `OverlayHost` entity (the root view's last child, filling the window, drawn on top);
//! it is also installed as the global `GlobalOverlays`, so other packages call the free functions below without holding the entity.
//!
//! ## Context menu (used by the B sidebar and C workspace)
//!
//! ```ignore
//! use crate::overlays::{self, MenuItem};
//!
//! div().on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
//!     let sid = sid.clone();
//!     overlays::show_context_menu(ev.position, window, cx, move |cx| {
//!         // The closure is called every frame: read AppState here for the **current** state; don't precompute it outside
//!         let pinned = AppState::global(cx).read(cx).is_pinned(&sid);
//!         vec![
//!             MenuItem::action(if pinned { "取消置顶" } else { "置顶" }, {
//!                 let sid = sid.clone();
//!                 move |_window, cx| overlays::session_ops::toggle_pin(&sid, cx)
//!             }),
//!             MenuItem::separator(),
//!             MenuItem::action("关闭右侧", |_, _| {}).disabled(true), // greyed out rather than hidden
//!         ]
//!     });
//!     cx.stop_propagation();
//! }))
//! ```
//!
//! - Position: pass the mouse's window coordinates (`MouseDownEvent::position`); the menu measures itself and clamps to the edges via `clamp_menu_position`
//! - Closing: click outside the menu (left / right button), Esc, or click an item (the menu closes before the handler runs). Focus then returns to the element focused before opening
//! - Handler signature `Fn(&mut Window, &mut App)`: it may open further overlays (details, confirm dialogs, ...)
//!
//! ## Other entry points
//!
//! | Function | Purpose |
//! |---|---|
//! | `show_toast(text, ms, cx)` | Bottom-centered notice; duration constants in `toast::` |
//! | `open_detail(session_id, window, cx)` | Session details panel (sidebar context menu 「查看对话」 (View conversation)) |
//! | `session_ops::*` | Pin / archive (running sessions get a system confirm dialog first) / copy / show in Finder / open session |
//! | `recover::cwd_missing(tab_id, cwd, window, cx)` | Called when the terminal finds its start directory missing (package A); shows a dropdown picker at the bottom of the pane (#239), not an overlay |
//! | `search_bar::report_progress(..)` / `search_bar::set_target(..)` | Interface between the ⌘F search bar and the terminal (package A) |
//!
//! In-panel keys (Esc / Enter / ↑↓ / ⌘Enter, ...) are in `actions::overlays`, context `Overlay`;
//! every overlay's key_context includes `Overlay`. The input box is `text_input::TextInput` (with IME support); other packages can use it too.

pub mod context_menu;
pub mod detail;
pub mod detail_logic;
pub mod icons;
pub mod palette;
pub mod palette_logic;
pub mod recover;
pub mod recover_logic;
pub mod search_bar;
pub mod search_count;
pub mod selftest;
pub mod session_ops;
pub mod settings;
pub mod shortcuts;
pub mod style;
pub mod text_input;
pub mod toast;

use gpui::{
    div, prelude::*, App, Context, Entity, FocusHandle, Focusable, Global, MouseButton, Pixels, Point, SharedString, Subscription, Task,
    Window,
};
// #277: context menu / toast design sizes follow the whole-interface scale, same drop-in as sidebar/render.rs.
use crate::ui_scale::px;

use crate::actions::overlays as act;
use text_input::{TextInput, TextInputEvent};
use crate::state::AppState;
use crate::theme::ActiveTheme;
use crate::workspace::WorkspaceView;
pub use context_menu::{MenuBuilder, MenuItem};
use style::*;

pub struct GlobalOverlays(pub Entity<OverlayHost>);
impl Global for GlobalOverlays {}

/// Get the global overlay host. None early in startup (before the root view is built)
pub fn host(cx: &App) -> Option<Entity<OverlayHost>> {
    cx.try_global::<GlobalOverlays>().map(|g| g.0.clone())
}

/// Pop up a context menu at the mouse. Usage in the file header
pub fn show_context_menu(position: Point<Pixels>, window: &mut Window, cx: &mut App, build: impl Fn(&App) -> Vec<MenuItem> + 'static) {
    if let Some(h) = host(cx) {
        h.update(cx, |h, cx| h.open_menu(position, std::rc::Rc::new(build), window, cx));
    }
}

/// Menu with a search box (dropdowns with many items, e.g. themes): an input on top, typing filters, ↑↓ selects, Enter confirms.
/// `build` returns all items as usual; the shell does the filtering
pub fn show_searchable_menu(position: Point<Pixels>, placeholder: &str, min_w: Option<f32>, window: &mut Window, cx: &mut App, build: impl Fn(&App) -> Vec<MenuItem> + 'static) {
    if let Some(h) = host(cx) {
        let placeholder = placeholder.to_string();
        h.update(cx, |h, cx| h.open_searchable_menu(position, &placeholder, min_w, std::rc::Rc::new(build), window, cx));
    }
}

/// Open the session details panel (sidebar context menu 「查看对话」 (View conversation))
pub fn open_detail(session_id: &str, window: &mut Window, cx: &mut App) {
    open_detail_at(session_id, None, window, cx);
}

/// Same, but after opening jump to and highlight the `jump_to_item` message (⌘K content-match results, #212)
pub fn open_detail_at(session_id: &str, jump_to_item: Option<String>, window: &mut Window, cx: &mut App) {
    if let Some(h) = host(cx) {
        h.update(cx, |h, cx| h.open_detail(session_id, jump_to_item, window, cx));
    }
}

/// Open the ⌘F search bar prefilled with text (terminal context menu 「搜索选中内容」 (Search selection))
pub fn find_in_terminal(initial: Option<String>, window: &mut Window, cx: &mut App) {
    if let Some(h) = host(cx) {
        h.update(cx, |h, cx| h.open_search(initial, window, cx));
    }
}

/// Open settings (sidebar menu 「设置…」 (Settings…); ⌘, goes through the action)
pub fn open_settings(window: &mut Window, cx: &mut App) {
    if let Some(h) = host(cx) {
        h.update(cx, |h, cx| h.open_settings(window, cx));
    }
}

/// Bottom toast, gone after `ms` milliseconds; a new one replaces the old one
pub fn show_toast(text: impl Into<SharedString>, ms: u64, cx: &mut App) {
    if let Some(h) = host(cx) {
        h.update(cx, |h, cx| h.toast(text.into(), ms, cx));
    }
}

/// An open overlay view + the focus before it opened (restored on close)
struct Open<V> {
    view: Entity<V>,
    prev: Option<FocusHandle>,
    _sub: Subscription,
}

impl<V> Open<V> {
    fn close(self, window: &mut Window) {
        if let Some(p) = self.prev {
            window.focus(&p);
        }
    }
}

struct MenuState {
    pos: Point<Pixels>,
    build: MenuBuilder,
    focus: FocusHandle,
    /// Where focus was before opening; restored on close
    prev: Option<FocusHandle>,
    /// Searchable menu: the search box + index of the highlighted selectable item (position in `context_menu::selectable`)
    search: Option<Entity<TextInput>>,
    sel: usize,
    /// Minimum menu width (a dropdown is as wide as the select box that opened it)
    min_w: Option<f32>,
}

pub struct OverlayHost {
    state: Entity<AppState>,
    pub(crate) workspace: Entity<WorkspaceView>,
    menu: Option<MenuState>,
    toast: Option<SharedString>,
    toast_task: Option<Task<()>>,
    palette: Option<Open<palette::PaletteView>>,
    settings: Option<Open<settings::SettingsView>>,
    detail: Option<Open<detail::DetailView>>,
    search: Option<Open<search_bar::SearchBar>>,
}


/// What pressing the shortcut again does (⌘, / ⌘F toggle): not open -> open; open with focus inside -> close; open but focus elsewhere -> refocus
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutToggle {
    Open,
    Close,
    Focus,
}

pub fn shortcut_toggle(is_open: bool, has_focus: bool) -> ShortcutToggle {
    match (is_open, has_focus) {
        (false, _) => ShortcutToggle::Open,
        (true, true) => ShortcutToggle::Close,
        (true, false) => ShortcutToggle::Focus,
    }
}

#[cfg(test)]
mod toggle_tests {
    use super::*;

    /// Why test: wrong in the UI means "⌘, can open but not close" and "⌘F does nothing while focus is elsewhere"
    #[test]
    fn second_press_closes_only_when_focus_is_inside() {
        assert_eq!(shortcut_toggle(false, false), ShortcutToggle::Open);
        assert_eq!(shortcut_toggle(false, true), ShortcutToggle::Open, "没开就别看焦点");
        assert_eq!(shortcut_toggle(true, true), ShortcutToggle::Close);
        assert_eq!(shortcut_toggle(true, false), ShortcutToggle::Focus, "焦点在终端里再按 ⌘F：回到搜索条，不是关掉");
    }
}

/// Close the overlay in a slot (focus restored)
macro_rules! close_slot {
    ($this:ident . $slot:ident, $window:ident, $cx:ident) => {
        if let Some(o) = $this.$slot.take() {
            o.close($window);
            $cx.notify();
        }
    };
}

impl OverlayHost {
    /// Called after the root view builds the sidebar / workspace; also installs itself as the global
    pub fn install(state: Entity<AppState>, workspace: Entity<WorkspaceView>, cx: &mut App) -> Entity<Self> {
        let host = cx.new(|cx| {
            cx.observe(&state, |_, _, cx| cx.notify()).detach();
            Self {
                state,
                workspace,
                menu: None,
                toast: None,
                toast_task: None,
                palette: None,
                settings: None,
                detail: None,
                search: None,
            }
        });
        cx.set_global(GlobalOverlays(host.clone()));
        host
    }

    // ---- ⌘K ----

    /// ⌘K: close if open, open if closed (each open is a new entity = query / cursor / filter bar / history reset)
    pub fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.palette.take() {
            p.close(window);
        } else {
            let prev = window.focused(cx);
            let state = self.state.clone();
            let view = cx.new(|cx| palette::PaletteView::new(state, window, cx));
            let sub = cx.subscribe_in(&view, window, |this, _, ev: &palette::PaletteEvent, window, cx| match ev {
                palette::PaletteEvent::Close => {
                    if let Some(p) = this.palette.take() {
                        p.close(window);
                        cx.notify();
                    }
                }
            });
            self.palette = Some(Open { view, prev, _sub: sub });
        }
        cx.notify();
    }

    // ---- Settings ⌘, ----

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &self.settings {
            window.focus(&s.view.read(cx).focus_handle());
            return;
        }
        let prev = window.focused(cx);
        let state = self.state.clone();
        let view = cx.new(|cx| settings::SettingsView::new(state, window, cx));
        let sub = cx.subscribe_in(&view, window, |this, _, ev: &settings::SettingsEvent, window, cx| match ev {
            settings::SettingsEvent::Close => close_slot!(this.settings, window, cx),
        });
        self.settings = Some(Open { view, prev, _sub: sub });
        cx.notify();
    }

    /// ⌘, toggle: pressing again closes (when focus is inside settings)
    pub fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.settings.as_ref().is_some_and(|s| s.view.read(cx).focus_handle().contains_focused(window, cx));
        match shortcut_toggle(self.settings.is_some(), focused) {
            ShortcutToggle::Close => close_slot!(self.settings, window, cx),
            _ => self.open_settings(window, cx),
        }
    }

    // ---- Session details ----

    pub fn open_detail(&mut self, session_id: &str, jump_to_item: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let prev = match self.detail.take() {
            Some(o) => o.prev,
            None => window.focused(cx),
        };
        let Some(meta) = self.state.read(cx).session(session_id).cloned() else { return };
        let view = cx.new(|cx| detail::DetailView::new(meta, jump_to_item, window, cx));
        let sub = cx.subscribe_in(&view, window, |this, _, ev: &detail::DetailEvent, window, cx| match ev {
            detail::DetailEvent::Close => close_slot!(this.detail, window, cx),
        });
        self.detail = Some(Open { view, prev, _sub: sub });
        cx.notify();
    }

    // ---- ⌘F search bar ----

    pub fn search_bar(&self) -> Option<Entity<search_bar::SearchBar>> {
        self.search.as_ref().map(|o| o.view.clone())
    }

    /// ⌘F toggle: pressing again closes (when focus is in the search bar); with focus in the terminal, refocus the search bar
    pub fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.search.as_ref().is_some_and(|o| o.view.read(cx).focus_handle(cx).contains_focused(window, cx));
        match shortcut_toggle(self.search.is_some(), focused) {
            ShortcutToggle::Close => close_slot!(self.search, window, cx),
            _ => self.open_search(None, window, cx),
        }
    }

    pub fn open_search(&mut self, initial: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(o) = &self.search {
            let v = o.view.clone();
            v.update(cx, |b, cx| {
                if let Some(t) = initial {
                    b.set_text(t, cx);
                }
                b.focus(window, cx);
            });
            return;
        }
        let prev = window.focused(cx);
        let view = cx.new(|cx| search_bar::SearchBar::new(initial, window, cx));
        let sub = cx.subscribe_in(&view, window, |this, _, ev: &search_bar::SearchBarEvent, window, cx| match ev {
            search_bar::SearchBarEvent::Close => close_slot!(this.search, window, cx),
        });
        self.search = Some(Open { view, prev, _sub: sub });
        cx.notify();
    }

    // ---- Context menu ----

    pub fn open_menu(&mut self, pos: Point<Pixels>, build: MenuBuilder, window: &mut Window, cx: &mut Context<Self>) {
        // Right-click while a menu is open: close the old one first (its focus record is dropped; keep the earliest one)
        let prev = match self.menu.take() {
            Some(m) => m.prev,
            None => window.focused(cx),
        };
        let focus = cx.focus_handle();
        window.focus(&focus);
        self.menu = Some(MenuState { pos, build, focus, prev, search: None, sel: 0, min_w: None });
        cx.notify();
    }

    pub fn open_searchable_menu(&mut self, pos: Point<Pixels>, placeholder: &str, min_w: Option<f32>, all: MenuBuilder, window: &mut Window, cx: &mut Context<Self>) {
        let prev = match self.menu.take() {
            Some(m) => m.prev,
            None => window.focused(cx),
        };
        let input = cx.new(|cx| TextInput::new(placeholder.to_string(), cx));
        cx.subscribe(&input, |this, _, _: &TextInputEvent, cx| {
            if let Some(m) = this.menu.as_mut() {
                m.sel = 0;
            }
            cx.notify();
        })
        .detach();
        let filter_input = input.clone();
        let build: MenuBuilder = std::rc::Rc::new(move |cx| context_menu::filter_menu_items(&all(cx), filter_input.read(cx).text()));
        let focus = cx.focus_handle();
        window.focus(&input.focus_handle(cx));
        self.menu = Some(MenuState { pos, build, focus, prev, search: Some(input), sel: 0, min_w });
        cx.notify();
    }

    fn menu_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(m) = self.menu.as_ref() else { return };
        if m.search.is_none() {
            return;
        }
        let count = context_menu::selectable(&(m.build)(cx)).len();
        let sel = context_menu::step_selection(count, m.sel, delta);
        if let Some(m) = self.menu.as_mut() {
            m.sel = sel;
        }
        cx.notify();
    }

    /// Enter: run the highlighted item and close the menu (only searchable menus respond)
    fn menu_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.menu.as_ref() else { return };
        if m.search.is_none() {
            return;
        }
        let items = (m.build)(cx);
        let pick = context_menu::selectable(&items).get(m.sel).copied();
        if let Some(MenuItem::Action { handler, .. }) = pick.and_then(|i| items.get(i)).cloned() {
            self.close_menu(window, cx);
            handler(window, cx);
        }
    }

    pub fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(m) = self.menu.take() {
            if let Some(p) = m.prev {
                window.focus(&p);
            }
            cx.notify();
        }
    }

    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// For self-test: which overlays are open now (comma-separated)
    pub fn debug_open(&self) -> String {
        let mut v = Vec::new();
        for (on, name) in [
            (self.palette.is_some(), "palette"),
            (self.settings.is_some(), "settings"),
            (self.search.is_some(), "search"),
            (self.detail.is_some(), "detail"),
            (self.menu.is_some(), "menu"),
            (self.toast.is_some(), "toast"),
        ] {
            if on {
                v.push(name);
            }
        }
        v.join(",")
    }

    fn render_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        use context_menu::*;
        let m = self.menu.as_ref()?;
        let items = (m.build)(cx);
        let theme = cx.theme().clone();
        let max_label = items
            .iter()
            .filter_map(|i| match i {
                MenuItem::Action { label, .. } | MenuItem::Header(label) => Some(measure(label, window)),
                MenuItem::Separator => None,
            })
            .fold(0.0_f32, f32::max);
        let searchable = m.search.is_some();
        let check_slot = has_checks(&items) && !searchable;
        let preview_slot = items.iter().any(|i| matches!(i, MenuItem::Action { preview: Some(_), .. }));
        let remove_slot = has_removable(&items);
        let max_label = max_label + if check_slot { CHECK_W } else { 0.0 } + if remove_slot { REMOVE_W } else { 0.0 } + if preview_slot { PREVIEW_W } else { 0.0 };
        let search = m.search.clone();
        let search_h = if search.is_some() { SEARCH_H } else { 0.0 };
        let selected_item = if search.is_some() { selectable(&items).get(m.sel).copied() } else { None };
        let (w, h) = (menu_width(max_label).max(m.min_w.unwrap_or(0.0)), menu_height(&items) + search_h);
        // clamp_menu_position compares against the real viewport, so it needs the menu's real on-screen size, not
        // the unscaled design-unit total `w`/`h` -- otherwise the clamp boundary would be wrong at any zoom level
        // other than 100% (#277)
        let (w_scaled, h_scaled) = (crate::ui_scale::scaled(w), crate::ui_scale::scaled(h));
        let vp = window.viewport_size();
        let (x, y) = clamp_menu_position(f32::from(m.pos.x), f32::from(m.pos.y), w_scaled, h_scaled, f32::from(vp.width), f32::from(vp.height));
        let host = cx.entity();
        let rows = items.into_iter().enumerate().map(|(i, item)| match item {
            MenuItem::Separator => div().h(px(1.0)).mx(px(6.0)).my(px(4.0)).bg(theme.border).into_any_element(),
            MenuItem::Header(label) => div()
                .h(px(HEADER_H))
                .px(px(ITEM_PAD_X))
                .pt(px(6.0))
                .text_size(px(10.5))
                .line_height(px(14.0))
                .text_color(theme.fg_muted)
                .whitespace_nowrap()
                .child(label)
                .into_any_element(),
            MenuItem::Action { label, disabled, checked, handler, remove, preview } => {
                let host = host.clone();
                let hover = theme.bg_hover;
                let host_for_remove = host.clone();
                let group: SharedString = format!("menu-row-{i}").into();
                div()
                    .id(("menu-item", i))
                    .group(group.clone())
                    .w_full()
                    .h(px(ITEM_H))
                    .px(px(ITEM_PAD_X))
                    .flex()
                    .items_center()
                    .rounded(px(RADIUS))
                    .text_size(px(FONT))
                    .line_height(px(14.0))
                    .whitespace_nowrap()
                    .text_color(if disabled { theme.fg_muted } else { theme.fg })
                    .relative()
                    .when(selected_item == Some(i), |d| d.bg(hover))
                    .when(searchable && checked, |d| {
                        d.child(div().absolute().left(px(3.0)).top(px(6.0)).bottom(px(6.0)).w(px(2.0)).rounded(px(1.0)).bg(theme.accent))
                    })
                    .when(!disabled, |d| {
                        d.cursor_pointer().hover(move |s| s.bg(hover)).on_click(move |_, window, cx| {
                            host.update(cx, |h, cx| h.close_menu(window, cx));
                            handler(window, cx);
                        })
                    })
                    .when(check_slot, |d| d.child(div().w(px(CHECK_W)).flex_none().text_color(theme.accent).child(if checked { "✓" } else { "" })))
                    .when_some(preview, |d, colors| {
                        // Swatch: background + 6 small dots, showing light/dark and palette at a glance
                        let mut it = colors.into_iter();
                        let bg = it.next().unwrap_or(theme.bg);
                        d.child(
                            div()
                                .flex_none()
                                .w(px(PREVIEW_W - 10.0))
                                .h(px(14.0))
                                .mr(px(10.0))
                                .px(px(4.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .rounded(px(3.0))
                                .bg(bg)
                                .border_1()
                                .border_color(theme.border)
                                .children(it.map(|c| div().size(px(4.0)).rounded(px(2.0)).bg(c))),
                        )
                    })
                    .child(div().flex_1().child(label))
                    .when_some(remove, |d, remove| {
                        // ✕ shows only while hovering this row; clicking it only removes, doesn't select the row, and keeps the menu open
                        let (host, danger, fg, subtle) = (host_for_remove, theme.danger, theme.fg, theme.fg_subtle);
                        d.child(
                            div()
                                .id(("menu-item-remove", i))
                                .flex_none()
                                .size(px(18.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(RADIUS))
                                .text_size(px(11.0))
                                .text_color(subtle)
                                .invisible()
                                .group_hover(group, |s| s.visible())
                                .hover(move |s| s.bg(mix_alpha(danger, 0.16)).text_color(fg))
                                .child("✕")
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    remove(window, cx);
                                    host.update(cx, |_, cx| cx.notify());
                                }),
                        )
                    })
                    .into_any_element()
            }
        });
        let close = {
            let host = host.clone();
            move |_: &gpui::MouseDownEvent, window: &mut Window, cx: &mut App| host.update(cx, |h, cx| h.close_menu(window, cx))
        };
        let focus = m.focus.clone();
        Some(
            div()
                .absolute()
                .size_full()
                .child(
                    // Backdrop: clicking outside (left / right button) only closes the menu; elements below don't get the click
                    div()
                        .id("menu-backdrop")
                        .absolute()
                        .size_full()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, close.clone())
                        .on_mouse_down(MouseButton::Right, close),
                )
                .child(
                    div()
                        .id("context-menu")
                        .key_context("Overlay ContextMenu")
                        .track_focus(&focus)
                        .on_action(cx.listener(|this, _: &act::Dismiss, window, cx| this.close_menu(window, cx)))
                        .on_action(cx.listener(|this, _: &act::SelectNext, _, cx| this.menu_step(1, cx)))
                        .on_action(cx.listener(|this, _: &act::SelectPrev, _, cx| this.menu_step(-1, cx)))
                        .on_action(cx.listener(|this, _: &act::Confirm, window, cx| this.menu_confirm(window, cx)))
                        .occlude()
                        .absolute()
                        .left(gpui::px(x))
                        .top(gpui::px(y))
                        .w(gpui::px(w_scaled))
                        .max_h((vp.height - px(16.0)).min(if searchable { px(SEARCH_MENU_MAX_H) } else { gpui::px(f32::MAX) }))
                        .flex()
                        .flex_col()
                        .bg(theme.bg_soft)
                        .border_1()
                        .border_color(theme.border)
                        .rounded(px(RADIUS_MD))
                        .shadow(vec![shadow(8.0, 24.0, theme.var("--shadow-strong"))])
                        .when_some(search, |d, input| {
                            // The search row stays pinned at the top and doesn't scroll with the list
                            d.child(
                                div()
                                    .h(px(SEARCH_H))
                                    .flex_none()
                                    .px(px(ITEM_PAD_X))
                                    .flex()
                                    .items_center()
                                    .border_b_1()
                                    .border_color(theme.border)
                                    .text_size(px(FONT))
                                    .text_color(theme.fg)
                                    .gap(px(8.0))
                                    .child(gpui::svg().path(icons::SEARCH).size(px(14.0)).flex_none().text_color(theme.fg_subtle))
                                    .child(div().flex_1().min_w_0().child(input)),
                            )
                        })
                        .child(div().id("context-menu-rows").flex_1().min_h_0().overflow_y_scroll().p(px(MENU_PAD)).children(rows)),
                )
                .into_any_element(),
        )
    }

    // ---- toast ----

    pub fn toast(&mut self, text: SharedString, ms: u64, cx: &mut Context<Self>) {
        self.toast = Some(text);
        cx.notify();
        // A new toast replaces the old one: the old timer is dropped along with its Task
        self.toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(ms)).await;
            let _ = this.update(cx, |h, cx| {
                h.toast = None;
                cx.notify();
            });
        }));
    }

    fn render_toast(&self, cx: &App) -> Option<gpui::AnyElement> {
        let text = self.toast.clone()?;
        let theme = cx.theme();
        // `.toast`: centered 16px from the bottom, --fg background / --bg text (inverted), 8px 14px, --radius-md, 12px
        Some(
            div()
                .absolute()
                .bottom(px(16.0))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .bg(theme.fg)
                        .text_color(theme.bg)
                        .px(px(14.0))
                        .py(px(8.0))
                        .rounded(px(RADIUS_MD))
                        .text_size(px(12.0))
                        .shadow(vec![shadow(4.0, 12.0, theme.shadow)])
                        .child(text),
                )
                .into_any_element(),
        )
    }
}

impl Render for OverlayHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _stall = crate::stall::section("overlay-render");
        let toast = self.render_toast(cx);
        let menu = self.render_menu(window, cx);
        // A transparent layer filling the window; it has no mouse handlers itself and doesn't block clicks below -- only open overlays do.
        // Stacking order follows the CSS z-index: search bar(150) < ⌘K / settings(200) < toast(1000) < details(2000) < context menu(9999)
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .children(self.search.as_ref().map(|p| p.view.clone()))
            .children(self.palette.as_ref().map(|p| p.view.clone()))
            .children(self.settings.as_ref().map(|p| p.view.clone()))
            .children(toast)
            .children(self.detail.as_ref().map(|p| p.view.clone()))
            .children(menu)
    }
}
