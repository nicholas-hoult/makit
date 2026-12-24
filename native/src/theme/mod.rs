//! Theme: the `Theme` global (GPUI Global).
//!
//! Reading colors: `cx.theme().bg_soft` / `cx.theme().ansi[4]` … (`use crate::theme::ActiveTheme;`).
//! Field names map to the TS version's CSS variables (`--bg-soft` → `bg_soft`); variables not listed as fields use `theme.var("--xxx")`.
//! Switching themes: `theme::set_theme(id, cx)` (refreshes all windows; the caller persists it by writing `prefs.theme.id`).
//!
//! Pure logic: `derive` (derivation rules, tested item by item against the TS version), `builtin` (the built-in source color sets, 18 today), `itermcolors` (import).

pub mod auto;
pub mod builtin;
pub mod derive;
pub mod itermcolors;
#[cfg(test)]
pub mod legacy_fixture;

use std::collections::BTreeMap;

use gpui::{App, Global, Hsla, Rgba};

use derive::{derive_vars, parse_color, ThemeSource};

#[derive(Clone, Debug)]
pub struct Theme {
    pub source: ThemeSource,
    pub light: bool,
    pub bg: Hsla,
    pub fg: Hsla,
    pub bg_soft: Hsla,
    pub bg_hover: Hsla,
    pub bg_active: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    /// Layout divider (pane splits, sidebar edge): a darker shade of the background (#260)
    pub divider: Hsla,
    pub fg_muted: Hsla,
    pub fg_subtle: Hsla,
    pub accent: Hsla,
    pub accent_fg: Hsla,
    pub accent_alt: Hsla,
    pub danger: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    /// Dedicated "needs your attention" color: the corner marks, badges and ⌘K / notification-center rows for sessions waiting on you (#278).
    /// Not in the TS-parity table of `derive_vars`; see the doc comment on `derive::attention`
    pub attention: Hsla,
    pub info: Hsla,
    pub selection_bg: Hsla,
    pub selection_bg_inactive: Hsla,
    pub search_match_bg: Hsla,
    pub search_match_active_bg: Hsla,
    pub shadow: Hsla,
    pub scrim: Hsla,
    /// The 16 ANSI colors (for the terminal palette)
    pub ansi: [Hsla; 16],
    /// All derived values (`--var-name` → color string)
    pub vars: BTreeMap<String, String>,
}

impl Global for Theme {}

pub fn to_hsla(s: &str) -> Hsla {
    let [r, g, b, a] = parse_color(s).unwrap_or([1.0, 0.0, 1.0, 1.0]); // unparseable colors render magenta so they stand out
    Rgba { r, g, b, a }.into()
}

impl Theme {
    pub fn from_source(source: ThemeSource) -> Self {
        let vars = derive_vars(&source);
        let c = |k: &str| to_hsla(vars.get(k).map(|s| s.as_str()).unwrap_or(""));
        let ansi = std::array::from_fn(|i| c(&format!("--ansi-{}", derive::ANSI_NAMES[i])));
        let light = derive::is_light(&source.bg);
        Self {
            light,
            bg: c("--bg"),
            fg: c("--fg"),
            bg_soft: c("--bg-soft"),
            bg_hover: c("--bg-hover"),
            bg_active: c("--bg-active"),
            border: c("--border"),
            border_strong: c("--border-strong"),
            // not part of the TS-parity variable set (`derive_vars`), so it is derived here
            divider: to_hsla(&derive::divider(&source.bg)),
            fg_muted: c("--fg-muted"),
            fg_subtle: c("--fg-subtle"),
            accent: c("--accent"),
            accent_fg: c("--accent-fg"),
            accent_alt: c("--accent-alt"),
            danger: c("--danger"),
            success: c("--success"),
            warning: c("--warning"),
            // not part of the TS-parity variable set (`derive_vars`), so it is derived here (#278)
            attention: to_hsla(&derive::attention(&vars, &source.bg, light)),
            info: c("--info"),
            selection_bg: c("--selection-bg"),
            selection_bg_inactive: c("--selection-bg-inactive"),
            search_match_bg: c("--search-match-bg"),
            search_match_active_bg: c("--search-match-active-bg"),
            shadow: c("--shadow"),
            scrim: c("--scrim"),
            ansi,
            source,
            vars,
        }
    }

    /// Find a theme by id: built-in → imported → default (same as the TS version's getTheme)
    pub fn by_id(id: &str, imported: &[ThemeSource]) -> Self {
        let src = builtin::builtin_themes()
            .into_iter()
            .find(|t| t.id == id)
            .or_else(|| imported.iter().find(|t| t.id == id).cloned())
            .unwrap_or_else(|| builtin::builtin_themes().remove(0));
        Self::from_source(src)
    }

    pub fn var(&self, name: &str) -> Hsla {
        to_hsla(self.vars.get(name).map(|s| s.as_str()).unwrap_or(""))
    }
}

/// `cx.theme()` shorthand
pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &Theme {
        self.global::<Theme>()
    }
}

/// Switch the theme and redraw all windows
pub fn set_theme(id: &str, imported: &[ThemeSource], cx: &mut App) {
    cx.set_global(Theme::by_id(id, imported));
    cx.refresh_windows();
}

/// Result of one migration (#255/#D-2114): the two names needed for the one-time notice shown after launch
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeMigration {
    pub from_name: String,
    pub to_id: String,
    pub to_name: String,
}

/// If `id` is one of the three removed themes (licensing unresolved, see `builtin::REMOVED`), replace it in place with the closest surviving
/// theme by color and return the migration result so the caller can show a one-time notice; otherwise do nothing and return `None`. The caller
/// is responsible for saving the changed `id` back to prefs — this function only modifies the value passed in and never touches persistence
pub fn migrate_removed_theme(id: &mut String) -> Option<ThemeMigration> {
    let removed = builtin::removed_theme(id)?;
    let nearest = builtin::nearest_surviving(&removed);
    *id = nearest.id.clone();
    Some(ThemeMigration { from_name: removed.name, to_id: nearest.id, to_name: nearest.name })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_id_falls_back_to_default_and_imported_is_found() {
        assert_eq!(Theme::by_id("没有这个", &[]).source.id, builtin::DEFAULT_THEME_ID);
        let imp = ThemeSource { id: "imported:x".into(), name: "x".into(), bg: "#ffffff".into(), fg: "#000000".into(), ansi: vec![], selection: None };
        let t = Theme::by_id("imported:x", &[imp]);
        assert!(t.light);
        assert_eq!(t.bg, to_hsla("#ffffff"));
    }

    /// Why test this (#255/#D-2114): a selected removed theme must be replaced in place with a surviving one, not left as a dead id that `by_id`
    /// can't find and only the default-theme fallback covers — otherwise users find "my theme turned into the default" without knowing why
    #[test]
    fn migrate_removed_theme_rewrites_the_id_and_reports_the_names() {
        let mut id = "moonwalk".to_string();
        let m = migrate_removed_theme(&mut id).expect("moonwalk 是被撤下的主题之一");
        assert_eq!(m.from_name, "Moonwalk");
        assert_eq!(id, m.to_id, "传进去的 id 要被原地改写");
        assert!(builtin::builtin_themes().iter().any(|t| t.id == id), "改写后的 id 必须是现存主题");
    }

    #[test]
    fn migrate_removed_theme_leaves_a_surviving_id_untouched() {
        let mut id = "embark".to_string();
        assert_eq!(migrate_removed_theme(&mut id), None);
        assert_eq!(id, "embark");
    }
}
