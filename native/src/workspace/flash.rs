//! Pane landing flash (⌥⌘arrow / ⌥⌘digit / jump from a notification): an "icon + name" pill pops up in the middle of the target pane, fading out over `FLASH_MS` (0.85s).
//!
//! Ported from `src/paneIcons.ts` (icon sets) and `flashContainer` in `App.tsx`:
//! - The icon is **fixed by pane index** (the index is the N-1 of ⌥⌘N): the first pane always gets the set's first icon;
//!   beyond 9 panes there is no digit key, so no icon (better none than one that does not match ⌥⌘N); same for the "none" set
//! - The name is the active tab's full title, or "pane" if there is none
//! - Repeated triggers replace the current flash (no queue)
//!
//! Why test this separately: once index and icon drift apart, the icon degrades from "the pane's identity" to decorative noise, silently.

/// One set of pane icons (nine of a kind, for ⌥⌘1–⌥⌘9)
pub struct PaneIconSet {
    pub id: &'static str,
    pub name: &'static str,
    /// Empty array = no icons
    pub icons: &'static [&'static str],
}

pub const PANE_ICON_SETS: &[PaneIconSet] = &[
    // Icon tokens (#349): `glyph:<name>` is a line icon, `icons/pane-glyph-<name>.svg`; `text:<chars>` is a short monospace badge
    // (language names, status codes, commands). Both are tinted with theme colours at draw time, so they look the same on every
    // macOS version and follow the theme. The earlier emoji sets are gone; a stored id that no longer exists falls back to the first set.
    PaneIconSet { id: "code", name: "settings.icons.set.code", icons: &["glyph:terminal", "glyph:code", "glyph:branch", "glyph:braces", "glyph:bug", "glyph:cpu", "glyph:binary", "glyph:regex", "glyph:command"] },
    // The jokes: coffee keeps you alive, the rubber duck is the best debugger, a zombie process, rm -rf, a Friday release, "this is
    // fine", ship it, the celebration, and the 3 a.m. moon.
    PaneIconSet { id: "daily", name: "settings.icons.set.daily", icons: &["glyph:coffee", "glyph:duck", "glyph:ghost", "glyph:skull", "glyph:bomb", "glyph:flame", "glyph:rocket", "glyph:beer", "glyph:moon"] },
    PaneIconSet { id: "langs", name: "settings.icons.set.langs", icons: &["text:Rs", "text:Go", "text:Py", "text:TS", "text:JS", "text:C++", "text:Rb", "text:Sw", "text:Kt"] },
    PaneIconSet { id: "http", name: "settings.icons.set.http", icons: &["text:200", "text:404", "text:418", "text:500", "text:502", "text:503", "text:301", "text:403", "text:429"] },
    PaneIconSet { id: "shell", name: "settings.icons.set.shell", icons: &["text:ls", "text:cd", "text:rm", "text:git", "text:vim", "text:ssh", "text:sudo", "text:cat", "text:top"] },
    // Corporate buzzwords, each language with its own (the text comes from the locale files: `i18n:<key>` tokens). No company logos:
    // real brand marks do not belong in a public repository.
    PaneIconSet { id: "jargon", name: "settings.icons.set.jargon", icons: &["i18n:settings.icons.jargon.1", "i18n:settings.icons.jargon.2", "i18n:settings.icons.jargon.3", "i18n:settings.icons.jargon.4", "i18n:settings.icons.jargon.5", "i18n:settings.icons.jargon.6", "i18n:settings.icons.jargon.7", "i18n:settings.icons.jargon.8", "i18n:settings.icons.jargon.9"] },
    PaneIconSet { id: "none", name: "settings.icons.set.none", icons: &[] },
];

/// The embedded asset behind a `glyph:<name>` icon token; `None` for an ordinary (emoji) icon.
pub fn glyph_asset(icon: &str) -> Option<String> {
    icon.strip_prefix("glyph:").map(|name| format!("icons/pane-glyph-{name}.svg"))
}

