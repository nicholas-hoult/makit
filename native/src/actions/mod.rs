//! All actions and the shortcut table -- the **single source of truth** (fixes the "two shortcut tables" in #224).
//!
//! - Actions are declared here grouped by owning package (`actions!`); handlers live in each package's views via `.on_action(...)`.
//! - `keymap()` is the only shortcut table: bound in full at startup (`bind_all`); the welcome card / settings read it to list shortcuts.
//! - Actions not yet implemented have placeholder handlers on the root view (printing "[未实现] …归 X 包" (not implemented, belongs
//!   to package X)); each package deletes the placeholder and adds `.on_action` on its own view -- GPUI bubbles along the focus chain, nearest first.
//!
//! **Adding a shortcut**: (1) add the action to the owning package's `actions!` list; (2) add a line to `keymap()`:
//! `sc("cmd-x", None, Owner::Xxx, "description", Xxx)`; (3) add `.on_action(cx.listener(...))` on the view that handles it.
//! Keys internal to a component (sidebar up/down, panel Enter, ...) also go in this table, scoped by `context` to the component's key_context.
//! `tests` checks that no key is bound twice in the same context.

use gpui::{Action, App, KeyBinding};

/// Which package implements the shortcut (matches the parallel split in TRD #226)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Foundation: already implemented
    F0,
    /// A terminal
    Terminal,
    /// B sidebar
    Sidebar,
    /// C workspace (F0 already implements basic splits / tab switching; details belong to C)
    Workspace,
    /// D overlays (⌘K, search bar, settings, details, ...)
    Overlays,
    /// E notifications
    Notify,
}

impl Owner {
    pub fn label(self) -> &'static str {
        match self {
            Owner::F0 => "F0 foundation",
            Owner::Terminal => "A terminal",
            Owner::Sidebar => "B sidebar",
            Owner::Workspace => "C workspace",
            Owner::Overlays => "D overlays",
            Owner::Notify => "E notify",
        }
    }
}

/// App level (F0)
pub mod app {
    gpui::actions!(makit, [Quit, Refresh, ToggleSidebar, UiScaleIn, UiScaleOut, UiScaleReset]);
}

/// Workspace (C; what F0 already implements is in workspace/mod.rs)
pub mod workspace {
    gpui::actions!(
        workspace,
        [
            NewTab, CloseTab, SplitRight, SplitDown, NextTab, PrevTab, ToggleMaximize,
            ActivateTab1, ActivateTab2, ActivateTab3, ActivateTab4, ActivateTab5, ActivateTab6, ActivateTab7, ActivateTab8, ActivateTab9,
            FocusPane1, FocusPane2, FocusPane3, FocusPane4, FocusPane5, FocusPane6, FocusPane7, FocusPane8, FocusPane9,
            FocusPaneLeft, FocusPaneRight, FocusPaneUp, FocusPaneDown,
        ]
    );
}

/// Sidebar (B)
pub mod sidebar {
    gpui::actions!(
        sidebar,
        [
            FocusSearch, RevealActive, ToggleAllGroups,
            // Session list (context "SessionList", only active while the sidebar list has focus, D7)
            SelectNext, SelectPrev, OpenSelected, OpenSelectedSplitRight, OpenSelectedSplitDown, ToggleHoverCard,
            CollapseGroup, ExpandGroup, ClearSelection,
            // Search box (context "SidebarSearch")
            SearchToList, SearchBackspace, SearchDelete, SearchLeft, SearchRight, SearchSelectLeft, SearchSelectRight,
            SearchSelectAll, SearchHome, SearchEnd, SearchPaste, SearchCopy, SearchCut,
            // The sidebar's own popups (display options / context menu / tool picker, context "SidebarMenu")
            DismissMenu,
        ]
    );
}

