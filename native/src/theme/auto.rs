//! Pick the default theme from the system appearance on first launch (#256 A6).
//!
//! Rule: **while the user has not explicitly chosen a theme (`chosen == false`) the theme keeps following the system appearance** — GitHub Light Default for light, Embark for dark;
//! once chosen explicitly (picking a theme in settings, importing a theme) it is fixed. Older state files have no `chosen`; it reads back as "chosen", so their appearance is not changed.
//!
//! Why test it separately: if this rule is wrong, either a new user on a light system is greeted by a black background, or an existing user's theme changes mysteriously after an upgrade.
//! `MAKIT_APPEARANCE=light|dark` overrides the system appearance in dev for reproduction (no need to flip the real system setting).

use gpui::{App, Entity, WindowAppearance};

use crate::state::AppState;

use super::builtin::DEFAULT_THEME_ID;

/// Default theme when the system appearance is light (the readability test passes, worst text color 3.2:1)
pub const LIGHT_DEFAULT_ID: &str = "github-light-default";

/// Which built-in theme to use when none has been explicitly chosen, by system appearance
pub fn auto_theme_id(dark: bool) -> &'static str {
    if dark { DEFAULT_THEME_ID } else { LIGHT_DEFAULT_ID }
}

/// The theme id actually in effect: the saved one if chosen, otherwise by system appearance
pub fn effective_theme_id<'a>(chosen: bool, id: &'a str, dark: bool) -> &'a str {
    if chosen { id } else { auto_theme_id(dark) }
}

/// Fold GPUI's four appearances (Light / VibrantLight / Dark / VibrantDark) into "is it dark"
pub fn is_dark(a: WindowAppearance) -> bool {
    matches!(a, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

/// The value of `MAKIT_APPEARANCE`: `light` / `dark` (case and whitespace ignored); anything else counts as unset
pub fn parse_override(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "light" => Some(false),
        "dark" => Some(true),
        _ => None,
    }
}

/// Compute the theme to use from the current preference and system appearance and apply it (called at startup, on system appearance change, and after a theme change in settings)
pub fn refresh(state: &Entity<AppState>, cx: &mut App) {
    let t = state.read(cx).prefs.theme.clone();
    let dark = system_is_dark(cx);
    super::set_theme(effective_theme_id(t.chosen, &t.id, dark), &t.imported, cx);
}

/// Whether the system is in dark appearance right now (`MAKIT_APPEARANCE` takes priority, for reproduction in dev)
pub fn system_is_dark(cx: &App) -> bool {
    std::env::var("MAKIT_APPEARANCE").ok().and_then(|v| parse_override(&v)).unwrap_or_else(|| is_dark(cx.window_appearance()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::builtin::builtin_themes;
    use crate::theme::derive::is_light;

    #[test]
    fn unchosen_follows_the_system_appearance() {
        assert_eq!(effective_theme_id(false, "dracula", true), DEFAULT_THEME_ID, "深色系统 → Embark");
        assert_eq!(effective_theme_id(false, "dracula", false), LIGHT_DEFAULT_ID, "浅色系统 → GitHub Light Default");
        assert_eq!(effective_theme_id(false, "", false), LIGHT_DEFAULT_ID);
    }

    /// Why test it: a chosen theme must not be overridden by the appearance; otherwise a user who picked a theme sees it change whenever the system flips between light and dark
    #[test]
    fn chosen_theme_ignores_the_system_appearance() {
        assert_eq!(effective_theme_id(true, "nord", true), "nord");
        assert_eq!(effective_theme_id(true, "nord", false), "nord");
        assert_eq!(effective_theme_id(true, "imported:我的", false), "imported:我的");
    }

    #[test]
    fn the_two_auto_themes_exist_and_have_the_right_brightness() {
        let all = builtin_themes();
        let dark = all.iter().find(|t| t.id == auto_theme_id(true)).expect("深色默认主题要在内置列表里");
        let light = all.iter().find(|t| t.id == auto_theme_id(false)).expect("浅色默认主题要在内置列表里（改名后默认悄悄回退到深色就是这条红）");
        assert!(!is_light(&dark.bg), "深色默认要真的是深色");
        assert!(is_light(&light.bg), "浅色默认要真的是浅色");
    }

    #[test]
    fn all_four_gpui_appearances_fold_to_light_or_dark() {
        assert!(!is_dark(WindowAppearance::Light) && !is_dark(WindowAppearance::VibrantLight));
        assert!(is_dark(WindowAppearance::Dark) && is_dark(WindowAppearance::VibrantDark));
    }

    #[test]
    fn appearance_override_parsing() {
        assert_eq!(parse_override("light"), Some(false));
        assert_eq!(parse_override(" DARK "), Some(true));
        assert_eq!(parse_override("乱写"), None);
        assert_eq!(parse_override(""), None);
    }
}
