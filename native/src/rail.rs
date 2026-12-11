//! Collapsed-sidebar capsule rail (#347).
//!
//! When the sidebar is collapsed the window used to lose that whole column. It now keeps a narrow strip: one
//! capsule with the three things you reach for most (expand the sidebar, new terminal, search), and the settings
//! button on its own at the bottom-left. Every button only dispatches an existing action, so the rail adds no
//! behaviour of its own; the model below is a plain table so tests can pin the order, the shortcut labels
//! (they must be the real bindings) and the assets without a window.

use gpui::{div, prelude::*, svg, AnyElement, Entity};

use crate::actions::{app as app_act, overlays as ov};
use crate::theme::Theme;
use crate::ui_scale::px;
use crate::workspace::{welcome::key_label, WorkspaceView};
use crate::{tr, ts};

/// Width of the strip that holds the rail (the window gives this much up when the sidebar is collapsed).
pub const RAIL_W: f32 = 52.0;
/// The capsule and the settings button are this wide.
pub const CAPSULE_W: f32 = 36.0;
/// One button inside the capsule.
pub const BUTTON: f32 = 30.0;
/// Gap between the window edge / titlebar and the rail.
pub const MARGIN: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RailButton {
    ExpandSidebar,
    NewTerminal,
    Search,
    Settings,
}

/// One row of the table: what it does, how it looks, and the shortcut it is the mouse twin of.
#[derive(Clone, Copy, Debug)]
pub struct RailSpec {
    pub button: RailButton,
    pub icon: &'static str,
    /// Locale key of the tooltip name. The expand button has its own string, it already carries its shortcut.
    pub tip_key: &'static str,
    /// GPUI keystroke of the real binding; shown after the name and checked against the keymap in tests.
    pub keys: &'static str,
    /// Whether the tooltip is `name + shortcut` (false: the locale string already ends with the shortcut).
    pub append_keys: bool,
}

/// The capsule, top to bottom.
pub const CAPSULE: [RailSpec; 3] = [
    RailSpec { button: RailButton::ExpandSidebar, icon: "icons/titlebar-sidebar-toggle.svg", tip_key: "titlebar.expand_sidebar", keys: "cmd-b", append_keys: false },
    RailSpec { button: RailButton::NewTerminal, icon: "icons/container-new-terminal.svg", tip_key: "shortcut.new_terminal", keys: "cmd-t", append_keys: true },
    RailSpec { button: RailButton::Search, icon: "icons/search.svg", tip_key: "shortcut.command_palette", keys: "cmd-k", append_keys: true },
];

/// The settings button, alone at the bottom-left.
pub const SETTINGS: RailSpec =
    RailSpec { button: RailButton::Settings, icon: "icons/rail-settings.svg", tip_key: "shortcut.settings", keys: "cmd-,", append_keys: true };

pub fn tip_text(spec: &RailSpec) -> String {
    let name = ts!(spec.tip_key);
    if spec.append_keys {
        format!("{name} ({})", key_label(spec.keys))
    } else {
        name
    }
}

fn press(button: RailButton, workspace: &Entity<WorkspaceView>, window: &mut gpui::Window, cx: &mut gpui::App) {
    match button {
        RailButton::ExpandSidebar => window.dispatch_action(Box::new(app_act::ToggleSidebar), cx),
        RailButton::Search => window.dispatch_action(Box::new(ov::TogglePalette), cx),
        RailButton::Settings => window.dispatch_action(Box::new(ov::OpenSettings), cx),
        // NewTab is handled on the workspace element, which is not on the focus path of a click in the rail.
        RailButton::NewTerminal => workspace.update(cx, |w, cx| w.new_tab(cx)),
    }
}

fn button(spec: &'static RailSpec, size: f32, id: &'static str, t: &Theme, workspace: &Entity<WorkspaceView>) -> AnyElement {
    let (b, ws) = (spec.button, workspace.clone());
    let hover = t.bg_hover;
    div()
        .id(id)
        .w(px(size))
        .h(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .tooltip(crate::tooltip::tip(tip_text(spec)))
        .child(svg().path(spec.icon).size(px(15.0)).text_color(t.fg_muted))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            press(b, &ws, window, cx);
        })
        .into_any_element()
}