/// Overlays (D). `Dismiss` / `Confirm` / `Select*` are in-panel keys shared by all overlays (context `Overlay`;
/// every overlay's key_context includes `Overlay`, and each decides how to respond via its own `.on_action`);
/// `Input*` are the editing keys of the single-line input (`overlays::text_input`, context `TextInput`).
pub mod overlays {
    gpui::actions!(
        overlays,
        [
            TogglePalette, OpenSettings, FindInTerminal,
            Dismiss, Confirm, ConfirmSplitRight, ConfirmSplitDown, ConfirmReverse, SelectPrev, SelectNext,
            InputBackspace, InputDelete, InputDeleteToStart, InputLeft, InputRight, InputSelectLeft, InputSelectRight,
            InputSelectAll, InputHome, InputEnd, InputSelectHome, InputSelectEnd, InputPaste, InputCopy, InputCut,
        ]
    );
}

/// Notifications (E). SelectNext / SelectPrev / Confirm / Dismiss only while the drawer has focus (context `NotificationCenter`)
pub mod notify {
    gpui::actions!(notify, [ToggleNotificationCenter, SelectNext, SelectPrev, Confirm, Dismiss]);
}

/// Terminal (A). Copy / Paste / page scrolling reuse the prototype's declarations in the terminal module
pub mod terminal {
    pub use crate::terminal::{Copy, Paste, ScrollPageDown, ScrollPageUp};
    gpui::actions!(terminal, [FontIncrease, FontDecrease, FontReset]);
}

pub struct Shortcut {
    /// GPUI keystroke syntax: `cmd-shift-d`, `alt-cmd-left`
    pub keys: &'static str,
    /// None = global; Some("Terminal") = only while the terminal has focus
    pub context: Option<&'static str>,
    pub owner: Owner,
    pub desc: &'static str,
    pub action: Box<dyn Action>,
    binding: KeyBinding,
}

fn sc<A: Action + Clone>(keys: &'static str, context: Option<&'static str>, owner: Owner, desc: &'static str, a: A) -> Shortcut {
    Shortcut { keys, context, owner, desc, action: a.boxed_clone(), binding: KeyBinding::new(keys, a, context) }
}

