//! Settings panel ⌘, (after App.tsx:2424-2686 + App.css `.settings-*`). Esc closes it (#224: the Tauri version couldn't).
//!
//! Not ported: the 「列表显示 → 顶部需要操作区域」 (List display → top action area) switch (`makit-show-attention`, read nowhere, #224 dead switch).
//! Notification auth status / request auth / test notification belong to the E notifications package: it plugs in via `set_notify_hooks`; until then 「读取中…」 (Loading...) shows.

use crate::{tr, ts};
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    div, prelude::*, svg, App, AsyncApp, ClickEvent, Context, Entity, EventEmitter, FocusHandle, FontWeight, Global, PathPromptOptions,
    PromptButton, PromptLevel, SharedString, Window,
};
// #277: design sizes follow the whole-interface scale; `open_theme_menu`'s own real-bounds math stays in real
// pixels explicitly, see the comment there.
use crate::ui_scale::px;

use super::shortcuts::{shortcut_groups, ShortcutRow};
use super::style::*;
use super::MenuItem;
use crate::actions::{keymap, overlays as act};
use crate::persist::state::CapacityPrefs;
use crate::state::capacity;
use crate::state::AppState;
use crate::theme::derive::{is_light, ThemeSource};
use crate::theme::{builtin::builtin_themes, itermcolors::import_itermcolors, ActiveTheme, Theme};

// ---------- Pure logic ----------

// The pane landing-icon set data lives in `workspace::flash` (the flash badge uses it too); only referenced here, no second copy
use crate::workspace::flash::{pane_icons_for, PANE_ICON_SETS};

/// Imported themes with the same id overwrite in place (position unchanged); new ones are appended
pub fn upsert_imported(list: &[ThemeSource], t: ThemeSource) -> Vec<ThemeSource> {
    let mut out = list.to_vec();
    match out.iter_mut().find(|x| x.id == t.id) {
        Some(x) => *x = t,
        None => out.push(t),
    }
    out
}

/// Display order in the theme menu: built-in dark → built-in light → imported (matches `open_theme_menu`)
pub fn theme_menu_order(imported: &[ThemeSource]) -> Vec<String> {
    let builtin = builtin_themes();
    let dark = builtin.iter().filter(|t| !is_light(&t.bg));
    let light = builtin.iter().filter(|t| is_light(&t.bg));
    dark.chain(light).chain(imported.iter()).map(|t| t.id.clone()).collect()
}

/// Which theme to use after deleting the imported `deleted`: it was the current theme → the one above it in the menu (the one below if it was first); otherwise → keep current
pub fn theme_after_delete(order: &[String], current: &str, deleted: &str) -> String {
    if current != deleted {
        return current.to_string();
    }
    let i = order.iter().position(|id| id == deleted).unwrap_or(0);
    let neighbour = if i > 0 { order.get(i - 1) } else { order.get(1) };
    neighbour.cloned().unwrap_or_else(|| builtin_themes().remove(0).id)
}

/// Site for finding themes and downloading `.itermcolors` (the official successor site of iTerm2-Color-Schemes). Use its GitHub repo for bulk downloads
pub const THEME_SITE: &str = "https://terminalthemes.com/";

/// Maximum width of the theme dropdown (doesn't stretch even when the select box is wider)
const THEME_MENU_MAX_W: f32 = 560.0;

/// Whether to switch themes after deleting the imported theme `deleted` (#256 A6): only if it was **explicitly chosen and is the current theme** switch to the one above it in the menu;
/// when never chosen (following the system) the stored id isn't what's actually in use, and deleting another theme must not turn auto mode into a fixed one
pub fn switch_after_delete(order: &[String], chosen: bool, current: &str, deleted: &str) -> Option<String> {
    (chosen && current == deleted).then(|| theme_after_delete(order, current, deleted))
}

pub const HOVER_MODES: [(&str, &str); 3] = [("always", "settings.hover.always"), ("cmd", "settings.hover.cmd"), ("off", "settings.hover.off")];

/// Menu items for the session resource cap eviction policy (ids match the saved strings, see `capacity::policy_from_str`)
pub const CAPACITY_POLICIES: [(&str, &str); 3] = [("auto", "settings.capacity.policy.auto"), ("ask", "settings.capacity.policy.ask"), ("off", "settings.capacity.policy.off")];

// ---------- Notifications package interface ----------

