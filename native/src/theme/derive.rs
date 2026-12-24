//! Theme derivation (ported from `deriveVars` in `src/theme.ts`): a theme only supplies source colors (bg / fg / the 16 ANSI colors /
//! optional selection); every other UI color is derived by rule.
//!
//! Why it is tested separately: both UIs (the WebView version and the GPUI version) must draw the same colors for the same theme id.
//! The derivation iterates on contrast (`readable` / `readable_on`); a slightly different formula or rounding and some themes'
//! secondary text / badge colors no longer match the WebView version, which only looks "a bit grey" with no obvious cause.
//! So the test compares item by item against the TS version's results for 25 themes (`tests/fixtures/theme-derived.json`).
//!
//! The output is a `--var-name → color string` map with the same keys as the TS version (`--bg-soft`, `--fg-muted`, ...),
//! values are `#rrggbb` or `rgba(r,g,b,a)`; the GPUI side converts them to RGBA with `parse_color`.

use std::collections::BTreeMap;

/// A theme's source colors. Fields map one to one to the TS `ThemeSource` (same serde names; imported themes
/// are deserialized as is from localStorage `makit-imported-themes`).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ThemeSource {
    pub id: String,
    pub name: String,
    pub bg: String,
    pub fg: String,
    /// The 16 ANSI colors, in order: black red green yellow blue magenta cyan white, then bright in the same order; missing ones fall back to fg
    pub ansi: Vec<String>,
    /// Terminal selection background; when absent, translucent black / white depending on brightness
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
}

pub const ANSI_NAMES: [&str; 16] = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    "bright-black", "bright-red", "bright-green", "bright-yellow",
    "bright-blue", "bright-magenta", "bright-cyan", "bright-white",
];

// ---------- Color utilities (one to one with theme.ts) ----------

/// JS `Math.round`: `floor(x + 0.5)`. Differs from Rust's `round` (away from zero) only on negative .5;
/// written the JS way so the two sides do not differ by 1 if a negative value ever shows up.
fn js_round(n: f64) -> f64 {
    (n + 0.5).floor()
}

fn clamp255(n: f64) -> u8 {
    js_round(n).clamp(0.0, 255.0) as u8
}

/// `#rrggbb` → (r,g,b); a malformed value gives (0,0,0), same as TS
pub fn hex_to_rgb(hex: &str) -> (u8, u8, u8) {
    let h = hex.strip_prefix('#').unwrap_or(hex);
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return (0, 0, 0);
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    (p(0), p(2), p(4))
}

fn rgb_hex(r: f64, g: f64, b: f64) -> String {
    format!("#{:02x}{:02x}{:02x}", clamp255(r), clamp255(g), clamp255(b))
}

/// Linear interpolation a → b; t=0 gives a, t=1 gives b
pub fn mix(a: &str, b: &str, t: f64) -> String {
    let (ar, ag, ab) = hex_to_rgb(a);
    let (br, bg, bb) = hex_to_rgb(b);
    let (ar, ag, ab, br, bg, bb) = (ar as f64, ag as f64, ab as f64, br as f64, bg as f64, bb as f64);
    rgb_hex(ar + (br - ar) * t, ag + (bg - ag) * t, ab + (bb - ab) * t)
}

/// amount > 0 adds white, < 0 adds black
pub fn lighten(hex: &str, amount: f64) -> String {
    let (r, g, b) = hex_to_rgb(hex);
    rgb_hex(r as f64 + 255.0 * amount, g as f64 + 255.0 * amount, b as f64 + 255.0 * amount)
}

/// Layout divider colour: the terminal background with its HSB brightness scaled down — 8 % on a light
/// background, 40 % on a dark one. Scaling brightness keeps hue and saturation, so every channel scales
/// by the same factor. The line is therefore always a slightly darker shade of the background instead of a
/// grey overlay, which is what makes pane and sidebar edges read as crisp rather than coarse (#260).
pub fn divider(bg: &str) -> String {
    let k = if rel_lum(bg) > 0.5 { 1.0 - 0.08 } else { 1.0 - 0.4 };
    let (r, g, b) = hex_to_rgb(bg);
    rgb_hex(r as f64 * k, g as f64 * k, b as f64 * k)
}