/// The full shortcut table (UI checklist section O). Order is display order.
pub fn keymap() -> Vec<Shortcut> {
    use workspace as w;
    use Owner::*;
    const T: Option<&str> = Some("Terminal");
    // The three component contexts of the B sidebar (see sidebar/mod.rs)
    const L: Option<&str> = Some("SessionList");
    const S: Option<&str> = Some("SidebarSearch");
    const M: Option<&str> = Some("SidebarMenu");
    const OV: Option<&str> = Some("Overlay");
    const TI: Option<&str> = Some("TextInput");
    const N: Option<&str> = Some("NotificationCenter");
    vec![
        // The reference product's default: command palette ⌘⇧P; ⌘K kept as an alias
        sc("cmd-shift-p", None, Overlays, "shortcut.command_palette", overlays::TogglePalette),
        sc("cmd-k", None, Overlays, "shortcut.command_palette", overlays::TogglePalette),
        sc("cmd-f", None, Overlays, "shortcut.search_in_the_current_terminal", overlays::FindInTerminal),
        sc("cmd-shift-f", None, Sidebar, "shortcut.focus_sidebar_search", sidebar::FocusSearch),
        sc("cmd-l", None, Sidebar, "shortcut.locate_the_current_session_in_the_sidebar", sidebar::RevealActive),
        sc("cmd-shift-e", None, Sidebar, "shortcut.sidebar_expand_collapse_all_groups", sidebar::ToggleAllGroups),
        // ---- B sidebar: keys internal to components (D7) ----
        sc("down", L, Sidebar, "shortcut.sidebar_next_item", sidebar::SelectNext),
        sc("up", L, Sidebar, "shortcut.sidebar_previous_item", sidebar::SelectPrev),
        sc("enter", L, Sidebar, "shortcut.sidebar_open_the_selected_session", sidebar::OpenSelected),
        sc("cmd-enter", L, Sidebar, "shortcut.sidebar_open_in_a_left_right_split", sidebar::OpenSelectedSplitRight),
        sc("shift-enter", L, Sidebar, "shortcut.sidebar_open_in_a_top_bottom_split", sidebar::OpenSelectedSplitDown),
        sc("space", L, Sidebar, "shortcut.sidebar_toggle_the_hover_card", sidebar::ToggleHoverCard),
        sc("left", L, Sidebar, "shortcut.sidebar_collapse_the_current_group", sidebar::CollapseGroup),
        sc("right", L, Sidebar, "shortcut.sidebar_expand_the_current_group", sidebar::ExpandGroup),
        sc("escape", L, Sidebar, "shortcut.sidebar_clear_the_selection_and_return_to_the_terminal", sidebar::ClearSelection),
        sc("down", S, Sidebar, "shortcut.search_box_go_to_the_list", sidebar::SearchToList),
        sc("backspace", S, Sidebar, "shortcut.search_box_delete_previous_character", sidebar::SearchBackspace),
        sc("delete", S, Sidebar, "shortcut.search_box_delete_next_character", sidebar::SearchDelete),
        sc("left", S, Sidebar, "shortcut.search_box_cursor_left", sidebar::SearchLeft),
        sc("right", S, Sidebar, "shortcut.search_box_cursor_right", sidebar::SearchRight),
        sc("shift-left", S, Sidebar, "shortcut.search_box_select_left", sidebar::SearchSelectLeft),
        sc("shift-right", S, Sidebar, "shortcut.search_box_select_right", sidebar::SearchSelectRight),
        sc("cmd-a", S, Sidebar, "shortcut.search_box_select_all", sidebar::SearchSelectAll),
        sc("home", S, Sidebar, "shortcut.search_box_to_line_start", sidebar::SearchHome),
        sc("cmd-left", S, Sidebar, "shortcut.search_box_to_line_start", sidebar::SearchHome),
        sc("end", S, Sidebar, "shortcut.search_box_to_line_end", sidebar::SearchEnd),
        sc("cmd-right", S, Sidebar, "shortcut.search_box_to_line_end", sidebar::SearchEnd),
        // In a single-line box ⌘↑↓ = to start / end (native input behavior); unbound, it falls to the global tab switch (Tauri left it to the caret in text boxes)
        sc("cmd-up", S, Sidebar, "shortcut.search_box_to_line_start", sidebar::SearchHome),
        sc("cmd-down", S, Sidebar, "shortcut.search_box_to_line_end", sidebar::SearchEnd),
        sc("cmd-v", S, Sidebar, "shortcut.search_box_paste", sidebar::SearchPaste),
        sc("cmd-c", S, Sidebar, "shortcut.search_box_copy", sidebar::SearchCopy),
        sc("cmd-x", S, Sidebar, "shortcut.search_box_cut", sidebar::SearchCut),
        sc("escape", M, Sidebar, "shortcut.close_the_sidebar_menu", sidebar::DismissMenu),
        sc("cmd-b", None, F0, "shortcut.collapse_expand_the_sidebar", app::ToggleSidebar),
        sc("cmd-r", None, F0, "shortcut.refresh_the_session_list", app::Refresh),
        sc("cmd-q", None, F0, "shortcut.quit", app::Quit),
        // UI scale (#277). Plain ⌘ keys are the terminal font size, so UI scale adds ⌥; ⌘⌥+ = ⌘⌥⇧=, which macOS reports as alt-cmd-+
        sc("alt-cmd-=", None, F0, "shortcut.ui_scale_in", app::UiScaleIn),
        sc("alt-cmd-+", None, F0, "shortcut.ui_scale_in", app::UiScaleIn),
        sc("alt-cmd--", None, F0, "shortcut.ui_scale_out", app::UiScaleOut),
        sc("alt-cmd-0", None, F0, "shortcut.ui_scale_reset", app::UiScaleReset),
        sc("cmd-t", None, Workspace, "shortcut.new_terminal", w::NewTab),
        sc("cmd-w", None, Workspace, "shortcut.close_the_current_tab", w::CloseTab),
        sc("cmd-d", None, Workspace, "shortcut.split_left_right", w::SplitRight),
        sc("cmd-shift-d", None, Workspace, "shortcut.split_top_bottom", w::SplitDown),
        // The reference product's default: maximize pane ⌘⇧↩; ⌥⌘↩ kept as an alias
        sc("cmd-shift-enter", None, Workspace, "shortcut.maximize_restore_the_current_pane", w::ToggleMaximize),
        sc("alt-cmd-enter", None, Workspace, "shortcut.maximize_restore_the_current_pane", w::ToggleMaximize),
        sc("cmd-]", None, Workspace, "shortcut.next_tab", w::NextTab),
        sc("cmd-[", None, Workspace, "shortcut.previous_tab", w::PrevTab),
        // ⌘⇧] / ⌘⇧[ (Safari convention): on macOS GPUI reports cmd-} / cmd-{; writing shift-] never matches
        sc("cmd-}", None, Workspace, "shortcut.next_tab", w::NextTab),
        sc("cmd-{", None, Workspace, "shortcut.previous_tab", w::PrevTab),
        sc("cmd-right", None, Workspace, "shortcut.next_tab", w::NextTab),
        sc("cmd-down", None, Workspace, "shortcut.next_tab", w::NextTab),
        sc("cmd-left", None, Workspace, "shortcut.previous_tab", w::PrevTab),
        sc("cmd-up", None, Workspace, "shortcut.previous_tab", w::PrevTab),
        sc("ctrl-tab", None, Workspace, "shortcut.next_tab", w::NextTab),
        sc("ctrl-shift-tab", None, Workspace, "shortcut.previous_tab", w::PrevTab),
        sc("cmd-1", None, Workspace, "shortcut.tab_1", w::ActivateTab1),
        sc("cmd-2", None, Workspace, "shortcut.tab_2", w::ActivateTab2),
        sc("cmd-3", None, Workspace, "shortcut.tab_3", w::ActivateTab3),
        sc("cmd-4", None, Workspace, "shortcut.tab_4", w::ActivateTab4),
        sc("cmd-5", None, Workspace, "shortcut.tab_5", w::ActivateTab5),
        sc("cmd-6", None, Workspace, "shortcut.tab_6", w::ActivateTab6),
        sc("cmd-7", None, Workspace, "shortcut.tab_7", w::ActivateTab7),
        sc("cmd-8", None, Workspace, "shortcut.tab_8", w::ActivateTab8),
        sc("cmd-9", None, Workspace, "shortcut.tab_9", w::ActivateTab9),
        sc("alt-cmd-1", None, Workspace, "shortcut.pane_1", w::FocusPane1),
        sc("alt-cmd-2", None, Workspace, "shortcut.pane_2", w::FocusPane2),
        sc("alt-cmd-3", None, Workspace, "shortcut.pane_3", w::FocusPane3),
        sc("alt-cmd-4", None, Workspace, "shortcut.pane_4", w::FocusPane4),
        sc("alt-cmd-5", None, Workspace, "shortcut.pane_5", w::FocusPane5),
        sc("alt-cmd-6", None, Workspace, "shortcut.pane_6", w::FocusPane6),
        sc("alt-cmd-7", None, Workspace, "shortcut.pane_7", w::FocusPane7),
        sc("alt-cmd-8", None, Workspace, "shortcut.pane_8", w::FocusPane8),
        sc("alt-cmd-9", None, Workspace, "shortcut.pane_9", w::FocusPane9),
        sc("alt-cmd-left", None, Workspace, "shortcut.pane_to_the_left", w::FocusPaneLeft),
        sc("alt-cmd-right", None, Workspace, "shortcut.pane_to_the_right", w::FocusPaneRight),
        sc("alt-cmd-up", None, Workspace, "shortcut.pane_above", w::FocusPaneUp),
        sc("alt-cmd-down", None, Workspace, "shortcut.pane_below", w::FocusPaneDown),
        sc("cmd-i", None, Notify, "shortcut.notification_center", notify::ToggleNotificationCenter),
        sc("down", N, Notify, "shortcut.notification_center_next_item", notify::SelectNext),
        sc("up", N, Notify, "shortcut.notification_center_previous_item", notify::SelectPrev),
        sc("enter", N, Notify, "shortcut.notification_center_mark_as_read_and_jump", notify::Confirm),
        sc("escape", N, Notify, "shortcut.notification_center_close", notify::Dismiss),
        sc("cmd-,", None, Overlays, "shortcut.settings", overlays::OpenSettings),
        // Font size: global (as in Tauri, applies to the current tab's terminal; works with focus in the sidebar / panels too). ⌘+ = ⌘⇧=, reported by macOS as cmd-+
        sc("cmd-=", None, Terminal, "shortcut.font_size_1", terminal::FontIncrease),
        sc("cmd-+", None, Terminal, "shortcut.font_size_1", terminal::FontIncrease),
        sc("cmd--", None, Terminal, "shortcut.font_size_1_2", terminal::FontDecrease),
        sc("cmd-0", None, Terminal, "shortcut.reset_font_size_to_13", terminal::FontReset),
        sc("cmd-c", T, Terminal, "shortcut.copy", terminal::Copy),
        sc("cmd-v", T, Terminal, "shortcut.paste", terminal::Paste),
        sc("shift-pageup", T, Terminal, "shortcut.scrollback_page_up", terminal::ScrollPageUp),
        sc("shift-pagedown", T, Terminal, "shortcut.scrollback_page_down", terminal::ScrollPageDown),
        // ---- D overlays: in-panel (context `Overlay`, shared by all overlays) ----
        sc("escape", OV, Overlays, "shortcut.close_panel_cancel", overlays::Dismiss),
        sc("enter", OV, Overlays, "shortcut.open_confirm", overlays::Confirm),
        sc("cmd-enter", OV, Overlays, "shortcut.command_palette_open_in_a_left_right_split", overlays::ConfirmSplitRight),
        sc("cmd-shift-enter", OV, Overlays, "shortcut.command_palette_open_in_a_top_bottom_split", overlays::ConfirmSplitDown),
        sc("shift-enter", OV, Overlays, "shortcut.search_bar_previous_match", overlays::ConfirmReverse),
        sc("up", OV, Overlays, "shortcut.previous_item", overlays::SelectPrev),
        sc("down", OV, Overlays, "shortcut.next_item", overlays::SelectNext),
        // ---- D overlays: single-line input editing keys (context `TextInput`; the settings shortcut table does not show these) ----
        sc("backspace", TI, Overlays, "shortcut.delete_previous_character", overlays::InputBackspace),
        sc("delete", TI, Overlays, "shortcut.delete_next_character", overlays::InputDelete),
        sc("cmd-backspace", TI, Overlays, "shortcut.delete_to_line_start", overlays::InputDeleteToStart),
        sc("left", TI, Overlays, "shortcut.cursor_left", overlays::InputLeft),
        sc("right", TI, Overlays, "shortcut.cursor_right", overlays::InputRight),
        sc("shift-left", TI, Overlays, "shortcut.select_left", overlays::InputSelectLeft),
        sc("shift-right", TI, Overlays, "shortcut.select_right", overlays::InputSelectRight),
        sc("cmd-a", TI, Overlays, "shortcut.select_all", overlays::InputSelectAll),
        sc("home", TI, Overlays, "shortcut.line_start", overlays::InputHome),
        sc("end", TI, Overlays, "shortcut.line_end", overlays::InputEnd),
        sc("cmd-left", TI, Overlays, "shortcut.line_start", overlays::InputHome),
        sc("cmd-right", TI, Overlays, "shortcut.line_end", overlays::InputEnd),
        sc("cmd-up", TI, Overlays, "shortcut.line_start", overlays::InputHome),
        sc("cmd-down", TI, Overlays, "shortcut.line_end", overlays::InputEnd),
        sc("cmd-shift-left", TI, Overlays, "shortcut.select_to_line_start", overlays::InputSelectHome),
        sc("cmd-shift-right", TI, Overlays, "shortcut.select_to_line_end", overlays::InputSelectEnd),
        sc("cmd-v", TI, Overlays, "shortcut.paste", overlays::InputPaste),
        sc("cmd-c", TI, Overlays, "shortcut.copy", overlays::InputCopy),
        sc("cmd-x", TI, Overlays, "shortcut.cut", overlays::InputCut),
    ]
}

