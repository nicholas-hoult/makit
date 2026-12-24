//! Source colors of the 18 built-in themes (#248): 10 dark (Embark first, the default) + 8 light.
//!
//! Source: the `.itermcolors` files in <https://github.com/mbadolato/iTerm2-Color-Schemes> (MIT), parsed with `itermcolors::parse_itermcolors`
//! (P3 already converted to sRGB) into hex. The collection is MIT, but its own LICENSE states this covers the repo as a whole, not individual themes;
//! each theme's real upstream project and license is in `THIRD_PARTY_THEMES.md` (verified one by one, #255).
//! Selection criteria: the six main hues correct and not washed out, the 12 common text colors at contrast ≥ 3:1, body text ≥ 7:1 (guarded by `tests::every_builtin_theme_is_readable`).
//! The old 25 sets from before the switch live in `legacy_fixture.rs` (test-only, to compare against the Tauri version's derived results).
//!
//! Moonwalk (no LICENSE file upstream) and Modus Vivendi/Modus Operandi Tinted (upstream is GPL-3.0-or-later,
//! and the author never said the color values themselves may be freely reused) have been removed (#255, decided by the supervisor in #D-2114). Their colors stay in [`REMOVED`]:
//! not for users to pick, only to compute the closest surviving theme for people who had selected them and migrate them (`migrate_removed_theme`).

use super::derive::ThemeSource;

