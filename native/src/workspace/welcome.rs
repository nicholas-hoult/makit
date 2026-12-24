//! Welcome card (shown when a pane has no tabs at all; the `.welcome-card` of `ContainerView.tsx`).
//!
//! Keys are **read from the single shortcut table** (`actions::keymap()`): each row holds a GPUI keystroke string, the displayed text is
//! derived from it by `key_label`, and a test checks every key really is in the table -- change a shortcut and forget the welcome card, and the test goes red (fixes #224 "two shortcut tables").
//! Descriptions keep the Tauri welcome card's wording (more conversational than the table's desc, and grouped by "axis" to teach the rules), not taken from the table.
//! Grouping, order and how keycaps are split (modifiers and arrow keys as two keycaps) follow the TS version.

use crate::{tr, ts};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, FontWeight, Window};

use crate::theme::Theme;

/// Welcome card subtitle (#256 A3). Names both tools: a Codex-only user seeing "Claude Code Session 管理" would think it isn't for them.
/// Moves out together with the other copy when doing localization (#71)
pub const TAGLINE: &str = "welcome.tagline";

/// Trust note at the bottom of the welcome card (#256 A5). **Every sentence in it must be true** (verified in TRD #256 §2.1):
/// makit reads these two directories; its own data lives in `~/.claude/makit`; it does not send session content anywhere.
/// It doesn't say "read-only" -- resuming a session whose directory moved creates a symlink in `~/.claude/projects`, and the opt-in hook writes `settings.json`;
/// nor "no network" -- the user explicitly doesn't want that (the #200 version check may go online later)
pub const TRUST_NOTE: &str = "welcome.trust";

/// The new-user "3 steps to start" (#256 A4): the welcome card was too dense -- with no sessions, one screen of 4 groups and 20+ shortcuts drowns a new user.
/// With no sessions, show these 3 steps and fold the full shortcut table behind 「查看全部快捷键」 (show all shortcuts); when sessions already exist (the user just closed this pane's tabs)
/// don't fold and show the full table directly -- that's the path experienced users take, and "onboarding" shouldn't get in their way
pub const STEPS: &[&str] = &["welcome.step1", "welcome.step2", "welcome.step3"];

/// Whether to show the full shortcut table when there are no sessions: folded by default (`expanded == false`); expanded only after the user clicks 「查看全部快捷键」.
/// When sessions already exist (`has_hint == false`, the `empty_hint` check from #197) it isn't folded and `expanded` has no effect
pub fn show_full_shortcuts(has_hint: bool, expanded: bool) -> bool {
    !has_hint || expanded
}