/// Called once at startup: binds the whole table into GPUI
pub fn bind_all(cx: &mut App) {
    cx.bind_keys(keymap().into_iter().map(|s| s.binding));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_duplicate_keys_in_the_same_context() {
        let km = keymap();
        let mut seen = std::collections::HashSet::new();
        for s in &km {
            assert!(seen.insert((s.keys, s.context)), "{} 在 {:?} 里绑了两次", s.keys, s.context);
        }
    }

    /// On macOS, ⇧ + a symbol key is reported by GPUI as "the shifted character, without shift": ⌘⇧] -> `cmd-}`, ⌘⇧= -> `cmd-+`
    /// (gpui-0.2.2 platform/mac/events.rs:437-446; with ⌘ held there is no key_char fallback, only an exact key + modifiers match).
    /// So bindings written as `shift-]` / `shift-=` can never fire. In the UI, wrong means "⌘⇧] doesn't switch tabs, ⌘+ doesn't enlarge the font"
    #[test]
    fn no_shift_plus_symbol_bindings_that_macos_never_reports() {
        const SHIFTABLE: &str = "`1234567890-=[]\\;',./";
        for s in keymap() {
            let parts: Vec<&str> = s.keys.split('-').collect();
            // For keys that are '-' themselves, like "cmd--": the last two parts are "" and ""
            let key = if s.keys.ends_with("--") { "-" } else { parts.last().copied().unwrap_or("") };
            let shift = parts.iter().rev().skip(1).any(|p| *p == "shift");
            assert!(!(shift && key.chars().count() == 1 && SHIFTABLE.contains(key)), "{} 在 macOS 上按不出来，要写成移位后的字符（如 cmd-}}）", s.keys);
        }
        let km = keymap();
        let action_of = |k: &str| km.iter().find(|s| s.keys == k).map(|s| s.action.name());
        assert_eq!(action_of("cmd-}"), Some("workspace::NextTab"));
        assert_eq!(action_of("cmd-{"), Some("workspace::PrevTab"));
        assert_eq!(action_of("cmd-+"), Some("terminal::FontIncrease"));
    }

    /// Match the reference product's default keys: maximize pane ⌘⇧↩, command palette ⌘⇧P (source and version in private doc #336).
    /// The old ⌥⌘↩ / ⌘K stay as aliases so old habits keep working. In the UI, wrong means "⌘⇧↩ does nothing, ⌘⇧P opens no palette".
    #[test]
    fn matches_benchmark_defaults_for_maximize_and_palette() {
        let km = keymap();
        let action_of = |k: &str| km.iter().find(|s| s.keys == k).map(|s| s.action.name());
        assert_eq!(action_of("cmd-shift-enter"), Some("workspace::ToggleMaximize"));
        assert_eq!(action_of("cmd-shift-p"), Some("overlays::TogglePalette"));
        assert_eq!(action_of("alt-cmd-enter"), Some("workspace::ToggleMaximize"));
        assert_eq!(action_of("cmd-k"), Some("overlays::TogglePalette"));
    }

    #[test]
    fn covers_the_checklist_o_table() {
        let km = keymap();
        let has = |k: &str| km.iter().any(|s| s.keys == k);
        for k in [
            "cmd-k", "cmd-f", "cmd-shift-f", "cmd-w", "cmd-d", "cmd-shift-d", "cmd-t", "cmd-l", "cmd-1", "cmd-9", "alt-cmd-1",
            "alt-cmd-9", "alt-cmd-left", "alt-cmd-down", "alt-cmd-enter", "cmd-left", "cmd-down", "cmd-[", "cmd-]",
            // ⌘⇧[ / ⌘⇧]: on macOS GPUI reports cmd-{ / cmd-} (see the test above)
            "cmd-{", "cmd-}", "ctrl-tab", "ctrl-shift-tab", "cmd-i", "cmd-,", "cmd-r", "cmd-b", "cmd-=", "cmd--", "cmd-0",
        ] {
            assert!(has(k), "清单 O 节的 {k} 没进快捷键表");
        }
        // Multiple keys for the same action share one description (welcome card / settings group by action)
        for a in &km {
            for b in &km {
                if a.action.partial_eq(b.action.as_ref()) {
                    assert_eq!(a.desc, b.desc, "{} 和 {} 是同一个 action", a.keys, b.keys);
                }
            }
        }
    }
}