/// System notification capability provided by the E notifications package. `permission`: Some(true) allowed / Some(false) not allowed / None loading
#[derive(Clone)]
pub struct NotifyHooks {
    pub permission: Rc<dyn Fn(&App) -> Option<bool>>,
    pub request_permission: Rc<dyn Fn(&mut Window, &mut App)>,
    /// Send a test banner; when not authorized the implementer shows its own warning dialog
    pub send_test: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl Global for NotifyHooks {}

pub fn set_notify_hooks(h: NotifyHooks, cx: &mut App) {
    cx.set_global(h);
}

// ---------- View ----------

pub enum SettingsEvent {
    Close,
}

pub struct SettingsView {
    state: Entity<AppState>,
    focus: FocusHandle,
    scroll: gpui::ScrollHandle,
    scrollbar: Entity<crate::scrollbar::Scrollbar>,
    /// The theme select box's position in the window this frame (written by `on_children_prepainted`); the dropdown opens against it
    theme_select: Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// Environment check (#283): None = not run yet
    doctor: Option<Vec<makit_core::doctor::Check>>,
    doctor_running: bool,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

/// Show a one-line message in a system dialog (NSAlert)
fn message(window: &mut Window, cx: &mut App, level: PromptLevel, title: &str, detail: &str) {
    let _ = window.prompt(level, title, Some(detail), &[PromptButton::ok(tr!("common.ok"))], cx);
}

impl SettingsView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let scroll = gpui::ScrollHandle::new();
        let scrollbar = crate::scrollbar::Scrollbar::handle(&scroll, cx);
        Self { state, focus, scroll, scrollbar, theme_select: Rc::new(std::cell::Cell::new(None)), doctor: None, doctor_running: false }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(crate) fn apply_theme(state: &Entity<AppState>, id: String, imported: Option<Vec<ThemeSource>>, cx: &mut App) {
        state.update(cx, |s, cx| {
            s.update_prefs(cx, |p| {
                p.theme.id = id;
                p.theme.chosen = true; // theme explicitly chosen: stop following system appearance (#256 A6)
                if let Some(v) = imported {
                    p.theme.imported = v;
                }
            })
        });
        crate::theme::auto::refresh(state, cx);
    }

    /// 「跟随系统」 (Follow system): clear "explicitly chosen", so the theme goes back to auto-picking by system appearance (#256 A6)
    pub(crate) fn follow_system(state: &Entity<AppState>, cx: &mut App) {
        state.update(cx, |s, cx| s.update_prefs(cx, |p| p.theme.chosen = false));
        crate::theme::auto::refresh(state, cx);
    }

    fn open_theme_menu(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        // Open against the select box: left-aligned, right below it, same width (at most THEME_MENU_MAX_W); fall back to the mouse position only without bounds
        let (pos, min_w) = match self.theme_select.get() {
            // `b` is the select box's real on-screen bounds; `pos` stays in that same real-pixel space (plus a
            // scaled gap), but `min_w` feeds into render_menu's own menu_width(...).max(min_w) -- which the caller
            // scales exactly once -- so it has to come back out of real pixels into the same unscaled design units
            // menu_width already works in (#277), or the select box's own width would get scaled a second time.
            Some(b) => (gpui::point(b.origin.x, b.origin.y + b.size.height + px(2.0)), Some((f32::from(b.size.width) / crate::ui_scale::get()).min(THEME_MENU_MAX_W))),
            None => (ev.position(), None),
        };
        super::show_searchable_menu(pos, &tr!("settings.theme.search"), min_w, window, cx, move |cx| {
            let p = &state.read(cx).prefs.theme;
            let (current, chosen) = (p.id.clone(), p.chosen);
            let pick = |t: &ThemeSource| {
                let (state, id) = (state.clone(), t.id.clone());
                let mut colors = vec![crate::theme::to_hsla(&t.bg)];
                colors.extend((1..=6).filter_map(|i| t.ansi.get(i)).map(|c| crate::theme::to_hsla(c)));
                MenuItem::action(t.name.clone(), move |_, cx| Self::apply_theme(&state, id.clone(), None, cx)).checked(chosen && t.id == current).preview(colors)
            };
            let builtin = builtin_themes();
            let follow = state.clone();
            let mut items = vec![MenuItem::action(tr!("settings.language.system"), move |_, cx| Self::follow_system(&follow, cx)).checked(!chosen), MenuItem::header(tr!("settings.theme.dark"))];
            items.extend(builtin.iter().filter(|t| !is_light(&t.bg)).map(pick));
            items.push(MenuItem::header(tr!("settings.theme.light")));
            items.extend(builtin.iter().filter(|t| is_light(&t.bg)).map(pick));
            if !p.imported.is_empty() {
                items.push(MenuItem::header(tr!("settings.theme.import")));
                items.extend(p.imported.iter().map(|t| {
                    let (state, id) = (state.clone(), t.id.clone());
                    pick(t).removable(move |_, cx| Self::delete_imported_theme(&state, &id, cx))
                }));
            }
            items
        });
    }