/// WCAG relative luminance
pub fn rel_lum(hex: &str) -> f64 {
    let (r, g, b) = hex_to_rgb(hex);
    let lin = |c: u8| {
        let s = c as f64 / 255.0;
        if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

pub fn contrast(a: &str, b: &str) -> f64 {
    let (la, lb) = (rel_lum(a), rel_lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Light if the bg relative luminance is > 0.35
pub fn is_light(hex: &str) -> bool {
    rel_lum(hex) > 0.35
}

/// Push color away from bg until the contrast is met; keeps badge / status text readable in every theme
pub fn readable(color: &str, bg: &str, min: f64) -> String {
    if contrast(color, bg) >= min {
        return color.to_string();
    }
    let toward_dark = is_light(bg);
    let mut c = color.to_string();
    for _ in 0..25 {
        c = lighten(&c, if toward_dark { -0.04 } else { 0.04 });
        if contrast(&c, bg) >= min {
            return c;
        }
    }
    if toward_dark { "#000000".into() } else { "#ffffff".into() }
}

/// The reverse: the color block is itself a background; pull it toward base until fg is still readable on it
pub fn readable_on(color: &str, fg: &str, base: &str, min: f64) -> String {
    let mut c = color.to_string();
    let mut i = 0;
    while i < 20 && contrast(fg, &c) < min {
        c = mix(&c, base, 0.12);
        i += 1;
    }
    c
}

// ---------- Derivation ----------

/// Line by line with `deriveVars` in `theme.ts`; for the "why" behind each step see the TS original.
pub fn derive_vars(src: &ThemeSource) -> BTreeMap<String, String> {
    let bg = src.bg.as_str();
    let fg = src.fg.as_str();
    let light = is_light(bg);
    let mut v: BTreeMap<String, String> = BTreeMap::new();
    v.insert("--bg".into(), bg.into());
    v.insert("--fg".into(), fg.into());
    for (i, n) in ANSI_NAMES.iter().enumerate() {
        // TS: `src.ansi[i] || fg`, so an empty string also counts as missing
        let c = src.ansi.get(i).filter(|s| !s.is_empty()).map(|s| s.as_str()).unwrap_or(fg);
        v.insert(format!("--ansi-{n}"), c.into());
    }
    let ansi = |v: &BTreeMap<String, String>, n: &str| v[&format!("--ansi-{n}")].clone();

    // Dark background: add white to bg to stack layers; light background: add black
    let tint = |amt: f64| lighten(bg, if light { -amt } else { amt });
    // On light backgrounds the bright colors are usually too bright, so prefer the normal ones; the opposite on dark
    let pick = |v: &BTreeMap<String, String>, base: &str, bright: &str| {
        if light { ansi(v, base) } else { ansi(v, bright) }
    };

    let accent = readable(&pick(&v, "blue", "bright-blue"), bg, 4.0);

    v.insert("--bg-soft".into(), tint(0.055));
    v.insert("--bg-hover".into(), tint(0.105));
    v.insert("--bg-active".into(), mix(bg, &accent, if light { 0.18 } else { 0.26 }));
    v.insert("--border".into(), tint(if light { 0.195 } else { 0.155 }));
    v.insert("--border-strong".into(), tint(if light { 0.36 } else { 0.30 }));
    v.insert("--fg-muted".into(), readable(&mix(fg, bg, 0.42), bg, 3.0));
    v.insert("--fg-subtle".into(), readable(&mix(fg, bg, 0.62), bg, 2.2));
    v.insert("--accent".into(), accent.clone());
    v.insert("--accent-text".into(), accent.clone());
    let accent_fg = if contrast("#ffffff", &accent) >= contrast("#000000", &accent) { "#ffffff" } else { "#000000" };
    v.insert("--accent-fg".into(), accent_fg.into());
    let accent_alt = readable(&pick(&v, "magenta", "bright-magenta"), bg, 4.0);
    v.insert("--accent-alt".into(), accent_alt);
    let danger = readable(&pick(&v, "red", "bright-red"), bg, 4.0);
    let success = readable(&pick(&v, "green", "bright-green"), bg, 4.0);
    let warning = readable(&pick(&v, "yellow", "bright-yellow"), bg, 4.0);
    let info = readable(&pick(&v, "cyan", "bright-cyan"), bg, 4.0);
    v.insert("--danger".into(), danger.clone());
    v.insert("--success".into(), success);
    v.insert("--warning".into(), warning.clone());
    v.insert("--info".into(), info);

    let hl_all = readable(&warning, bg, 4.0);
    let hl_active = readable(&mix(&warning, &danger, 0.55), bg, 4.0);
    v.insert("--search-match-bg".into(), readable_on(&mix(bg, &hl_all, if light { 0.40 } else { 0.32 }), fg, bg, 3.2));
    v.insert(
        "--search-match-active-bg".into(),
        readable_on(&mix(bg, &hl_active, if light { 0.62 } else { 0.52 }), fg, bg, 3.2),
    );
    v.insert("--search-match-border".into(), hl_all);
    v.insert("--search-match-active-border".into(), hl_active);
    let selection = src
        .selection
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| if light { "rgba(0,0,0,0.16)".into() } else { "rgba(255,255,255,0.22)".into() });
    v.insert("--selection-bg".into(), selection);
    v.insert(
        "--selection-bg-inactive".into(),
        if light { "rgba(0,0,0,0.09)" } else { "rgba(255,255,255,0.12)" }.into(),
    );
    v.insert("--shadow".into(), if light { "rgba(0,0,0,0.13)" } else { "rgba(0,0,0,0.45)" }.into());
    v.insert("--shadow-strong".into(), if light { "rgba(0,0,0,0.18)" } else { "rgba(0,0,0,0.60)" }.into());
    v.insert("--scrim".into(), if light { "rgba(0,0,0,0.24)" } else { "rgba(0,0,0,0.48)" }.into());
    v.insert("color-scheme".into(), if light { "light" } else { "dark" }.into());
    v
}

/// The dedicated "needs your attention" color (#278), kept out of the `derive_vars` map: that map must match the TS version item by item (see the file header),
/// and adding a key TS does not have would make every theme's variable count and contents mismatch.
///
/// Why not just use `--warning`: `--warning` is pure yellow pushed by `readable()` until its contrast with bg is met; on dark backgrounds it gets lighter,
/// but on light backgrounds it keeps getting darker. Pure yellow starts with low contrast, so by the time it passes it has slid into olive brown and no longer looks like a warning color. `--danger`
/// is eye-catching enough, but it is reserved for errors, and borrowing it for a waiting state would mix the two up. Instead this uses an orange mixed half and half from red and yellow, also run through
/// `readable()`; orange stays orange when darkened, does not slide toward brown, and does not clash with the error red.
pub fn attention(vars: &BTreeMap<String, String>, bg: &str, light: bool) -> String {
    let ansi = |n: &str| vars[&format!("--ansi-{n}")].clone();
    let pick = |base: &str, bright: &str| if light { ansi(base) } else { ansi(bright) };
    let orange = mix(&pick("red", "bright-red"), &pick("yellow", "bright-yellow"), 0.5);
    readable(&orange, bg, 4.0)
}

/// `#rrggbb` / `rgba(r,g,b,a)` → (r,g,b,a), each component 0–1. Returns None if unrecognized.
pub fn parse_color(s: &str) -> Option<[f32; 4]> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        if h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()) {
            let (r, g, b) = hex_to_rgb(s);
            return Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]);
        }
        return None;
    }
    let inner = s.strip_prefix("rgba(")?.strip_suffix(')')?;
    let parts: Vec<f32> = inner.split(',').map(|p| p.trim().parse::<f32>()).collect::<Result<_, _>>().ok()?;
    if parts.len() != 4 {
        return None;
    }
    Some([parts[0] / 255.0, parts[1] / 255.0, parts[2] / 255.0, parts[3]])
}

