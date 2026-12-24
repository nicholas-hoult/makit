//! First-run quick setup card (#356): a small card floating over the window's bottom-right corner that walks a new user through the
//! few settings that make makit worth using and are otherwise buried in Settings: system notifications, the Claude Code hook, and
//! the look (theme + language).
//!
//! It is shown while `prefs.onboarding_done` is false: a brand-new install starts there, a state file from before the field existed
//! reads as already done (see `persist::state`), "Do not show again" / "Done" set it, and Settings › About clears it again.
//! It cannot live on the welcome card: the first launch already opens a shell tab, so that card (shown only when a pane has no tab)
//! is never seen by a new user.
//!
//! The decisions that can be wrong (which step is done, how far along, which swatches) are pure functions below with tests; the view
//! only paints them. Nothing is changed for the user without a click: the hook is written only when "Install" is pressed.

use std::time::Duration;

use gpui::{div, prelude::*, AnyElement, AsyncApp, ClickEvent, Context, Entity, FontWeight, Hsla, Render, SharedString, Window};

use crate::overlays::settings::{language_label, language_menu_items, NotifyHooks, SettingsView};
use crate::overlays::style::{action_btn, RADIUS, RADIUS_LG};
use crate::state::AppState;
use crate::theme::builtin::builtin_themes;
use crate::theme::derive::{is_light, ThemeSource};
use crate::theme::{to_hsla, ActiveTheme, Theme};
use crate::ui_scale::px;
use crate::{tr, ts};

/// The themes offered as swatches before "all": four dark, four light, in a fixed order so the row does not shuffle.
pub const SWATCH_IDS: [&str; 8] = ["embark", "catppuccin-mocha", "tokyonight", "carbonfox", "github-light-default", "dayfox", "porcelain", "letterpress"];

/// What the system says about notifications. `Settings` shows the same three states (`NotifyHooks::permission`: `Some(true)` allowed,
/// `Some(false)` not allowed, `None` still reading); macOS does not let us tell "never asked" from "refused", so the card treats both as
/// "not allowed" and its hint says where to switch it on if no system prompt appears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotifyStep {
    Loading,
    NotAllowed,
    Allowed,
}

pub fn notify_step(permission: Option<bool>) -> NotifyStep {
    match permission {
        None => NotifyStep::Loading,
        Some(false) => NotifyStep::NotAllowed,
        Some(true) => NotifyStep::Allowed,
    }
}

/// The Claude Code hook row. Only ever shown when Claude Code was detected: there is nothing to hook into otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookStep {
    NotInstalled,
    Installing,
    Installed,
    Failed(String),
}

/// `(done, total)` over the required rows: notifications always, the hook only when it is shown (`hook` is `None` when Claude Code was not
/// detected). The look row is optional and never counts.
pub fn progress(notify: NotifyStep, hook: Option<&HookStep>) -> (usize, usize) {
    let total = 1 + usize::from(hook.is_some());
    let done = usize::from(notify == NotifyStep::Allowed) + usize::from(matches!(hook, Some(HookStep::Installed)));
    (done, total)
}

pub fn all_done(progress: (usize, usize)) -> bool {
    progress.0 == progress.1
}

fn swatch_sources() -> Vec<ThemeSource> {
    let all = builtin_themes();
    SWATCH_IDS.iter().filter_map(|id| all.iter().find(|t| t.id == *id).cloned()).collect()
}

/// A theme's three swatch dots: its red, green and blue. Missing entries are skipped rather than guessed.
fn swatch_dots(t: &ThemeSource) -> Vec<Hsla> {
    [1usize, 2, 4].iter().filter_map(|i| t.ansi.get(*i)).map(|c| to_hsla(c)).collect()
}

enum Mark {
    Done,
    Todo,
    Busy,
    Failed,
}

pub struct OnboardingCard {
    state: Entity<AppState>,
    hook: HookStep,
    /// "All themes" grid open (instead of the eight swatches)
    all_themes: bool,
}