    /// Pick a file → parse → save, overwriting by id → switch to it right away; on failure show a system error dialog 「导入失败」 (Import failed)
    fn import_itermcolors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(tr!("settings.theme.import").into()) });
        let (state, handle) = (self.state.clone(), window.window_handle());
        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path): Option<PathBuf> = paths.into_iter().next() else { return };
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let result = std::fs::read_to_string(&path).map_err(|e| ts!("settings.theme.read_failed", error = e)).and_then(|xml| import_itermcolors(&name, &xml));
            let _ = cx.update_window(handle, |_, window, cx| match result {
                Ok(t) => {
                    let list = upsert_imported(&state.read(cx).prefs.theme.imported, t.clone());
                    Self::apply_theme(&state, t.id, Some(list), cx);
                }
                Err(e) => message(window, cx, PromptLevel::Critical, &tr!("settings.theme.import_failed"), &e),
            });
        })
        .detach();
    }

    /// Delete an imported theme; if it is the explicitly chosen current theme, switch to the one above it in the menu (`switch_after_delete`), otherwise just drop it from the list
    fn delete_imported_theme(state: &Entity<AppState>, id: &str, cx: &mut App) {
        let p = state.read(cx).prefs.theme.clone();
        let next = switch_after_delete(&theme_menu_order(&p.imported), p.chosen, &p.id, id);
        let list: Vec<ThemeSource> = p.imported.into_iter().filter(|t| t.id != id).collect();
        match next {
            Some(next) => Self::apply_theme(state, next, Some(list), cx),
            None => {
                state.update(cx, |s, cx| s.update_prefs(cx, |pp| pp.theme.imported = list));
                crate::theme::auto::refresh(state, cx);
            }
        }
    }

    fn open_language_menu(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        super::show_context_menu(ev.position(), window, cx, move |cx| language_menu_items(&state, cx));
    }

    fn open_icon_menu(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        super::show_context_menu(ev.position(), window, cx, move |cx| {
            let cur = state.read(cx).prefs.pane_icons.clone();
            PANE_ICON_SETS
                .iter()
                .map(|set| {
                    let (state, id) = (state.clone(), set.id.to_string());
                    let checked = id == cur;
                    MenuItem::action(ts!(set.name), move |_, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.pane_icons = id.clone()))).checked(checked)
                })
                .collect()
        });
    }

    fn adjust_capacity(&mut self, f: impl FnOnce(&mut CapacityPrefs), cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.update_prefs(cx, |p| f(&mut p.capacity)));
    }

    fn open_capacity_policy_menu(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        super::show_context_menu(ev.position(), window, cx, move |cx| {
            let cur = state.read(cx).prefs.capacity.eviction_policy.clone();
            CAPACITY_POLICIES
                .iter()
                .map(|(id, label)| {
                    let (state, id) = (state.clone(), id.to_string());
                    let checked = id == cur;
                    MenuItem::action(ts!(*label), move |_, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.capacity.eviction_policy = id.clone()))).checked(checked)
                })
                .collect()
        });
    }

    fn open_hover_menu(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        super::show_context_menu(ev.position(), window, cx, move |cx| {
            let cur = state.read(cx).prefs.sidebar.hover_mode.clone();
            HOVER_MODES
                .iter()
                .map(|(id, label)| {
                    let (state, id) = (state.clone(), id.to_string());
                    let checked = id == cur;
                    MenuItem::action(ts!(*label), move |_, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.sidebar.hover_mode = id.clone()))).checked(checked)
                })
                .collect()
        });
    }

    /// Run the environment check in the background (asks the login shell and runs a few `--version`, takes seconds), refresh results when done
    fn run_doctor(&mut self, cx: &mut Context<Self>) {
        if self.doctor_running {
            return;
        }
        self.doctor_running = true;
        cx.notify();
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let checks = cx.background_executor().spawn(async { makit_core::doctor::run() }).await;
            let _ = this.update(cx, |s, cx| {
                s.doctor = Some(checks);
                s.doctor_running = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn install_hook(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let r = cx.background_executor().spawn(async { makit_core::hook::install_claude_hook() }).await;
            match &r {
                Ok(s) => log::info!(target: "hook", "install Claude Code hook: {s}"),
                Err(e) => log::error!(target: "hook", "installing the Claude Code hook failed: {e}"),
            }
            let _ = cx.update_window(handle, |_, window, cx| match r {
                Ok(s) if s == "already_installed" => message(window, cx, PromptLevel::Info, &tr!("settings.hook.title"), &tr!("settings.hook.already")),
                Ok(_) => message(window, cx, PromptLevel::Info, &tr!("settings.hook.title"), &tr!("settings.hook.done")),
                Err(e) => message(window, cx, PromptLevel::Critical, &tr!("settings.hook.failed"), &e),
            });
        })
        .detach();
    }
}

/// The language menu: "follow system" plus every language under its own name, the current one checked. Shared with the first-run card (#356).
pub(crate) fn language_menu_items(state: &Entity<AppState>, cx: &App) -> Vec<MenuItem> {
    let cur = state.read(cx).prefs.language.clone();
    std::iter::once(crate::i18n::PREF_SYSTEM)
        .chain(makit_core::i18n::LOCALES.iter().copied())
        .map(|pref| {
            let state = state.clone();
            MenuItem::action(language_label(pref), move |_, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.language = pref.to_string())))
                .checked(language_matches(&cur, pref))
        })
        .collect()
}

/// Menu / select label for a language preference: "follow system" is written in the current language, every real
/// language under its own name (so it stays readable after a wrong switch).
pub(crate) fn language_label(pref: &str) -> String {
    match pref {
        crate::i18n::PREF_SYSTEM => ts!("settings.language.system"),
        code if makit_core::i18n::LOCALES.contains(&code) => crate::i18n::language_name(code),
        _ => ts!("settings.language.system"),
    }
}

/// Whether the stored preference is the menu entry `pref` (unknown stored values count as "follow system").
fn language_matches(stored: &str, pref: &str) -> bool {
    if makit_core::i18n::LOCALES.contains(&stored) {
        stored == pref
    } else {
        pref == crate::i18n::PREF_SYSTEM
    }
}