#[cfg(test)]
mod tests {
    #[test]
    fn divider_is_a_darker_shade_of_the_background() {
        // light background: brightness x 0.92
        assert_eq!(divider("#ffffff"), "#ebebeb");
        // dark background: brightness x 0.6, hue kept (all channels scale together)
        let d = hex_to_rgb(&divider("#1e2030"));
        assert_eq!(d, (18, 19, 29));
        // never lighter than the background
        for bg in ["#000000", "#282a36", "#fdf6e3", "#ffffff"] {
            assert!(rel_lum(&divider(bg)) <= rel_lum(bg) + 1e-9, "{bg}");
        }
    }

    use super::*;
    use crate::theme::legacy_fixture::legacy_themes;

    fn theme(id: &str) -> ThemeSource {
        legacy_themes().into_iter().find(|t| t.id == id).unwrap()
    }

    #[test]
    fn attention_keeps_contrast_against_every_background() {
        // Same 4.0 threshold as the other semantic colors (#278), otherwise it blurs into bg in some themes
        for src in legacy_themes() {
            let vars = derive_vars(&src);
            let bg = src.bg.as_str();
            let attn = attention(&vars, bg, is_light(bg));
            assert!(contrast(&attn, bg) >= 4.0 - 1e-9, "{}: attention={attn} bg={bg} contrast={}", src.id, contrast(&attn, bg));
        }
    }