/// What an icon token draws.
#[derive(Debug, PartialEq, Eq)]
pub enum IconKind {
    /// Embedded SVG path
    Glyph(String),
    /// Short monospace badge text (`text:<chars>` as is, `i18n:<key>` looked up in the current language)
    Text(String),
    /// Anything else is drawn as plain text (kept so an unexpected token still shows something)
    Plain(String),
}

impl IconKind {
    pub fn text(self) -> Option<String> {
        match self {
            IconKind::Text(t) => Some(t),
            _ => None,
        }
    }
}

pub fn icon_kind(icon: &str) -> IconKind {
    if let Some(path) = glyph_asset(icon) {
        IconKind::Glyph(path)
    } else if let Some(t) = icon.strip_prefix("text:") {
        IconKind::Text(t.to_string())
    } else if let Some(key) = icon.strip_prefix("i18n:") {
        IconKind::Text(crate::ts!(key))
    } else {
        IconKind::Plain(icon.to_string())
    }
}

/// Display width of a badge text in "units": an ASCII character is one, anything else (CJK) is two, so two Chinese characters
/// count like four Latin ones.
pub fn badge_units(text: &str) -> usize {
    text.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

/// Font size (px) of a text badge at rest, by its width in units: short tokens are big, the longest still fits the 56 px tile.
pub fn text_badge_px(units: usize) -> f32 {
    match units {
        0..=2 => 26.0,
        3 => 22.0,
        4 => 20.0,
        5..=6 => 14.0,
        _ => 11.0,
    }
}

/// Longest badge text (in units) that still fits the tile at the smallest font size.
pub const MAX_BADGE_UNITS: usize = 9;

/// Index into the theme's ANSI palette for the glyph of pane `number` (1-9). Red, yellow, green, cyan, blue, magenta first, then
/// bright variants so the nine stay apart; the shape already tells them apart, the colour is only a second cue.
pub const GLYPH_ANSI: [usize; 9] = [2, 6, 5, 3, 1, 4, 10, 13, 12];

/// Total flash duration. A bit longer than the TS version's 700ms, to leave room for "pop -> bounce back -> halo spreads" (#201)
pub const FLASH_MS: u64 = 850;

/// Icon set by id; an unknown id falls back to the first set (`code`)
pub fn pane_icons_for(id: &str) -> &'static [&'static str] {
    PANE_ICON_SETS.iter().find(|s| s.id == id).unwrap_or(&PANE_ICON_SETS[0]).icons
}

/// Icon of pane number `pane_index` (counting from 0)
pub fn flash_icon(set_id: &str, pane_index: usize) -> Option<&'static str> {
    pane_icons_for(set_id).get(pane_index).copied()
}

/// Name on the card: the active tab's title, or "pane" if empty
pub fn flash_name(active_tab_title: Option<&str>) -> String {
    match active_tab_title.map(str::trim) {
        Some(t) if !t.is_empty() => t.to_string(),
        _ => "pane".into(),
    }
}

/// Opacity of the whole card over time (0–1): half visible **immediately** after the key press, fully in within 4% (~35ms), held until 65%, then fades.
/// The old curve was copied from the CSS (fully in only at 10%, i.e. 85ms of lag out of 850ms); users could feel the delay (#201)
pub fn card_opacity(t: f32) -> f32 {
    if t < 0.04 {
        0.5 + 0.5 * (t / 0.04)
    } else if t < 0.65 {
        1.0
    } else {
        (1.0 - (t - 0.65) / 0.35).max(0.0)
    }
}

/// The icon's "pop" scale (relative to base size): from 0.55 overshooting to about 1.14, then back to 1.0; done in the first 38%, 1.0 after.
/// GPUI divs have no transform scale, so the caller multiplies the font size by it
pub fn punch_scale(t: f32) -> f32 {
    const END: f32 = 0.38;
    const FROM: f32 = 0.55;
    const C1: f32 = 3.5; // easeOutBack overshoot factor: peak about 1.14
    if t >= END {
        return 1.0;
    }
    let u = (t / END).max(0.0) - 1.0;
    let ease = 1.0 + (C1 + 1.0) * u * u * u + C1 * u * u;
    FROM + (1.0 - FROM) * ease
}