impl OnboardingCard {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let hook = if makit_core::hook::claude_hook_installed() { HookStep::Installed } else { HookStep::NotInstalled };
        // The system's answer to the notification prompt arrives later and does not tell us: repaint once a second while the card is up.
        cx.spawn(async move |this, cx: &mut AsyncApp| loop {
            cx.background_executor().timer(Duration::from_millis(1000)).await;
            let alive = this.update(cx, |t, cx| {
                if !t.state.read(cx).prefs.onboarding_done {
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
        Self { state, hook, all_themes: false }
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.onboarding_done = true));
    }

    fn install_hook(&mut self, cx: &mut Context<Self>) {
        if self.hook == HookStep::Installing {
            return;
        }
        self.hook = HookStep::Installing;
        cx.notify();
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let r = cx.background_executor().spawn(async { makit_core::hook::install_claude_hook() }).await;
            match &r {
                Ok(s) => log::info!(target: "hook", "first-run card installed the Claude Code hook: {s}"),
                Err(e) => log::error!(target: "hook", "first-run card: installing the Claude Code hook failed: {e}"),
            }
            let _ = this.update(cx, |t, cx| {
                t.hook = match r {
                    Ok(_) => HookStep::Installed,
                    Err(e) => HookStep::Failed(e),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn swatch(&self, theme: &Theme, t: &ThemeSource, selected: bool, with_name: bool, cx: &mut Context<Self>) -> AnyElement {
        let id = t.id.clone();
        let button = div()
            .id(SharedString::from(format!("ob-sw-{}", t.id)))
            .w(px(if with_name { 84.0 } else { 40.0 }))
            .h(px(if with_name { 40.0 } else { 28.0 }))
            .flex_none()
            .rounded(px(8.0))
            .bg(to_hsla(&t.bg))
            .border_1()
            .border_color(theme.border_strong)
            .when(selected, |d| d.border_2().border_color(theme.accent))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .cursor_pointer()
            .children(swatch_dots(t).into_iter().map(|c| div().size(px(6.0)).rounded_full().bg(c)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| SettingsView::apply_theme(&this.state, id.clone(), None, cx)));
        if !with_name {
            return button.into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .child(button)
            .child(
                div()
                    .w(px(84.0))
                    .text_center()
                    .text_size(px(11.0))
                    .text_color(if selected { theme.fg } else { theme.fg_muted })
                    .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(if selected { format!("{} ✓", t.name) } else { t.name.clone() }),
            )
            .into_any_element()
    }
}

fn mark_circle(theme: &Theme, mark: Mark) -> gpui::Div {
    let base = div().flex_none().size(px(22.0)).rounded_full().flex().items_center().justify_center().text_size(px(12.0)).font_weight(FontWeight::BOLD);
    match mark {
        Mark::Done => base.bg(theme.success).text_color(theme.bg).child("✓"),
        Mark::Failed => base.bg(theme.danger).text_color(theme.bg).child("✕"),
        Mark::Busy => base.border_2().border_color(theme.accent),
        Mark::Todo => base.border_2().border_color(theme.border_strong),
    }
}

/// One step: mark, title and one line of explanation on the left, the status word at the right. Callers append the buttons.
fn step_row(theme: &Theme, mark: Mark, title: SharedString, desc: SharedString, status: SharedString, tone: Hsla) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(16.0))
        .py(px(12.0))
        .border_t_1()
        .border_color(theme.border)
        .child(mark_circle(theme, mark))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(theme.fg).child(title))
                .child(div().text_size(px(12.0)).text_color(theme.fg_muted).child(desc)),
        )
        .child(div().flex_none().text_size(px(12.0)).font_weight(FontWeight::SEMIBOLD).text_color(tone).child(status))
}

fn primary_btn(theme: &Theme, id: &'static str, label: SharedString) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(12.0))
        .py(px(5.0))
        .text_size(px(12.0))
        .line_height(px(15.0))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(theme.accent)
        .text_color(theme.accent_fg)
        .rounded(px(RADIUS))
        .cursor_pointer()
        .child(label)
}

/// Gap between the card and the window's right / bottom edges (design px)
const CARD_MARGIN: f32 = 16.0;
/// Card width when the window has room for it (design px)
const CARD_WIDTH: f32 = 540.0;

/// Card width and maximum height in window pixels for a `viewport_w` x `viewport_h` window at UI scale `scale`: the preferred width,
/// narrowed so the card keeps its margin on both sides, and a height cap that keeps the top margin too, so the card never runs off the
/// window (the rows scroll instead).
pub(crate) fn card_box(viewport_w: f32, viewport_h: f32, scale: f32) -> (f32, f32) {
    let margin = CARD_MARGIN * scale;
    let w = (CARD_WIDTH * scale).min(viewport_w - 2.0 * margin).max(0.0);
    let max_h = (viewport_h - 2.0 * margin).max(0.0);
    (w, max_h)
}

impl Render for OnboardingCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let vp = window.viewport_size();
        let (card_w, card_max_h) = card_box(f32::from(vp.width), f32::from(vp.height), crate::ui_scale::get());
        let (language, theme_id, chosen, claude_found) = {
            let s = self.state.read(cx);
            (s.prefs.language.clone(), s.prefs.theme.id.clone(), s.prefs.theme.chosen, s.tools.claude())
        };
        let hooks = cx.try_global::<NotifyHooks>().cloned();
        let permission = hooks.as_ref().and_then(|h| (h.permission)(cx));
        let notify = notify_step(permission);
        let hook = claude_found.then(|| self.hook.clone());
        let prog = progress(notify, hook.as_ref());
        let finished = all_done(prog);

        // ---- header ----
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(16.0))
            .pt(px(14.0))
            .pb(px(10.0))
            .child(div().text_size(px(15.0)).font_weight(FontWeight::SEMIBOLD).text_color(theme.fg).child(if finished { tr!("onboarding.all_done") } else { tr!("onboarding.title") }))
            .when(!finished, |d| d.child(div().text_size(px(12.0)).text_color(theme.fg_muted).child(ts!("onboarding.progress", done = prog.0, total = prog.1))))
            .child(div().flex_1())
            .child(
                div()
                    .id("ob-dismiss")
                    .text_size(px(12.0))
                    .text_color(theme.fg_muted)
                    .cursor_pointer()
                    .hover(|d| d.text_color(theme.fg))
                    .child(tr!("onboarding.dismiss"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.finish(cx))),
            );

        // ---- notifications ----
        let (n_mark, n_status, n_tone) = match notify {
            NotifyStep::Loading => (Mark::Todo, tr!("onboarding.notify.loading"), theme.fg_muted),
            NotifyStep::NotAllowed => (Mark::Todo, tr!("onboarding.notify.not_allowed"), theme.attention),
            NotifyStep::Allowed => (Mark::Done, tr!("onboarding.notify.allowed"), theme.success),
        };
        let n_desc = if notify == NotifyStep::NotAllowed { ts!("onboarding.notify.desc_denied") } else { ts!("onboarding.notify.desc") };
        let notify_row = step_row(&theme, n_mark, tr!("onboarding.notify.title"), n_desc.into(), n_status, n_tone).map(|row| match notify {
            NotifyStep::Loading => row,
            NotifyStep::NotAllowed => row.child(primary_btn(&theme, "ob-allow", tr!("onboarding.notify.allow")).on_click(cx.listener(|_, _: &ClickEvent, window, cx| {
                if let Some(h) = cx.try_global::<NotifyHooks>().cloned() {
                    (h.request_permission)(window, cx);
                }
            }))),
            NotifyStep::Allowed => row.child(action_btn(&theme, "ob-test", tr!("onboarding.notify.test")).on_click(cx.listener(|_, _: &ClickEvent, window, cx| {
                if let Some(h) = cx.try_global::<NotifyHooks>().cloned() {
                    (h.send_test)(window, cx);
                }
            }))),
        });

        // ---- the Claude Code hook (only when Claude Code was found) ----
        let hook_row = hook.map(|step| {
            let (mark, status, tone, desc) = match &step {
                HookStep::NotInstalled => (Mark::Todo, tr!("onboarding.hook.not_installed"), theme.attention, ts!("onboarding.hook.desc")),
                HookStep::Installing => (Mark::Busy, tr!("onboarding.hook.installing"), theme.fg_muted, ts!("onboarding.hook.desc_installing")),
                HookStep::Installed => (Mark::Done, tr!("onboarding.hook.installed"), theme.success, ts!("onboarding.hook.desc_installed")),
                HookStep::Failed(e) => (Mark::Failed, tr!("onboarding.hook.failed"), theme.danger, e.clone()),
            };
            step_row(&theme, mark, tr!("onboarding.hook.title"), desc.into(), status, tone).map(|row| match step {
                HookStep::NotInstalled => row.child(primary_btn(&theme, "ob-hook", tr!("onboarding.hook.install")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.install_hook(cx)))),
                HookStep::Failed(_) => row.child(action_btn(&theme, "ob-hook-retry", tr!("onboarding.hook.retry")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.install_hook(cx)))),
                HookStep::Installing | HookStep::Installed => row,
            })
        });

        // ---- look: theme + language (optional, never counted) ----
        let follow_selected = !chosen;
        let follow_btn = div()
            .id("ob-follow")
            .flex_none()
            .px(px(12.0))
            .py(px(4.0))
            .text_size(px(12.0))
            .rounded(px(RADIUS))
            .cursor_pointer()
            .border_2()
            .border_color(if follow_selected { theme.accent } else { theme.border_strong })
            .text_color(theme.fg)
            .when(follow_selected, |d| d.font_weight(FontWeight::SEMIBOLD))
            .child(tr!("settings.language.system"))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| SettingsView::follow_system(&this.state, cx)));
        let sources = if self.all_themes { builtin_themes() } else { swatch_sources() };
        let selected = |t: &ThemeSource| chosen && t.id == theme_id;
        let toggle_all = div()
            .id("ob-all-themes")
            .text_size(px(12.0))
            .text_color(theme.accent)
            .cursor_pointer()
            .child(if self.all_themes { tr!("onboarding.look.fewer") } else { ts!("onboarding.look.all", n = builtin_themes().len()).into() })
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.all_themes = !this.all_themes;
                cx.notify();
            }));
        let theme_area: AnyElement = if self.all_themes {
            let group = |light: bool, title: SharedString, this: &Self, cx: &mut Context<Self>| {
                let items: Vec<AnyElement> = sources.iter().filter(|t| is_light(&t.bg) == light).map(|t| this.swatch(&theme, t, selected(t), true, cx)).collect();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(div().text_size(px(11.0)).text_color(theme.fg_muted).child(title))
                    .child(div().flex().flex_wrap().gap_x(px(12.0)).gap_y(px(10.0)).children(items))
            };
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(group(false, tr!("settings.theme.dark"), self, cx))
                .child(group(true, tr!("settings.theme.light"), self, cx))
                .child(toggle_all)
                .into_any_element()
        } else {
            let items: Vec<AnyElement> = sources.iter().map(|t| self.swatch(&theme, t, selected(t), false, cx)).collect();
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(follow_btn)
                .child(div().flex_none().w(px(1.0)).h(px(20.0)).bg(theme.border))
                .children(items)
                .child(toggle_all)
                .into_any_element()
        };
        let state_for_menu = self.state.clone();
        let language_btn = action_btn(&theme, "ob-lang", ts!("onboarding.look.language", name = language_label(&language))).on_click(cx.listener(move |_, ev: &ClickEvent, window, cx| {
            let state = state_for_menu.clone();
            crate::overlays::show_context_menu(ev.position(), window, cx, move |cx| language_menu_items(&state, cx));
        }));
        let look_row = div()
            .px(px(16.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(theme.border)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(div().flex_none().size(px(22.0)).rounded_full().border_2().border_color(theme.border))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(theme.fg).child(tr!("onboarding.look.title")))
                                    .child(div().text_size(px(12.0)).text_color(theme.fg_muted).child(tr!("onboarding.look.optional"))),
                            )
                            .child(div().text_size(px(12.0)).text_color(theme.fg_muted).child(tr!("onboarding.look.desc"))),
                    )
                    .child(language_btn),
            )
            .child(div().pl(px(34.0)).child(theme_area));

        let footer = div().when(finished, |d| {
            d.flex().justify_end().px(px(16.0)).py(px(12.0)).border_t_1().border_color(theme.border).child(
                primary_btn(&theme, "ob-finish", tr!("onboarding.finish")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.finish(cx))),
            )
        });

        // Floating, bottom-right, above the workspace and below menus. `occlude` keeps clicks on the card from reaching the terminal behind it.
        div()
            .absolute()
            .right(px(CARD_MARGIN))
            .bottom(px(CARD_MARGIN))
            .w(gpui::px(card_w))
            .max_h(gpui::px(card_max_h))
            .occlude()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_LG))
            .bg(theme.bg)
            .border_1()
            .border_color(theme.border_strong)
            .shadow_lg()
            .text_color(theme.fg)
            .child(header)
            // The rows scroll inside the card when the window is too short (the expanded theme grid is the tall part); header and footer stay put.
            .child(div().id("ob-body").flex_shrink().min_h_0().overflow_y_scroll().child(notify_row).children(hook_row).child(look_row))
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why this is tested: the card floats at the bottom-right with a fixed width; in a short or narrow window it ran off the top / left
    /// edge (the expanded 18-theme grid is ~500px tall), cutting off the header and its "don't show again" link with no way to reach them.
    #[test]
    fn card_fits_inside_small_windows() {
        assert_eq!(card_box(1280.0, 820.0, 1.0), (540.0, 788.0), "roomy window: preferred width, height capped at the window minus margins");
        assert_eq!(card_box(500.0, 400.0, 1.0), (468.0, 368.0), "narrow and short: keeps a 16px margin on every side");
        assert_eq!(card_box(1280.0, 820.0, 1.25), (675.0, 780.0), "UI scale grows the card and its margins together");
        assert_eq!(card_box(10.0, 10.0, 1.0), (0.0, 0.0), "never negative");
    }

    /// Why this is tested: the card's wording ("1 / 2", "all set") and the Finish button both hang on this count. If the optional look
    /// row or a hidden hook row were counted, a new user without Claude Code could never reach "all set".
    #[test]
    fn progress_counts_the_required_rows_only() {
        assert_eq!(progress(NotifyStep::Loading, None), (0, 1));
        assert_eq!(progress(NotifyStep::NotAllowed, None), (0, 1));
        assert_eq!(progress(NotifyStep::Allowed, None), (1, 1), "no Claude Code: the hook row is not shown and not counted");
        assert_eq!(progress(NotifyStep::Allowed, Some(&HookStep::NotInstalled)), (1, 2));
        assert_eq!(progress(NotifyStep::NotAllowed, Some(&HookStep::Installed)), (1, 2));
        assert_eq!(progress(NotifyStep::Allowed, Some(&HookStep::Installing)), (1, 2), "installing is not done");
        assert_eq!(progress(NotifyStep::Allowed, Some(&HookStep::Failed("x".into()))), (1, 2), "a failed install is not done");
        assert_eq!(progress(NotifyStep::Allowed, Some(&HookStep::Installed)), (2, 2));
    }

    #[test]
    fn all_done_only_when_every_shown_row_is_done() {
        assert!(all_done((1, 1)));
        assert!(all_done((2, 2)));
        assert!(!all_done((1, 2)));
        assert!(!all_done((0, 1)));
    }

    #[test]
    fn notification_permission_maps_to_three_steps() {
        assert_eq!(notify_step(None), NotifyStep::Loading);
        assert_eq!(notify_step(Some(false)), NotifyStep::NotAllowed);
        assert_eq!(notify_step(Some(true)), NotifyStep::Allowed);
    }

    /// Every swatch id must be a real built-in theme, half dark and half light, each with its three dots: a typo or a removed theme would
    /// silently shrink the row or leave a swatch without colours.
    #[test]
    fn swatches_are_real_themes_half_dark_half_light() {
        let s = swatch_sources();
        assert_eq!(s.len(), SWATCH_IDS.len(), "every id resolves to a built-in theme");
        assert_eq!(s.iter().filter(|t| !is_light(&t.bg)).count(), 4);
        assert_eq!(s.iter().filter(|t| is_light(&t.bg)).count(), 4);
        for t in &s {
            assert_eq!(swatch_dots(t).len(), 3, "{} has red, green and blue", t.id);
        }
    }

    /// The card's strings exist in every language (a missing key would show the raw key on a new user's first screen).
    #[test]
    fn every_string_is_translated() {
        let keys = [
            "onboarding.title", "onboarding.progress", "onboarding.all_done", "onboarding.dismiss", "onboarding.finish",
            "onboarding.notify.title", "onboarding.notify.desc", "onboarding.notify.desc_denied", "onboarding.notify.loading",
            "onboarding.notify.not_allowed", "onboarding.notify.allowed", "onboarding.notify.allow", "onboarding.notify.test",
            "onboarding.hook.title", "onboarding.hook.desc", "onboarding.hook.desc_installing", "onboarding.hook.desc_installed",
            "onboarding.hook.not_installed", "onboarding.hook.installing", "onboarding.hook.installed", "onboarding.hook.failed",
            "onboarding.hook.install", "onboarding.hook.retry", "onboarding.look.title", "onboarding.look.optional", "onboarding.look.desc",
            "onboarding.look.all", "onboarding.look.fewer", "onboarding.look.language", "settings.about.reopen_onboarding",
        ];
        for locale in makit_core::i18n::LOCALES.iter().copied() {
            for k in keys {
                assert_ne!(ts!(k, locale = locale), k, "{locale}: no translation for {k}");
            }
        }
    }
}