/// The strip itself: capsule at the top, settings at the bottom. Sits left of the workspace while the sidebar is collapsed.
pub fn render(t: &Theme, workspace: &Entity<WorkspaceView>) -> AnyElement {
    let pill = |d: gpui::Div| d.w(px(CAPSULE_W)).flex().flex_col().items_center().rounded_full().bg(t.bg_soft).border_1().border_color(t.border).shadow_sm();
    div()
        .id("collapsed-rail")
        .flex_none()
        .w(px(RAIL_W))
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .py(px(MARGIN))
        .bg(t.bg)
        .child(
            pill(div())
                .py(px((CAPSULE_W - BUTTON) / 2.0))
                .gap(px(2.0))
                .child(button(&CAPSULE[0], BUTTON, "rail-expand", t, workspace))
                .child(button(&CAPSULE[1], BUTTON, "rail-new", t, workspace))
                .child(button(&CAPSULE[2], BUTTON, "rail-search", t, workspace)),
        )
        .child(div().flex_1())
        .child(pill(div()).h(px(CAPSULE_W)).justify_center().child(button(&SETTINGS, BUTTON, "rail-settings", t, workspace)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::keymap;
    use gpui::AssetSource;

    /// The rail's buttons are mouse twins of keyboard shortcuts. If the label says ⌘T but the binding moved, the tooltip lies;
    /// so each `keys` must resolve to the action the button is documented to stand for.
    #[test]
    fn shortcut_labels_are_the_real_bindings() {
        let km = keymap();
        let action_of = |k: &str| km.iter().find(|s| s.keys == k).map(|s| s.action.name());
        assert_eq!(action_of(CAPSULE[0].keys), Some("makit::ToggleSidebar"));
        assert_eq!(action_of(CAPSULE[1].keys), Some("workspace::NewTab"));
        assert_eq!(action_of(CAPSULE[2].keys), Some("overlays::TogglePalette"));
        assert_eq!(action_of(SETTINGS.keys), Some("overlays::OpenSettings"));
    }

    /// Capsule order is part of the design (expand on top, settings apart at the bottom); a wrong order shows up as a
    /// reshuffled rail. Settings must not be in the capsule.
    #[test]
    fn capsule_order_and_settings_stay_apart() {
        let order: Vec<_> = CAPSULE.iter().map(|s| s.button).collect();
        assert_eq!(order, [RailButton::ExpandSidebar, RailButton::NewTerminal, RailButton::Search]);
        assert!(!order.contains(&RailButton::Settings));
        assert_eq!(SETTINGS.button, RailButton::Settings);
    }

    /// Every icon must be in the embedded asset table, and every tooltip must resolve in all nine locales (a missing key shows
    /// the raw key text in the tooltip).
    #[test]
    fn icons_and_tooltips_exist_in_every_locale() {
        for spec in CAPSULE.iter().chain(std::iter::once(&SETTINGS)) {
            assert!(crate::assets::Assets.load(spec.icon).unwrap().is_some(), "{} is not embedded", spec.icon);
            for loc in makit_core::i18n::LOCALES {
                let text = ts!(spec.tip_key, locale = loc);
                assert!(!text.is_empty() && text != spec.tip_key, "{} missing in {loc}", spec.tip_key);
            }
        }
    }

    /// The expand string carries its own shortcut, the others get it appended: no double or missing label.
    #[test]
    fn tooltip_shows_the_shortcut_exactly_once() {
        assert_eq!(tip_text(&CAPSULE[0]).matches('⌘').count(), 1, "{}", tip_text(&CAPSULE[0]));
        assert!(tip_text(&CAPSULE[1]).ends_with("(⌘T)"), "{}", tip_text(&CAPSULE[1]));
        assert!(tip_text(&CAPSULE[2]).ends_with("(⌘K)"), "{}", tip_text(&CAPSULE[2]));
        assert!(tip_text(&SETTINGS).ends_with("(⌘,)"), "{}", tip_text(&SETTINGS));
    }

    /// The strip must stay narrow: the user gave up the whole column, this is the price. It also has to fit the capsule with margins.
    #[test]
    fn strip_stays_narrow_and_fits_the_capsule() {
        assert!(RAIL_W <= 56.0);
        assert!(CAPSULE_W + 2.0 * MARGIN <= RAIL_W + 0.001);
        assert!(BUTTON <= CAPSULE_W);
    }
}