/// Halo around the card: (spread radius px, opacity 0–1). Spreads outward from the card edge and fades; done in the first 70%
pub fn halo(t: f32) -> (f32, f32) {
    const END: f32 = 0.7;
    const MAX_SPREAD: f32 = 34.0;
    const START_ALPHA: f32 = 0.55;
    let p = (t / END).clamp(0.0, 1.0);
    let out = 1.0 - (1.0 - p) * (1.0 - p); // easeOutQuad: spreads fast, then slows
    (MAX_SPREAD * out, START_ALPHA * (1.0 - p))
}

/// Opacity of the accent-colour flash on the target pane's full border: brightest at the start, gone by about 60%
pub fn ring_opacity(t: f32) -> f32 {
    const END: f32 = 0.6;
    const START: f32 = 0.9;
    START * (1.0 - (t / END).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_follows_pane_index() {
        assert_eq!(flash_icon("code", 0), Some("glyph:terminal"), "第 1 个 pane = 第 1 个图标");
        assert_eq!(flash_icon("code", 1), Some("glyph:code"));
        assert_eq!(flash_icon("code", 8), Some("glyph:command"));
    }

    #[test]
    fn no_icon_beyond_nine_panes_or_for_none() {
        assert_eq!(flash_icon("code", 9), None, "超过 9 个 pane 没有 ⌥⌘N，图标留空");
        assert_eq!(flash_icon("none", 0), None, "「不显示」那套是空数组");
    }

    #[test]
    fn unknown_set_falls_back_to_the_code_set() {
        assert_eq!(flash_icon("没有这套", 0), Some("glyph:terminal"), "未知 id 回退到第一套");
        // sets that existed before #349 (emoji beasts, flowers, fruits, ...) are gone; a user who had one stored lands here
        for old in ["beasts", "flowers", "fruits", "dots", "cosmos", "arms", "wild", "glyphs"] {
            assert_eq!(flash_icon(old, 0), Some("glyph:terminal"), "{old}");
        }
    }

    #[test]
    fn every_set_has_nine_or_zero() {
        for s in PANE_ICON_SETS {
            assert!(s.icons.len() == 9 || s.icons.is_empty(), "{} 应该是 9 个（对应 ⌥⌘1–9）", s.id);
        }
    }

    #[test]
    fn name_falls_back_to_pane() {
        assert_eq!(flash_name(Some("makit · main")), "makit · main");
        assert_eq!(flash_name(Some("  ")), "pane");
        assert_eq!(flash_name(None), "pane");
    }

    /// Why test: users can feel the delay from key press to card. The first fade-in frame must already be visible, and fully in quickly
    #[test]
    fn card_is_visible_at_once_and_fully_shown_within_40ms() {
        assert!(card_opacity(0.0) >= 0.5, "第一帧就半透明可见，不是从 0 开始");
        assert_eq!(card_opacity(0.04), 1.0);
        assert!(0.04 * FLASH_MS as f32 <= 40.0, "淡入到位不超过 40ms");
        assert_eq!(card_opacity(0.5), 1.0);
        assert!((card_opacity(0.825) - 0.5).abs() < 1e-4, "65%→100% 线性淡出，中点一半");
        assert_eq!(card_opacity(1.0), 0.0);
    }

    /// Why test: wrong pop-animation numbers show up as an icon stuck at size 0 / a negative font size (vanishes or crashes), not settling back to
    /// its size (icon looks off after landing), or a halo that never clears. GPUI has no CSS safety net for these, so we guard them here
    #[test]
    fn punch_overshoots_then_settles_exactly_at_one() {
        assert!(punch_scale(0.0) < 0.7, "从小处弹出");
        let peak = (0..=100).map(|i| punch_scale(i as f32 / 100.0)).fold(0.0_f32, f32::max);
        assert!(peak > 1.08 && peak < 1.3, "要有过冲但不能夸张到溢出：{peak}");
        assert_eq!(punch_scale(0.38), 1.0, "38% 起稳定在 1.0");
        assert_eq!(punch_scale(1.0), 1.0);
        assert!((0..=100).all(|i| punch_scale(i as f32 / 100.0) > 0.0), "字号不能是 0 或负数");
    }

    #[test]
    fn halo_expands_and_fades_out() {
        let (r0, a0) = halo(0.0);
        let (r1, a1) = halo(0.35);
        let (r2, a2) = halo(0.7);
        assert!(r0 < r1 && r1 < r2, "半径单调变大");
        assert!(a0 > a1 && a1 > a2, "透明度单调变淡");
        assert_eq!(a2, 0.0, "70% 后完全消失");
        assert!(a0 > 0.3 && a0 <= 1.0, "起点要看得见");
        assert_eq!(halo(1.0), (halo(0.7).0, 0.0), "之后保持散尽的状态");
    }

    #[test]
    fn ring_flashes_bright_then_gone() {
        assert!(ring_opacity(0.0) > 0.6, "开头最亮");
        assert!(ring_opacity(0.3) < ring_opacity(0.0));
        assert_eq!(ring_opacity(0.6), 0.0, "60% 后没了");
        assert_eq!(ring_opacity(1.0), 0.0);
    }

    /// Every glyph token in every set must point at an embedded asset (a missing one draws nothing on the card), text badges must fit
    /// the tile, and every set is nine different icons: the pane number is the icon's identity.
    #[test]
    fn every_token_in_every_set_is_drawable_and_unique() {
        use gpui::AssetSource;
        for set in PANE_ICON_SETS.iter().filter(|s| !s.icons.is_empty()) {
            assert_eq!(set.icons.len(), 9, "{}", set.id);
            for ic in set.icons {
                match icon_kind(ic) {
                    IconKind::Glyph(path) => assert!(crate::assets::Assets.load(&path).unwrap().is_some(), "{path} is not embedded ({})", set.id),
                    IconKind::Text(_) => {
                        // every language: the text exists (not the raw key) and fits the tile
                        for loc in makit_core::i18n::LOCALES {
                            let text = match ic.strip_prefix("i18n:") {
                                Some(key) => crate::ts!(key, locale = loc),
                                None => icon_kind(ic).text().unwrap_or_default(),
                            };
                            assert!(!text.is_empty() && !text.starts_with("settings."), "{ic} missing in {loc}");
                            assert!((1..=MAX_BADGE_UNITS).contains(&badge_units(&text)), "{ic} in {loc}: {text:?} does not fit the tile");
                        }
                    }
                    IconKind::Plain(p) => panic!("{} has a plain token {p}", set.id),
                }
            }
            let mut v = set.icons.to_vec();
            v.sort();
            v.dedup();
            assert_eq!(v.len(), 9, "{}: nine different icons", set.id);
        }
        assert!(GLYPH_ANSI.iter().all(|i| *i < 16));
        let mut seen = GLYPH_ANSI.to_vec();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 9, "nine different colours");
    }

    #[test]
    fn badge_text_gets_smaller_as_it_gets_longer() {
        assert!(text_badge_px(2) > text_badge_px(3) && text_badge_px(3) > text_badge_px(4));
        assert_eq!(badge_units("赋能"), 4, "两个汉字 = 4 个单位");
        assert_eq!(badge_units("sudo"), 4);
        assert_eq!(icon_kind("text:404"), IconKind::Text("404".into()));
        assert_eq!(icon_kind("glyph:bug"), IconKind::Glyph("icons/pane-glyph-bug.svg".into()));
        assert_eq!(icon_kind("🐉"), IconKind::Plain("🐉".into()));
    }
}