    #[test]
    fn attention_is_not_the_muddy_warning_on_a_light_background() {
        // Root cause of #278: readable() keeps darkening pure yellow on light backgrounds until it turns olive brown and no longer looks like a warning;
        // attention uses a half red, half yellow orange before readable(), stays orange when darkened, and must not coincide with the old --warning
        let src = theme("vscode-light");
        let vars = derive_vars(&src);
        let warning = &vars["--warning"];
        let attn = attention(&vars, &src.bg, true);
        assert_ne!(&attn, warning, "在浅色主题下应该和旧的 --warning 不一样");
    }

    #[test]
    fn attention_sits_between_red_and_yellow_so_it_wont_be_mistaken_for_an_error() {
        // What makes it orange: of the R, G, B channels, green sits between red and blue and is clearly weaker than red. Pure red (danger) has green near 0,
        // pure yellow (the old warning) has green near red. One representative input from each of two themes (dark / light)
        for id in ["vscode-dark", "vscode-light"] {
            let src = theme(id);
            let vars = derive_vars(&src);
            let light = is_light(&src.bg);
            let attn = attention(&vars, &src.bg, light);
            let danger = &vars["--danger"];
            assert_ne!(&attn, danger, "{id}: attention 不该和 danger 撞色");
            let (r, g, b) = hex_to_rgb(&attn);
            assert!(g > b, "{id}: attention={attn} 应该比纯红多一点绿（更偏橙）");
            assert!((r as i32 - g as i32) > 10, "{id}: attention={attn} 绿不该追平红（否则就是纯黄）");
        }
    }

    /// Results of the TS version (`deriveVars` in `src/theme.ts`) for the 25 built-in themes of that time (now kept in `legacy_fixture.rs`) + 2 edge inputs
    const FIXTURE: &str = include_str!("../../tests/fixtures/theme-derived.json");

    fn fixture() -> BTreeMap<String, BTreeMap<String, String>> {
        serde_json::from_str(FIXTURE).expect("fixture 不是合法 JSON")
    }

    #[test]
    fn every_legacy_theme_derives_exactly_like_the_ts_version() {
        let want = fixture();
        let themes = legacy_themes();
        assert_eq!(themes.len(), 25, "fixture 对应的 25 套");
        let mut diffs = Vec::new();
        for t in &themes {
            let expected = want.get(&t.id).unwrap_or_else(|| panic!("fixture 里没有 {}", t.id));
            let got = derive_vars(t);
            for (k, ev) in expected {
                match got.get(k) {
                    Some(gv) if gv == ev => {}
                    other => diffs.push(format!("{} {k}: TS={ev} Rust={other:?}", t.id)),
                }
            }
            assert_eq!(got.len(), expected.len(), "{} 的变量个数和 TS 版不同", t.id);
        }
        assert!(diffs.is_empty(), "和 TS 版推导不一致：\n{}", diffs.join("\n"));
    }

    #[test]
    fn edge_inputs_match_ts_too() {
        let want = fixture();
        let vs = legacy_themes()[0].ansi.clone();
        let with_sel = ThemeSource {
            id: "x".into(),
            name: "x".into(),
            bg: "#101820".into(),
            fg: "#e0e0e0".into(),
            ansi: vs,
            selection: Some("#334455".into()),
        };
        assert_eq!(&derive_vars(&with_sel), &want["x-with-selection"]);
        let short = ThemeSource {
            id: "y".into(),
            name: "y".into(),
            bg: "#f0f0f0".into(),
            fg: "#202020".into(),
            ansi: vec!["#000000".into(), "#aa0000".into()],
            selection: None,
        };
        assert_eq!(&derive_vars(&short), &want["x-short-ansi"], "ANSI 缺的用 fg 补");
    }

    #[test]
    fn light_dark_threshold_and_color_parsing() {
        assert!(is_light("#ffffff") && !is_light("#1e1e1e"));
        assert_eq!(parse_color("#ff0080"), Some([1.0, 0.0, 128.0 / 255.0, 1.0]));
        assert_eq!(parse_color("rgba(255,255,255,0.22)"), Some([1.0, 1.0, 1.0, 0.22]));
        assert_eq!(parse_color("light"), None);
        assert_eq!(hex_to_rgb("zz"), (0, 0, 0), "格式不对和 TS 一样当黑色");
    }
}