/// (id, name, bg, fg, 16 ANSI colors)
const RAW: [(&str, &str, &str, &str, [&str; 16]); 18] = [
    ("embark", "Embark", "#1e1c31", "#eeffff", ["#1e1c31", "#f0719b", "#a1efd3", "#ffe9aa", "#57c7ff", "#c792ea", "#87dfeb", "#f8f8f2", "#585273", "#f02e6e", "#2ce592", "#ffb378", "#1da0e2", "#a742ea", "#63f2f1", "#a6b3cc"]),
    ("catppuccin-mocha", "Catppuccin Mocha", "#1e1e2e", "#cdd6f4", ["#45475a", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#f5c2e7", "#94e2d5", "#bac2de", "#585b70", "#f7aec2", "#c2ecbf", "#fcd682", "#aeccfc", "#f398da", "#b1eae1", "#a6adc8"]),
    ("catppuccin-macchiato", "Catppuccin Macchiato", "#24273a", "#cad3f5", ["#494d64", "#ed8796", "#a6da95", "#eed49f", "#8aadf4", "#f5bde6", "#8bd5ca", "#b8c0e0", "#5b6078", "#f2a7b2", "#bde3b0", "#f4e3c1", "#adc5f7", "#f493da", "#a5ded6", "#a5adcb"]),
    ("tokyonight", "TokyoNight", "#1a1b26", "#c0caf5", ["#15161e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6", "#414868", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5"]),
    ("github-dark-default", "GitHub Dark Default", "#0d1117", "#e6edf3", ["#484f58", "#ff7b72", "#3fb950", "#d29922", "#58a6ff", "#bc8cff", "#39c5cf", "#b1bac4", "#6e7681", "#ffa198", "#56d364", "#e3b341", "#79c0ff", "#d2a8ff", "#56d4dd", "#ffffff"]),
    ("solarized-osaka-night", "Solarized Osaka Night", "#1a1b26", "#c0caf5", ["#15161e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6", "#414868", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5"]),
    ("ayu-mirage", "Ayu Mirage", "#1f2430", "#cccac2", ["#171b24", "#ed8274", "#87d96c", "#facc6e", "#6dcbfa", "#dabafa", "#90e1c6", "#c7c7c7", "#686868", "#f28779", "#d5ff80", "#ffd173", "#73d0ff", "#dfbfff", "#95e6cb", "#ffffff"]),
    ("carbonfox", "Carbonfox", "#161616", "#f2f4f8", ["#282828", "#ee5396", "#25be6a", "#08bdba", "#78a9ff", "#be95ff", "#33b1ff", "#dfdfe0", "#484848", "#f16da6", "#46c880", "#2dc7c4", "#8cb6ff", "#c8a5ff", "#52bdff", "#e4e4e5"]),
    ("moonfly", "Moonfly", "#080808", "#bdbdbd", ["#323437", "#ff5454", "#8cc85f", "#e3c78a", "#80a0ff", "#cf87e8", "#79dac8", "#c6c6c6", "#949494", "#ff5189", "#36c692", "#c6c684", "#74b2ff", "#ae81ff", "#85dc85", "#e4e4e4"]),
    ("everblush", "Everblush", "#141b1e", "#dadada", ["#232a2d", "#e57474", "#8ccf7e", "#e5c76b", "#67b0e8", "#c47fd5", "#6cbfbf", "#b3b9b8", "#2d3437", "#ef7e7e", "#96d988", "#f4d67a", "#71baf2", "#ce89df", "#67cbe7", "#bdc3c2"]),
    ("github-light-default", "GitHub Light Default", "#ffffff", "#1f2328", ["#24292f", "#cf222e", "#116329", "#4d2d00", "#0969da", "#8250df", "#1b7c83", "#6e7781", "#57606a", "#a40e26", "#1a7f37", "#633c01", "#218bff", "#a475f9", "#3192aa", "#8c959f"]),
    ("github-light-high-contrast", "GitHub Light High Contrast", "#ffffff", "#0e1116", ["#0e1116", "#a0111f", "#024c1a", "#3f2200", "#0349b4", "#622cbc", "#1b7c83", "#66707b", "#4b535d", "#86061d", "#055d20", "#4e2c00", "#1168e3", "#844ae7", "#3192aa", "#88929d"]),
    ("dayfox", "Dayfox", "#f6f2ee", "#3d2b5a", ["#352c24", "#a5222f", "#396847", "#ac5402", "#2848a9", "#6e33ce", "#287980", "#f2e9e1", "#534c45", "#b3434e", "#577f63", "#b86e28", "#4863b6", "#8452d5", "#488d93", "#f4ece6"]),
    ("zenbones-light", "Zenbones Light", "#f0edec", "#2c363c", ["#f0edec", "#a8334c", "#4f6c31", "#944927", "#286486", "#88507d", "#3b8992", "#2c363c", "#cfc1ba", "#94253e", "#3f5a22", "#803d1c", "#1d5573", "#7b3b70", "#2b747c", "#4f5e68"]),
    ("porcelain", "Porcelain", "#fbfbfd", "#2a2e37", ["#2a2e37", "#c60018", "#157424", "#855700", "#004cc8", "#761bc3", "#006873", "#5a6170", "#828896", "#d60027", "#1b842d", "#af2700", "#005bdb", "#862ad2", "#007f8f", "#1b1e25"]),
    ("letterpress", "Letterpress", "#f3ecdf", "#3a352c", ["#3a352c", "#b0202a", "#506b24", "#8a5e0a", "#2a5c8a", "#6e4b2e", "#176b5f", "#aeaba4", "#8e886f", "#b0202a", "#506b24", "#8a4fa0", "#2a5c8a", "#176b5f", "#176b5f", "#3a352c"]),
    ("patina-light", "Patina Light", "#ddd7c4", "#2e2a24", ["#2e2a24", "#9b3b3b", "#34644c", "#6e5817", "#2f626f", "#7a4f47", "#2e6260", "#5a5248", "#625a51", "#833333", "#2d5839", "#634e14", "#2c5660", "#6d463e", "#285654", "#393a34"]),
    ("nvim-light", "Nvim Light", "#e0e2ea", "#14161b", ["#07080d", "#590008", "#005523", "#6b5300", "#004c73", "#470045", "#007373", "#eef1f8", "#4f5258", "#590008", "#005523", "#6b5300", "#004c73", "#470045", "#007373", "#eef1f8"]),
];

/// The three removed themes (#255/#D-2114): licensing unresolved, no longer offered to users, but the original colors are kept solely for
/// `removed_theme` / `nearest_surviving` to compute a migration target for people who had selected them. Never appears in [`builtin_themes`].
const REMOVED: [(&str, &str, &str, &str, [&str; 16]); 3] = [
    ("moonwalk", "Moonwalk", "#e4e2e0", "#061f4a", ["#080808", "#7a0047", "#145b0e", "#733a11", "#002fa7", "#5400a8", "#00566b", "#9c958d", "#494440", "#af1608", "#4c6129", "#7a5000", "#0d50c5", "#952197", "#006092", "#ffffff"]),
    ("modus-vivendi-tinted", "Modus Vivendi Tinted", "#0d0e1c", "#ffffff", ["#0d0e1c", "#ff5f59", "#44bc44", "#d0bc00", "#2fafff", "#feacd0", "#00d3d0", "#a6a6a6", "#595959", "#ff6b55", "#00c06f", "#fec43f", "#79a8ff", "#b6a0ff", "#6ae4b9", "#ffffff"]),
    ("modus-operandi-tinted", "Modus Operandi Tinted", "#fbf7f0", "#000000", ["#000000", "#a60000", "#006800", "#6f5500", "#0031a9", "#721045", "#005e8b", "#a6a6a6", "#595959", "#972500", "#00663f", "#884900", "#3548cf", "#531ab6", "#005f5f", "#595959"]),
];

pub const DEFAULT_THEME_ID: &str = "embark";

pub fn builtin_themes() -> Vec<ThemeSource> {
    RAW.iter().map(from_raw).collect()
}

fn from_raw((id, name, bg, fg, ansi): &(&str, &str, &str, &str, [&str; 16])) -> ThemeSource {
    ThemeSource { id: id.to_string(), name: name.to_string(), bg: bg.to_string(), fg: fg.to_string(), ansi: ansi.iter().map(|s| s.to_string()).collect(), selection: None }
}

/// A removed theme (#255/#D-2114), by id. `None` for anything still in [`builtin_themes`] or never known at all.
pub fn removed_theme(id: &str) -> Option<ThemeSource> {
    REMOVED.iter().find(|r| r.0 == id).map(from_raw)
}

/// Squared Euclidean distance between two `#rrggbb` colors -- a plain visual-closeness metric, not anything
/// perceptual (no need for more than "which of these looks least different").
fn color_dist2(a: &str, b: &str) -> u32 {
    let (ar, ag, ab) = super::derive::hex_to_rgb(a);
    let (br, bg, bb) = super::derive::hex_to_rgb(b);
    let d = |x: u8, y: u8| (x as i32 - y as i32).pow(2) as u32;
    d(ar, br) + d(ag, bg) + d(ab, bb)
}

/// Distance between two themes' full color sets (bg + fg + all 16 ANSI slots), so two themes that merely share a
/// background but clash everywhere else don't count as "close".
fn theme_dist(a: &ThemeSource, b: &ThemeSource) -> u32 {
    color_dist2(&a.bg, &b.bg) + color_dist2(&a.fg, &b.fg) + a.ansi.iter().zip(b.ansi.iter()).map(|(x, y)| color_dist2(x, y)).sum::<u32>()
}

/// Which surviving built-in theme looks most like `removed` (#255/#D-2114): the one a user who had `removed`
/// selected should be migrated to. `builtin_themes()` is never empty, so this always returns something.
pub fn nearest_surviving(removed: &ThemeSource) -> ThemeSource {
    builtin_themes().into_iter().min_by_key(|t| theme_dist(removed, t)).unwrap_or_else(|| from_raw(&RAW[0]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::derive::is_light;

    fn lum(hex: &str) -> f64 {
        let c = |i: usize| {
            let v = u8::from_str_radix(&hex[i..i + 2], 16).unwrap() as f64 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * c(1) + 0.7152 * c(3) + 0.0722 * c(5)
    }

    /// WCAG contrast ratio
    fn contrast(a: &str, b: &str) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Why test this (#248): built-in themes must be readable on both light and dark backgrounds. In the old light themes yellow, orange and light
    /// green were only 1.7:1 on white, so terminal warnings and diff green lines were nearly invisible. This rule blocks bad themes added later, no eyeballing
    #[test]
    fn every_builtin_theme_is_readable() {
        let mut bad = Vec::new();
        for t in builtin_themes() {
            let body = contrast(&t.fg, &t.bg);
            // red green yellow blue magenta cyan + bright variants: the 12 colors terminals use most for text
            let worst = [1, 2, 3, 4, 5, 6, 9, 10, 11, 12, 13, 14].iter().map(|&i| contrast(&t.ansi[i], &t.bg)).fold(f64::MAX, f64::min);
            if body < 7.0 || worst < 3.0 {
                bad.push(format!("{}：正文 {body:.1}:1、最差的文字色 {worst:.1}:1", t.name));
            }
        }
        assert!(bad.is_empty(), "这些主题看不清（正文要 ≥ 7:1、常用文字色要 ≥ 3:1）：\n{}", bad.join("\n"));
    }

    #[test]
    fn ids_are_unique_and_the_first_one_is_the_default() {
        let themes = builtin_themes();
        let mut ids: Vec<_> = themes.iter().map(|t| t.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), themes.len(), "id 不能重复");
        assert_eq!(themes[0].id, DEFAULT_THEME_ID, "第一个就是默认主题");
        assert!(!is_light(&themes[0].bg), "默认主题是深色（Embark）");
    }

    #[test]
    fn dark_themes_come_first_then_light() {
        let themes = builtin_themes();
        let (dark, light) = (themes.iter().filter(|t| !is_light(&t.bg)).count(), themes.iter().filter(|t| is_light(&t.bg)).count());
        assert_eq!((dark, light), (10, 8), "深色 10（Embark + 9）、浅色 8（#255/#D-2114 撤下 Moonwalk 后）");
    }

    /// #255/#D-2114: these three have unresolved licensing and are no longer offered, but their colors still resolve and yield a migration target
    #[test]
    fn removed_themes_are_not_in_the_builtin_list_but_still_resolve_and_have_a_migration_target() {
        for id in ["moonwalk", "modus-vivendi-tinted", "modus-operandi-tinted"] {
            assert!(!builtin_themes().iter().any(|t| t.id == id), "{id} 不该再出现在可选列表里");
            let removed = removed_theme(id).unwrap_or_else(|| panic!("{id} 该在 REMOVED 里"));
            let nearest = nearest_surviving(&removed);
            assert_ne!(nearest.id, id, "迁移目标必须是现存的主题");
            assert!(builtin_themes().iter().any(|t| t.id == nearest.id));
        }
        assert!(removed_theme("embark").is_none(), "没被撤下的主题不该出现在 REMOVED 里");
    }

    /// Why test this: the closest surviving theme should be "picked from the same tone", never across light/dark — a dark theme migrating to a light one is a glaring jump
    #[test]
    fn nearest_surviving_does_not_cross_light_and_dark() {
        for id in ["moonwalk", "modus-vivendi-tinted", "modus-operandi-tinted"] {
            let removed = removed_theme(id).unwrap();
            let nearest = nearest_surviving(&removed);
            assert_eq!(is_light(&removed.bg), is_light(&nearest.bg), "{id} 迁去了 {}，深浅色不一致", nearest.id);
        }
    }
}