/// A "− value +" row for a numeric setting (the three session cap thresholds): label on the left, stepper on the right, taking a full row
/// like the other setting rows (toggle/select_box)
fn stepper_row(theme: &Theme, label: &str, dec: gpui::Stateful<gpui::Div>, value: String, inc: gpui::Stateful<gpui::Div>) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .mt(px(8.0))
        .child(div().text_size(px(12.0)).text_color(theme.fg).child(label.to_string()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(dec)
                .child(div().w(px(56.0)).text_size(px(12.0)).text_color(theme.fg).text_center().child(value))
                .child(inc),
        )
}

fn select_box(theme: &Theme, id: &'static str, label: impl Into<SharedString>) -> gpui::Stateful<gpui::Div> {
    // `.settings-select`: --bg background, --border border, 6px 8px, 12px
    div()
        .id(id)
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .bg(theme.bg_soft)
        .text_color(theme.fg)
        .border_1()
        .border_color(theme.border)
        .rounded(px(RADIUS))
        .px(px(10.0))
        .py(px(7.0))
        .text_size(px(12.0))
        .cursor_pointer()
        .child(label.into())
        .child(div().text_color(theme.fg_subtle).child("▾"))
}

/// Environment check results: one row per item, severity mark on the left, title / details / manual fix hint on the right
fn doctor_results(theme: &Theme, checks: &[makit_core::doctor::Check]) -> gpui::Div {
    use makit_core::doctor::Level;
    div().mt(px(10.0)).flex().flex_col().gap(px(8.0)).children(checks.iter().map(|c| {
        let color = match c.level {
            Level::Pass => theme.success,
            Level::Warn => theme.warning,
            Level::Fail => theme.danger,
            Level::Unknown => theme.fg_subtle,
        };
        let mut text = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(2.0))
            .child(div().text_size(px(12.0)).text_color(theme.fg).child(c.title.clone()))
            .child(div().text_size(px(11.0)).text_color(theme.fg_muted).child(c.detail.clone()));
        if !c.fix.is_empty() {
            text = text.child(div().text_size(px(11.0)).text_color(theme.fg_subtle).child(format!("→ {}", c.fix)));
        }
        div()
            .flex()
            .items_start()
            .gap(px(8.0))
            .child(div().w(px(36.0)).flex_none().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(color).child(c.level.label()))
            .child(text)
    }))
}