/// How the keycaps on the left of a row are laid out
#[derive(Clone, Copy, Debug)]
pub enum Keys {
    /// One keycap
    One(&'static str),
    /// Two keycaps side by side (⌘[ ⌘])
    Pair(&'static str, &'static str),
    /// Range: keycap – keycap (⌘1 – ⌘9)
    Range(&'static str, &'static str),
    /// Modifiers + the four arrow keys as two keycaps (four arrows squeezed into one keycap make ← → merge into one long arrow). The argument is the modifier prefix, e.g. "alt-cmd"
    ModArrows(&'static str),
    /// In-component keys not yet in the shortcut table (the D overlay package's panel ↑↓ / ⌘↩ / Esc), shown as is. Switch to one of the above once they're in the table
    Literal(&'static [&'static str]),
}

pub struct Row {
    pub keys: Keys,
    pub desc: &'static str,
}

pub struct Group {
    pub title: &'static str,
    pub rows: &'static [Row],
}

const fn r(keys: Keys, desc: &'static str) -> Row {
    Row { keys, desc }
}

pub const GROUPS: &[Group] = &[
    Group {
        title: "welcome.group.search",
        rows: &[
            r(Keys::One("cmd-k"), "welcome.row.palette"),
            r(Keys::One("cmd-f"), "welcome.row.find"),
            r(Keys::One("cmd-shift-f"), "welcome.row.sidebar_search"),
            r(Keys::One("cmd-i"), "welcome.row.notifications"),
            r(Keys::One("cmd-r"), "welcome.row.refresh"),
        ],
    },
    Group {
        title: "welcome.group.tab",
        rows: &[
            r(Keys::One("cmd-t"), "welcome.row.new_tab"),
            r(Keys::One("cmd-w"), "welcome.row.close_tab"),
            r(Keys::ModArrows("cmd"), "welcome.row.prev_next_tab"),
            r(Keys::Pair("cmd-[", "cmd-]"), "welcome.row.tab_browser"),
            r(Keys::Pair("ctrl-shift-tab", "ctrl-tab"), "welcome.row.tab_vscode"),
            r(Keys::Range("cmd-1", "cmd-9"), "welcome.row.nth_tab"),
        ],
    },
    Group {
        title: "welcome.group.pane",
        rows: &[
            r(Keys::One("cmd-d"), "welcome.row.split_right"),
            r(Keys::One("cmd-shift-d"), "welcome.row.split_down"),
            r(Keys::ModArrows("alt-cmd"), "welcome.row.neighbor_pane"),
            r(Keys::Range("alt-cmd-1", "alt-cmd-9"), "welcome.row.nth_pane"),
            r(Keys::One("alt-cmd-enter"), "welcome.row.zoom_pane"),
        ],
    },
    Group {
        title: "welcome.group.sidebar",
        rows: &[
            r(Keys::One("cmd-b"), "welcome.row.collapse_sidebar"),
            r(Keys::One("cmd-l"), "welcome.row.locate"),
            r(Keys::Literal(&["↑", "↓"]), "welcome.row.panel_nav"),
            r(Keys::Literal(&["⌘↩"]), "welcome.row.open_in_split"),
            r(Keys::Literal(&["Esc"]), "welcome.row.dismiss"),
        ],
    },
];

/// GPUI keystroke string → keycap text: `alt-cmd-1` → `⌥⌘1`, `cmd-shift-d` → `⌘⇧D`, `ctrl-shift-tab` → `⌃⇧Tab`.
/// Modifiers keep the order written in the keystroke string (matching how the Tauri welcome card wrote them)
pub fn key_label(keys: &str) -> String {
    let mut out = String::new();
    let parts: Vec<&str> = keys.split('-').collect();
    // For keys like "cmd--" whose key itself is "-", split leaves two empty strings at the end
    let (mods, key) = if keys.ends_with("--") { (&parts[..parts.len() - 2], "-") } else { (&parts[..parts.len() - 1], parts[parts.len() - 1]) };
    for m in mods {
        out.push_str(match *m {
            "cmd" => "⌘",
            "alt" => "⌥",
            "shift" => "⇧",
            "ctrl" => "⌃",
            other => other,
        });
    }
    out.push_str(&match key {
        "enter" => "↩".to_string(),
        "tab" => "Tab".to_string(),
        "escape" => "Esc".to_string(),
        "left" => "←".to_string(),
        "right" => "→".to_string(),
        "up" => "↑".to_string(),
        "down" => "↓".to_string(),
        k if k.chars().count() == 1 => k.to_uppercase(),
        k => k.to_string(),
    });
    out
}

/// All keystroke strings this row references (the test checks them against the shortcut table)
pub fn referenced_keys(keys: Keys) -> Vec<String> {
    match keys {
        Keys::One(a) => vec![a.into()],
        Keys::Pair(a, b) | Keys::Range(a, b) => vec![a.into(), b.into()],
        Keys::ModArrows(m) => ["left", "right", "up", "down"].iter().map(|d| format!("{m}-{d}")).collect(),
        Keys::Literal(_) => vec![],
    }
}

/// Keycaps to draw for a row (`None` = the range dash –)
pub fn keycaps(keys: Keys) -> Vec<Option<String>> {
    match keys {
        Keys::One(a) => vec![Some(key_label(a))],
        Keys::Pair(a, b) => vec![Some(key_label(a)), Some(key_label(b))],
        Keys::Range(a, b) => vec![Some(key_label(a)), None, Some(key_label(b))],
        Keys::ModArrows(m) => vec![Some(key_label(&format!("{m}-x")).trim_end_matches('X').to_string()), Some("← → ↑ ↓".into())],
        Keys::Literal(ks) => ks.iter().map(|k| Some(k.to_string())).collect(),
    }
}

/// Draw the welcome card (values from App.css `.container-empty` / `.welcome-*`).
/// `shortcuts_expanded` / `on_toggle_shortcuts`: for new users (`hint` is set) the full shortcut table is folded by default and expands on 「查看全部快捷键」 (#256 A4)
pub fn render_welcome(
    t: &Theme,
    hint: Option<super::empty_hint::EmptyHint>,
    shortcuts_expanded: bool,
    on_toggle_shortcuts: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let kbd = |text: String| {
        div()
            .flex_none()
            .font_family(".AppleSystemUIFontMonospaced") // = CSS ui-monospace (keycap .welcome-key)
            .text_size(px(11.0))
            .px(px(6.0))
            .py(px(2.0))
            .bg(t.bg_soft)
            .border_1()
            .border_b_2()
            .border_color(t.border)
            .rounded(px(4.0))
            .text_color(t.fg)
            .child(text)
    };
    let has_hint = hint.is_some();
    let show_full = show_full_shortcuts(has_hint, shortcuts_expanded);
    let groups: Vec<AnyElement> = GROUPS
        .iter()
        .map(|g| {
            let rows: Vec<AnyElement> = g
                .rows
                .iter()
                .map(|row| {
                    let caps: Vec<AnyElement> = keycaps(row.keys)
                        .into_iter()
                        .map(|c| match c {
                            Some(text) => kbd(text).into_any_element(),
                            None => div().text_size(px(10.0)).opacity(0.45).child("–").into_any_element(),
                        })
                        .collect();
                    // Left column fixed at 108px, keycaps right-aligned: with keycaps of uneven width the descriptions on the right still share one vertical edge
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .text_size(px(12.0))
                        .text_color(t.fg_muted)
                        .child(div().flex_none().w(px(108.0)).flex().items_center().justify_end().gap(px(3.0)).children(caps))
                        .child(div().flex_1().min_w_0().child(tr!(row.desc)))
                        .into_any_element()
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                // Two columns; when the pane is too narrow for two (≈ the TS 700px breakpoint) it wraps into one
                .flex_1()
                .min_w(px(300.0))
                .child(
                    div()
                        .mb(px(4.0))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.var("--accent-text"))
                        // CSS text-transform: uppercase
                        .child(ts!(g.title).to_uppercase()),
                )
                .children(rows)
                .into_any_element()
        })
        .collect();
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .text_color(t.fg_muted)
        .child(
            div()
                .max_w(px(720.0))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.0))
                .child(div().text_size(px(28.0)).font_weight(FontWeight::SEMIBOLD).text_color(t.fg).child("makit"))
                .child(div().text_size(px(13.0)).opacity(0.8).child(tr!(TAGLINE)))
                .child(
                    div()
                        .mt(px(4.0))
                        .text_size(px(12.0))
                        .opacity(0.7)
                        .text_center()
                        .child(tr!("welcome.lead")),
                )
                .when(has_hint, |d| {
                    // New-user "3 steps to start" (#256 A4): replaces a screen of 20+ shortcuts
                    d.child(
                        div()
                            .mt(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .children(STEPS.iter().enumerate().map(|(i, step)| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .text_size(px(13.0))
                                    .text_color(t.fg_muted)
                                    .child(
                                        div()
                                            .flex_none()
                                            .size(px(20.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(10.0))
                                            .bg(t.bg_soft)
                                            .text_size(px(11.0))
                                            .text_color(t.var("--accent-text"))
                                            .child((i + 1).to_string()),
                                    )
                                    .child(tr!(*step))
                                    .into_any_element()
                            })),
                    )
                })
                .when(has_hint, |d| {
                    d.child(
                        div()
                            .id("toggle-shortcuts")
                            .mt(px(16.0))
                            .text_size(px(12.0))
                            .text_color(t.var("--accent-text"))
                            .cursor_pointer()
                            .on_click(on_toggle_shortcuts)
                            .child(if show_full { tr!("welcome.shortcuts_hide") } else { tr!("welcome.shortcuts_show") }),
                    )
                })
                .when(show_full, |d| {
                    d.child(div().mt(px(24.0)).w_full().flex().flex_wrap().gap_x(px(24.0)).gap_y(px(16.0)).children(groups))
                })
                // Trust note: one line of small text at the very bottom, kept unobtrusive (#256 A5)
                .child(div().mt(px(20.0)).text_size(px(11.0)).text_color(t.fg_subtle).text_center().child(tr!(TRUST_NOTE))),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_label_matches_the_tauri_welcome_card() {
        assert_eq!(key_label("cmd-k"), "⌘K");
        assert_eq!(key_label("cmd-shift-f"), "⌘⇧F");
        assert_eq!(key_label("alt-cmd-1"), "⌥⌘1");
        assert_eq!(key_label("alt-cmd-enter"), "⌥⌘↩");
        assert_eq!(key_label("ctrl-shift-tab"), "⌃⇧Tab");
        assert_eq!(key_label("ctrl-tab"), "⌃Tab");
        assert_eq!(key_label("cmd-["), "⌘[");
        assert_eq!(key_label("cmd--"), "⌘-");
    }

    #[test]
    fn keycaps_split_like_tauri() {
        assert_eq!(keycaps(Keys::ModArrows("alt-cmd")), vec![Some("⌥⌘".into()), Some("← → ↑ ↓".into())]);
        assert_eq!(keycaps(Keys::ModArrows("cmd")), vec![Some("⌘".into()), Some("← → ↑ ↓".into())]);
        assert_eq!(keycaps(Keys::Range("cmd-1", "cmd-9")), vec![Some("⌘1".into()), None, Some("⌘9".into())]);
        assert_eq!(keycaps(Keys::Pair("ctrl-shift-tab", "ctrl-tab")), vec![Some("⌃⇧Tab".into()), Some("⌃Tab".into())]);
    }

    /// Every key on the welcome card must really be bound in the shortcut table (single source of truth)
    #[test]
    fn every_key_on_the_card_is_in_the_keymap() {
        let km = crate::actions::keymap();
        for g in GROUPS {
            for row in g.rows {
                for k in referenced_keys(row.keys) {
                    assert!(km.iter().any(|s| s.keys == k), "欢迎卡「{}」里的 {k} 不在快捷键表里", row.desc);
                }
            }
        }
    }

    #[test]
    fn four_groups_like_tauri() {
        assert_eq!(GROUPS.len(), 4);
        assert_eq!(GROUPS.iter().map(|g| g.rows.len()).sum::<usize>(), 21);
    }

    /// Why test (#256 A3): with the wrong subtitle, a new Codex-only user decides at first glance that this app isn't for them
    #[test]
    fn tagline_names_both_tools() {
        for locale in makit_core::i18n::LOCALES.iter().copied() {
            let tagline = ts!(TAGLINE, locale = locale);
            assert!(tagline.contains("Claude Code") && tagline.contains("Codex"), "{locale}: {tagline}");
        }
    }

    /// Every key the tables point at must exist in every language (the table values are keys, so a typo would
    /// show the raw key on the welcome card and the usage scan in `i18n` cannot see them).
    #[test]
    fn every_table_key_is_translated() {
        let mut keys: Vec<&str> = vec![TAGLINE, TRUST_NOTE];
        keys.extend(STEPS.iter().copied());
        for g in GROUPS {
            keys.push(g.title);
            keys.extend(g.rows.iter().map(|r| r.desc));
        }
        for locale in makit_core::i18n::LOCALES.iter().copied() {
            for k in &keys {
                assert_ne!(ts!(*k, locale = locale), *k, "{locale}: no translation for {k}");
            }
        }
    }

    /// Why test (#256 A5): one untrue sentence in the trust note is worse than no note. This guards three things: it says what is read, what is written, and that nothing is uploaded;
    /// no 「只读」 (read-only; it creates symlinks, and the opt-in hook writes settings.json); no 「联网」 (network; the user explicitly doesn't want it mentioned)
    #[test]
    fn trust_note_is_accurate_and_complete() {
        let zh = ts!(TRUST_NOTE, locale = "zh");
        for must in ["~/.claude", "~/.codex", "~/.claude/makit", "不会上传"] {
            assert!(zh.contains(must), "缺「{must}」：{zh}");
        }
        for never in ["只读", "联网"] {
            assert!(!zh.contains(never), "不能出现「{never}」：{zh}");
        }
        let en = ts!(TRUST_NOTE, locale = "en");
        for must in ["~/.claude", "~/.codex", "~/.claude/makit", "never uploads"] {
            assert!(en.contains(must), "missing \"{must}\": {en}");
        }
        for never in ["read-only", "read only", "offline", "online"] {
            assert!(!en.to_lowercase().contains(never), "must not say \"{never}\": {en}");
        }
    }

    /// The trust note names the three places makit reads and writes, in every language: the paths are the one thing
    /// a translator must not alter, and a note that loses one of them is no longer accurate.
    #[test]
    fn trust_note_names_the_paths_in_every_language() {
        for locale in makit_core::i18n::LOCALES.iter().copied() {
            let note = ts!(TRUST_NOTE, locale = locale);
            for must in ["~/.claude", "~/.codex", "~/.claude/makit"] {
                assert!(note.contains(must), "{locale}: missing \"{must}\": {note}");
            }
        }
    }

    // ---- A4: new-user "3 steps to start" / folding the full shortcut table (#256) ----

    /// Why test: if the full table still shows directly when there are no sessions, a new user drowns in 20+ shortcuts;
    /// if it's folded as for a new user when sessions already exist, an experienced user needs an extra click to see shortcuts every time they close tabs
    #[test]
    fn full_shortcuts_only_show_when_no_hint_or_user_expanded() {
        assert!(!show_full_shortcuts(true, false), "新用户、没点展开：折叠");
        assert!(show_full_shortcuts(true, true), "新用户点了「查看全部快捷键」：展开");
        assert!(show_full_shortcuts(false, false), "已经有会话：不折叠，不管 expanded");
        assert!(show_full_shortcuts(false, true), "已经有会话 + 碰巧 expanded=true：仍然显示");
    }

    #[test]
    fn three_steps_mention_the_two_tools_and_the_sidebar() {
        assert_eq!(STEPS.len(), 3, "就是「3 步」，多一步少一步都要改标题措辞");
        for locale in makit_core::i18n::LOCALES.iter().copied() {
            let all: String = STEPS.iter().map(|k| ts!(*k, locale = locale)).collect();
            assert!(all.contains("claude") && all.contains("codex"), "{locale}: the steps must name both tools: {all}");
        }
        for (locale, sidebar_words) in [("zh", ["侧栏", "左侧"]), ("en", ["sidebar", "sidebar"])] {
            let all: String = STEPS.iter().map(|k| ts!(*k, locale = locale)).collect();
            assert!(all.contains("claude") && all.contains("codex"), "{locale}: {all}");
            assert!(sidebar_words.iter().any(|w| all.contains(w)), "{locale}: 要呼应「会话自动出现在左侧」：{all}");
        }
    }
}