fn shortcut_row(theme: &Theme, r: &ShortcutRow, last: bool) -> gpui::Div {
    let key = |k: &String| kbd(theme, k.clone(), theme.fg, 6.0);
    let keys = if r.range {
        div().flex().items_center().justify_end().gap(px(3.0)).child(key(&r.keys[0])).child(div().opacity(0.45).text_size(px(10.0)).child("–")).child(key(&r.keys[1]))
    } else {
        div().flex().flex_wrap().items_center().justify_end().gap(px(3.0)).children(r.keys.iter().map(key))
    };
    // One table row (#349): the action on the left, its key caps right-aligned in their own column, a hairline between rows.
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(12.0))
        .py(px(6.0))
        .text_size(px(12.0))
        .text_color(theme.fg)
        .when(!last, |d| d.border_b_1().border_color(theme.border.opacity(0.6)))
        .child(div().flex_1().min_w_0().child(r.desc.clone()))
        .child(keys.w(px(148.0)).flex_none())
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let prefs = self.state.read(cx).prefs.clone();
        let vp = window.viewport_size();
        let label = |t: &str| div().text_size(px(11.0)).text_color(theme.fg_muted).mb(px(8.0)).font_weight(FontWeight::MEDIUM).child(t.to_string());
        let hint = |t: &str| div().text_size(px(11.0)).text_color(theme.fg_muted).mt(px(6.0)).child(t.to_string());
        // Each section is a rounded card on the modal's chrome colour (#349); inputs inside use the chrome colour so they read as inset
        let section = || div().mx(px(12.0)).mb(px(8.0)).px(px(14.0)).py(px(12.0)).rounded(px(RADIUS_MD)).bg(theme.bg);
        let toggle = |id: &'static str, on: bool, text: gpui::SharedString| {
            div().id(id).flex().items_center().gap(px(8.0)).text_size(px(13.0)).cursor_pointer().child(check_box(&theme, on, false, 16.0)).child(text)
        };
        let set_notify = |f: fn(&mut crate::persist::state::NotifyPrefs)| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| this.state.update(cx, |s, cx| s.update_prefs(cx, |p| f(&mut p.notify))))
        };
        let effective_id = crate::theme::auto::effective_theme_id(prefs.theme.chosen, &prefs.theme.id, crate::theme::auto::system_is_dark(cx));
        let theme_name = Theme::by_id(effective_id, &prefs.theme.imported).source.name;
        let theme_name = if prefs.theme.chosen { theme_name } else { ts!("settings.theme.follow_system", name = theme_name) };
        let swatches = (0..8).map(|i| div().flex_1().min_w_0().h(px(14.0)).rounded(px(2.0)).bg(theme.ansi[i]).border_1().border_color(theme.border));
        let icons = pane_icons_for(&prefs.pane_icons);
        let icon_name = ts!(PANE_ICON_SETS.iter().find(|s| s.id == prefs.pane_icons).unwrap_or(&PANE_ICON_SETS[0]).name);
        let hover_name = ts!(HOVER_MODES.iter().find(|m| m.0 == prefs.sidebar.hover_mode).unwrap_or(&HOVER_MODES[0]).1);
        let hooks = cx.try_global::<NotifyHooks>().cloned();
        let permission = hooks.as_ref().and_then(|h| (h.permission)(cx));
        let accent_text = theme.var("--accent-text");

        let groups = shortcut_groups(&keymap());
        let shortcut_groups_el = groups.iter().enumerate().map(|(i, g)| {
            let n = g.rows.len();
            div()
                .when(i + 1 < groups.len(), |d| d.mb(px(14.0)))
                .child(div().text_size(px(11.0)).text_color(accent_text).font_weight(FontWeight::MEDIUM).mb(px(6.0)).child(ts!(g.title)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .rounded(px(RADIUS))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.bg_soft)
                        .children(g.rows.iter().enumerate().map(|(k, r)| shortcut_row(&theme, r, k + 1 == n))),
                )
        });
        // Column captions of the table, shown once above all groups
        let shortcut_head = div()
            .flex()
            .gap(px(12.0))
            .px(px(12.0))
            .mb(px(8.0))
            .text_size(px(10.0))
            .text_color(theme.fg_muted)
            .child(div().flex_1().child(tr!("settings.shortcuts.col_action")))
            .child(div().w(px(148.0)).flex_none().flex().justify_end().child(tr!("settings.shortcuts.col_keys")));

        div()
            .id("settings-backdrop")
            .key_context("Overlay Settings")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &act::Dismiss, _, cx| cx.emit(SettingsEvent::Close)))
            .absolute()
            .size_full()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close)))
            .child(
                div()
                    .id("settings-modal")
                    .occlude()
                    .w((vp.width * 0.5).max(px(420.0)).min(px(700.0)))
                    .max_h(vp.height * 0.8)
                    .bg(theme.bg_soft)
                    .border_1()
                    .border_color(theme.border_strong)
                    .rounded(px(RADIUS_LG))
                    .shadow(vec![shadow(12.0, 40.0, theme.var("--shadow-strong"))])
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(18.0))
                            .pt(px(14.0))
                            .pb(px(10.0))
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr!("settings.title"))
                            .child(
                                div()
                                    .id("settings-close")
                                    .px(px(6.0))
                                    .text_size(px(18.0))
                                    .text_color(theme.fg_muted)
                                    .cursor_pointer()
                                    .hover({
                                        let fg = theme.fg;
                                        move |s| s.text_color(fg)
                                    })
                                    .child("×")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
                            ),
                    )
                    .child(
                        // The scrollbar is a sibling of the scroll container, absolutely positioned (see the scrollbar.rs header)
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .child(
                        div()
                            .id("settings-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .pt(px(2.0))
                            .pb(px(6.0))
                            // Language (#71)
                            .child(
                                section()
                                    .child(label(&tr!("settings.language.title")))
                                    .child(select_box(&theme, "language-select", language_label(&prefs.language)).on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.open_language_menu(ev, window, cx))))
                                    .child(hint(&tr!("settings.language.hint"))),
                            )
                            // Appearance theme
                            .child(
                                section()
                                    .child(label(&tr!("settings.theme.title")))
                                    .child({
                                        let cell = self.theme_select.clone();
                                        div()
                                            .w_full()
                                            .on_children_prepainted(move |b, _, _| cell.set(b.first().copied()))
                                            .child(select_box(&theme, "theme-select", theme_name).on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.open_theme_menu(ev, window, cx))))
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(4.0))
                                            .mt(px(8.0))
                                            .px(px(8.0))
                                            .py(px(6.0))
                                            .bg(theme.bg)
                                            .border_1()
                                            .border_color(theme.border)
                                            .rounded(px(RADIUS))
                                            .children(swatches),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .mt(px(8.0))
                                            .child(action_btn(&theme, "import-iterm", tr!("settings.theme.import_iterm")).on_click(cx.listener(|this, _, window, cx| this.import_itermcolors(window, cx))))
                                            .child(action_btn(&theme, "get-themes", tr!("settings.theme.download")).on_click(|_, _, cx| cx.open_url(THEME_SITE)))
                                    )
                                    .child(hint(&tr!("settings.theme.hint"))),
                            )
                            // Pane landing icons
                            .child(
                                section()
                                    .child(label(&tr!("settings.icons.title")))
                                    .child(select_box(&theme, "icon-select", icon_name).on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.open_icon_menu(ev, window, cx))))
                                    .child(if icons.is_empty() {
                                        div().mt(px(6.0)).child(hint(&tr!("settings.icons.none_hint")))
                                    } else {
                                        div().flex().flex_wrap().gap(px(8.0)).mt(px(6.0)).children(icons.iter().enumerate().map(|(i, ic)| {
                                            div()
                                                .w(px(30.0))
                                                .flex()
                                                .flex_col()
                                                .items_center()
                                                .gap(px(1.0))
                                                .child({
                                                    use crate::workspace::flash::{icon_kind, IconKind, GLYPH_ANSI};
                                                    let tint = theme.ansi[GLYPH_ANSI[i]];
                                                    match icon_kind(ic) {
                                                        IconKind::Glyph(path) => div().h(px(19.0)).flex().items_center().child(svg().path(path).size(px(16.0)).text_color(tint)),
                                                        IconKind::Text(t) => div().h(px(19.0)).flex().items_center().font(mono_font()).font_weight(FontWeight::BOLD).text_size(px(10.0)).text_color(tint).child(t),
                                                        IconKind::Plain(t) => div().text_size(px(17.0)).line_height(px(19.0)).child(t),
                                                    }
                                                })
                                                .child(div().text_size(px(9.0)).text_color(theme.fg_muted).child((i + 1).to_string()))
                                        }))
                                    })
                                    .child(hint(&tr!("settings.icons.hint"))),
                            )
                            // System notifications
                            .child(
                                section()
                                    .child(label(&tr!("settings.notify.title")))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.0))
                                            .child(toggle("n-system", prefs.notify.system, tr!("settings.notify.enable")).on_click(set_notify(|n| n.system = !n.system)))
                                            .child(toggle("n-approval", prefs.notify.approval, tr!("settings.notify.approval")).on_click(set_notify(|n| n.approval = !n.approval)))
                                            .child(toggle("n-user", prefs.notify.user, tr!("settings.notify.user")).on_click(set_notify(|n| n.user = !n.user)))
                                            // Two items added in #215 (not in the Tauri version): without switches the 「已完成」 (Done) banner and sound can't be turned off
                                            .child(toggle("n-completed", prefs.notify.completed, tr!("settings.notify.completed")).on_click(set_notify(|n| n.completed = !n.completed)))
                                            .child(toggle("n-sound", prefs.notify.sound, tr!("settings.notify.sound")).on_click(set_notify(|n| n.sound = !n.sound))),
                                    )
                                    .child(hint(&tr!("settings.notify.hint")))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .text_size(px(11.0))
                                            .text_color(theme.fg_muted)
                                            .mt(px(6.0))
                                            .child(tr!("settings.notify.permission"))
                                            .map(|d| match permission {
                                                Some(true) => d.child(div().font_weight(FontWeight::BOLD).child(tr!("settings.notify.allowed"))),
                                                Some(false) => d
                                                    .child(div().font_weight(FontWeight::BOLD).child(tr!("settings.notify.denied")))
                                                    .child(tr!("settings.notify.denied_hint"))
                                                    .child(
                                                        div()
                                                            .id("req-perm")
                                                            .text_color(accent_text)
                                                            .underline()
                                                            .cursor_pointer()
                                                            .child(tr!("settings.notify.request"))
                                                            .on_click(cx.listener(|_, _, window, cx| {
                                                                if let Some(h) = cx.try_global::<NotifyHooks>().cloned() {
                                                                    (h.request_permission)(window, cx);
                                                                }
                                                            })),
                                                    ),
                                                None => d.child(tr!("settings.notify.loading")),
                                            }),
                                    )
                                    .child(action_btn(&theme, "send-test", tr!("settings.notify.send_test")).mt(px(8.0)).on_click(cx.listener(|_, _, window, cx| {
                                        match cx.try_global::<NotifyHooks>().cloned() {
                                            Some(h) => (h.send_test)(window, cx),
                                            None => message(window, cx, PromptLevel::Warning, &tr!("settings.notify.send_failed"), &tr!("settings.notify.not_wired")),
                                        }
                                    })))
                                    .child(hint(&tr!("settings.notify.test_hint")))
                                    .child(action_btn(&theme, "install-hook", tr!("settings.hook.install")).mt(px(8.0)).on_click(cx.listener(|this, _, window, cx| this.install_hook(window, cx))))
                                    .child(hint(&tr!("settings.hook.hint"))),
                            )
                            // Diagnostics (#254): hand over the log directory and diagnostic info when something goes wrong
                            .child(
                                section()
                                    .child(label(&tr!("settings.diagnostics.title")))
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(8.0))
                                            .child(action_btn(&theme, "open-logs", tr!("settings.diagnostics.open_logs")).on_click(|_, _, cx| {
                                                if let Some(dir) = crate::logging::log_dir() {
                                                    let _ = std::fs::create_dir_all(&dir);
                                                    cx.reveal_path(&dir);
                                                }
                                            }))
                                            .child(action_btn(&theme, "copy-diagnostics", tr!("settings.diagnostics.copy")).on_click(|_, _, cx| {
                                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(crate::logging::diagnostics_text()));
                                                super::show_toast(tr!("settings.diagnostics.copied"), super::toast::COPY_OK, cx);
                                            })),
                                    )
                                    .child(hint(&tr!("settings.diagnostics.hint")))
                                    // Environment check (#283)
                                    .child(
                                        div()
                                            .mt(px(10.0))
                                            .flex()
                                            .gap(px(8.0))
                                            .child(
                                                action_btn(
                                                    &theme,
                                                    "run-doctor",
                                                    if self.doctor_running { tr!("settings.doctor.running") } else { tr!("settings.doctor.run") },
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| this.run_doctor(cx))),
                                            )
                                            .when_some(self.doctor.clone(), |d, checks| {
                                                d.child(action_btn(&theme, "copy-doctor", tr!("settings.doctor.copy")).on_click(move |_, _, cx| {
                                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(crate::logging::doctor_text(&checks)));
                                                    super::show_toast(tr!("settings.doctor.copied"), super::toast::COPY_OK, cx);
                                                }))
                                            }),
                                    )
                                    .when_some(self.doctor.as_ref(), |d, checks| d.child(doctor_results(&theme, checks)))
                                    .child(hint(&tr!("settings.doctor.hint"))),
                            )
                            // Updates (#200)
                            .child(
                                section()
                                    .child(label(&tr!("settings.update.title")))
                                    .child(div().flex().child(
                                        action_btn(&theme, "check-update", tr!("settings.update.check")).on_click(|_, _, cx| crate::update::check_now(true, cx)),
                                    ))
                                    .child(hint(&tr!("settings.update.hint"))),
                            )
                            // About (#199): bug reports need the version number
                            .child(
                                section()
                                    .child(label(&tr!("settings.about.title")))
                                    .child(div().text_size(px(12.0)).text_color(theme.fg).child(concat!("makit ", env!("CARGO_PKG_VERSION"))))
                                    .child(hint(&tr!("settings.about.hint")))
                                    // #356: bring the first-run quick setup card back
                                    .child(
                                        action_btn(&theme, "reopen-onboarding", tr!("settings.about.reopen_onboarding"))
                                            .mt(px(8.0))
                                            .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.onboarding_done = false)))),
                                    ),
                            )
                            // Conversation view (#231)
                            .child(
                                section()
                                    .child(label(&tr!("settings.reflow.title")))
                                    .child(toggle("reflow-view", prefs.reflow_view, tr!("settings.reflow.toggle")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.reflow_view = !p.reflow_view)))))
                                    .child(hint(&tr!("settings.reflow.hint"))),
                            )
                            // Local session API (#299)
                            .child(
                                section()
                                    .child(label(&tr!("settings.link.title")))
                                    .child(toggle("link-enabled", prefs.link_enabled, tr!("settings.link.toggle")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.link_enabled = !p.link_enabled)))))
                                    .child(hint(&tr!("settings.link.hint")))
                                    .child(toggle("link-write-enabled", prefs.link_write_enabled, tr!("settings.link.write_toggle")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.link_write_enabled = !p.link_write_enabled)))))
                                    .child(hint(&tr!("settings.link.write_hint"))),
                            )
                            // Sessions started from makit (#351): an opt-in note about makit for their context
                            .child(
                                section()
                                    .child(label(&tr!("settings.session.title")))
                                    .child(toggle("session-context", prefs.session_context, tr!("settings.session.toggle")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.session_context = !p.session_context));
                                        crate::app::refresh_session_settings(&this.state, cx);
                                    })))
                                    .child(hint(&tr!("settings.session.hint")))
                                    // What the switch really does right now: on alone does not prove the note file is there
                                    .child({
                                        use makit_core::statusline_store::NoteStatus;
                                        let status = dirs::home_dir().map(|h| makit_core::statusline_store::note_status(&h, prefs.session_context)).unwrap_or(NoteStatus::Off);
                                        let (text, color) = match status {
                                            NoteStatus::Ready => (tr!("settings.session.state_ready"), theme.fg),
                                            NoteStatus::Missing => (tr!("settings.session.state_missing"), theme.accent),
                                            NoteStatus::Off => (tr!("settings.session.state_off"), theme.fg_muted),
                                        };
                                        div().id("session-note-status").text_size(px(11.0)).text_color(color).mt(px(6.0)).child(text)
                                    }),
                            )
                            // Session resource cap + eviction policy (#316/#D-2090)
                            .child({
                                let cap = prefs.capacity.clone();
                                let (min_a, max_a, step_a) = capacity::MAX_ACTIVE_RANGE;
                                let (min_m, max_m, step_m) = capacity::MIN_FREE_MEM_PERCENT_RANGE;
                                let (min_l, max_l, step_l) = capacity::MAX_LOAD_1M_RANGE;
                                let policy_name = ts!(CAPACITY_POLICIES.iter().find(|(id, _)| *id == cap.eviction_policy).unwrap_or(&CAPACITY_POLICIES[1]).1);
                                section()
                                    .child(label(&tr!("settings.capacity.title")))
                                    .child(stepper_row(
                                        &theme,
                                        &tr!("settings.capacity.max_active"),
                                        action_btn(&theme, "cap-active-dec", "－")
                                            .on_click(cx.listener(move |this, _, _, cx| this.adjust_capacity(|p| p.max_active = capacity::step_u32(p.max_active, -step_a, min_a, max_a), cx))),
                                        cap.max_active.to_string(),
                                        action_btn(&theme, "cap-active-inc", "＋")
                                            .on_click(cx.listener(move |this, _, _, cx| this.adjust_capacity(|p| p.max_active = capacity::step_u32(p.max_active, step_a, min_a, max_a), cx))),
                                    ))
                                    .child(stepper_row(
                                        &theme,
                                        &tr!("settings.capacity.min_free_mem"),
                                        action_btn(&theme, "cap-mem-dec", "－").on_click(cx.listener(move |this, _, _, cx| {
                                            this.adjust_capacity(|p| p.min_free_mem_percent = capacity::step_u32(p.min_free_mem_percent, -step_m, min_m, max_m), cx)
                                        })),
                                        format!("{}%", cap.min_free_mem_percent),
                                        action_btn(&theme, "cap-mem-inc", "＋").on_click(cx.listener(move |this, _, _, cx| {
                                            this.adjust_capacity(|p| p.min_free_mem_percent = capacity::step_u32(p.min_free_mem_percent, step_m, min_m, max_m), cx)
                                        })),
                                    ))
                                    .child(stepper_row(
                                        &theme,
                                        &tr!("settings.capacity.max_load"),
                                        action_btn(&theme, "cap-load-dec", "－")
                                            .on_click(cx.listener(move |this, _, _, cx| this.adjust_capacity(|p| p.max_load_1m = capacity::step_f32(p.max_load_1m, -step_l, min_l, max_l), cx))),
                                        format!("{:.1}", cap.max_load_1m),
                                        action_btn(&theme, "cap-load-inc", "＋")
                                            .on_click(cx.listener(move |this, _, _, cx| this.adjust_capacity(|p| p.max_load_1m = capacity::step_f32(p.max_load_1m, step_l, min_l, max_l), cx))),
                                    ))
                                    .child(div().mt(px(10.0)).child(select_box(&theme, "capacity-policy-select", policy_name).on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.open_capacity_policy_menu(ev, window, cx)))))
                                    .child(hint(&tr!("settings.capacity.hint")))
                            })
                            // Hover detail card
                            .child(
                                section()
                                    .child(label(&tr!("settings.hover.title")))
                                    .child(select_box(&theme, "hover-select", hover_name).on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.open_hover_menu(ev, window, cx))))
                                    .child(hint(&tr!("settings.hover.hint"))),
                            )
                            // Shortcuts (read from the single keymap)
                            .child(section().child(label(&tr!("settings.shortcuts.title"))).child(shortcut_head).children(shortcut_groups_el))
                            )
                            .child(self.scrollbar.clone()),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_icon_sets_have_nine_or_none() {
        for s in PANE_ICON_SETS {
            assert!(s.icons.len() == 9 || (s.id == "none" && s.icons.is_empty()), "{}", s.id);
        }
        assert_eq!(pane_icons_for("code")[0], "glyph:terminal");
        assert_eq!(pane_icons_for("???")[0], "glyph:terminal", "认不出的回到默认套");
    }

    #[test]
    fn imported_theme_same_name_overwrites_in_place() {
        let t = |id: &str, bg: &str| ThemeSource { id: id.into(), name: id.into(), bg: bg.into(), fg: "#fff".into(), ansi: vec![], selection: None };
        let list = vec![t("imported:a", "#000"), t("imported:b", "#111")];
        let out = upsert_imported(&list, t("imported:a", "#222"));
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].bg, "#222", "同名覆盖、位置不变");
        let out = upsert_imported(&list, t("imported:c", "#333"));
        assert_eq!(out.last().unwrap().id, "imported:c");
    }

    fn imported(id: &str) -> ThemeSource {
        ThemeSource { id: id.into(), name: id.into(), bg: "#000000".into(), fg: "#ffffff".into(), ansi: vec![], selection: None }
    }

    /// Why test: after deleting the imported theme in use, a bug shows up as falling back to some random theme (it used to always go to the first dark one), or pointing at a deleted id and garbling colors
    #[test]
    fn deleting_current_imported_theme_falls_back_to_the_one_above() {
        let list = [imported("imported:a"), imported("imported:b"), imported("imported:c")];
        let order = theme_menu_order(&list);
        assert_eq!(theme_after_delete(&order, "imported:b", "imported:b"), "imported:a", "上面是上一个导入的");
        assert_eq!(theme_after_delete(&order, "imported:c", "imported:c"), "imported:b");
        let above_first = theme_after_delete(&order, "imported:a", "imported:a");
        let light_last = order[order.iter().position(|i| i == "imported:a").unwrap() - 1].clone();
        assert_eq!(above_first, light_last, "第一个导入的上面是浅色内置的最后一套");
        assert!(!above_first.starts_with("imported:"));
    }

    #[test]
    fn deleting_another_imported_theme_keeps_the_current_one() {
        let list = [imported("imported:a"), imported("imported:b")];
        let order = theme_menu_order(&list);
        assert_eq!(theme_after_delete(&order, "dracula", "imported:b"), "dracula");
        assert_eq!(theme_after_delete(&order, "imported:a", "imported:b"), "imported:a");
    }

    /// Why test: deleting an imported theme while following the system, if treated as "chose a new theme", silently turns auto mode into a fixed one
    #[test]
    fn deleting_a_theme_only_switches_when_the_current_chosen_one_goes() {
        let order = theme_menu_order(&[imported("imported:a"), imported("imported:b")]);
        assert_eq!(switch_after_delete(&order, true, "imported:b", "imported:b"), Some("imported:a".to_string()), "选了它又删了它：切到上面那个");
        assert_eq!(switch_after_delete(&order, true, "nord", "imported:b"), None, "删的不是当前主题：不动");
        assert_eq!(switch_after_delete(&order, false, "imported:b", "imported:b"), None, "跟随系统时存着的 id 不是实际在用的：不动，自动模式保持");
        assert_eq!(switch_after_delete(&order, false, "nord", "imported:a"), None);
    }
}
