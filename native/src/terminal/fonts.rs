//! Terminal fonts: matched to the reference product (and the reference terminal it is built on). Exact parameters from the reference terminal `b1d2b7e` / the reference product `da27bbc` (2026-09-28):
//! - Primary font JetBrains Mono (built into the reference terminal; here the four static styles ship with the app, OFL license in `assets/fonts/OFL.txt`), 13pt
//! - CJK: the reference product maps the CJK ranges to one fixed font based on the system's preferred language (`the reference product's CJK font mapping`) —
//!   ja → Hiragino Sans, zh-Hant / zh-TW / zh-HK → PingFang TC, other zh → PingFang SC.
//!   The system is not left to pick fallbacks by score (scoring favors monospace and often picks decorative fonts; the old stack put the Korean font Apple SD Gothic Neo first,
//!   so some Han characters went through it and some through PingFang → mixed sizes on one line). GPUI's fallback is an ordered list and can't map by range,
//!   but JetBrains Mono has no CJK glyphs, so putting the mapped font first has the same effect
//! - Cells: `Metrics.zig` does `@round(face_width)` / `@round(ascent - descent + line_gap)` in device pixels
//!
//! Why test it separately: a bug shows up as CJK text jumping in size, uneven spacing, or a pane of the same width having a different column count than the reference product.

use std::borrow::Cow;

/// Terminal primary font stack: the first one that loads wins
pub const FONT_STACK: &[&str] = &["JetBrains Mono", "SF Mono", ".AppleSystemUIFontMonospaced", "Menlo"];

/// Fonts bundled with the app (`add_fonts` at startup)
pub fn embedded_fonts() -> Vec<Cow<'static, [u8]>> {
    vec![
        Cow::Borrowed(include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf").as_slice()),
        Cow::Borrowed(include_bytes!("../../assets/fonts/JetBrainsMono-Bold.ttf").as_slice()),
        Cow::Borrowed(include_bytes!("../../assets/fonts/JetBrainsMono-Italic.ttf").as_slice()),
        Cow::Borrowed(include_bytes!("../../assets/fonts/JetBrainsMono-BoldItalic.ttf").as_slice()),
    ]
}

/// The system font that covers each CJK language on macOS, keyed by lowercase BCP 47 prefix. Order matters:
/// Traditional Chinese (script `hant`, regions TW / HK) has to be tried before the bare `zh`.
const CJK_FONT_BY_PREFIX: &[(&[&str], &str)] = &[
    (&["ja"], "Hiragino Sans"),
    (&["zh-hant", "zh-tw", "zh-hk"], "PingFang TC"),
    (&["zh"], "PingFang SC"),
];

/// CJK fallback fonts in the order of the system's preferred languages (`CFLocaleCopyPreferredLanguages`): the
/// first CJK language picks the primary font, the rest follow as a safety net. Without any CJK language the
/// primary one is Simplified Chinese.
pub fn cjk_fallbacks(preferred_languages: &[String]) -> Vec<&'static str> {
    let first = preferred_languages.iter().find_map(|lang| {
        let lang = lang.to_ascii_lowercase();
        CJK_FONT_BY_PREFIX.iter().find(|(prefixes, _)| prefixes.iter().any(|p| lang.starts_with(p))).map(|(_, font)| *font)
    });
    let mut out = vec![first.unwrap_or("PingFang SC")];
    for f in ["PingFang SC", "PingFang TC", "Hiragino Sans", "Apple SD Gothic Neo"] {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

/// System preferred languages (in the order of System Settings 「语言与地区」 (Language & Region)), same as the reference product's `Locale.preferredLanguages`
#[cfg(target_os = "macos")]
pub fn system_preferred_languages() -> Vec<String> {
    use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetValueAtIndex};
    use core_foundation_sys::base::CFRelease;
    use core_foundation_sys::locale::CFLocaleCopyPreferredLanguages;
    use core_foundation_sys::string::{kCFStringEncodingUTF8, CFStringGetCString, CFStringRef};
    let mut out = Vec::new();
    // SAFETY: the array comes from a Copy function, so we CFRelease it; elements are CFStrings owned by the array, read only and not released
    unsafe {
        let arr = CFLocaleCopyPreferredLanguages();
        if arr.is_null() {
            return out;
        }
        for i in 0..CFArrayGetCount(arr) {
            let s = CFArrayGetValueAtIndex(arr, i) as CFStringRef;
            let mut buf = [0i8; 64];
            if !s.is_null() && CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as _, kCFStringEncodingUTF8) != 0 {
                out.push(std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned());
            }
        }
        CFRelease(arr as _);
    }
    out
}

/// System preferred languages outside macOS: the locale environment variables (`LC_ALL`, `LC_MESSAGES`, `LANG`),
/// `zh_CN.UTF-8` becomes `zh-CN`. Windows has no such variables by default, so it falls back to English until a
/// `GetUserPreferredUILanguages` backend is written (platform matrix P20).
#[cfg(not(target_os = "macos"))]
pub fn system_preferred_languages() -> Vec<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .map(|v| v.split(['.', '@']).next().unwrap_or("").replace('_', "-"))
        .filter(|v| !v.is_empty() && v != "C" && v != "POSIX")
        .collect()
}

/// Cell width and height (logical pixels): the reference terminal rounds in device pixels. `advance` / `ascent` / `descent` (positive) / `line_gap`
/// are font metrics in logical pixels, `scale` is the backing scale
pub fn cell_size(advance: f32, ascent: f32, descent: f32, line_gap: f32, scale: f32) -> (f32, f32) {
    let scale = scale.max(1.0);
    let w = (advance * scale).round().max(1.0) / scale;
    let h = ((ascent + descent + line_gap) * scale).round().max(1.0) / scale;
    (w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn langs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn cjk_font_follows_first_cjk_language_like_reference() {
        assert_eq!(cjk_fallbacks(&langs(&["zh-Hans-CN", "en-US"]))[0], "PingFang SC");
        assert_eq!(cjk_fallbacks(&langs(&["en-US", "zh-Hant-TW"]))[0], "PingFang TC");
        assert_eq!(cjk_fallbacks(&langs(&["zh-HK"]))[0], "PingFang TC");
        assert_eq!(cjk_fallbacks(&langs(&["ja-JP", "zh-Hans"]))[0], "Hiragino Sans");
        assert_eq!(cjk_fallbacks(&langs(&["en-US"]))[0], "PingFang SC", "没有 CJK 语言按简体中文");
    }

    #[test]
    fn korean_font_is_never_first_and_no_duplicates() {
        for l in [vec!["zh-Hans"], vec!["ja"], vec!["en"], vec![]] {
            let f = cjk_fallbacks(&langs(&l));
            assert_ne!(f[0], "Apple SD Gothic Neo", "{l:?}：韩文字体排第一会让汉字忽大忽小");
            let mut d = f.clone();
            d.dedup();
            assert_eq!(d.len(), f.len());
        }
    }

    #[test]
    fn cell_size_rounds_in_device_pixels_like_reference() {
        // JetBrains Mono 13pt @2x: advance 7.8 → 15.6 device px → 16 → 8.0; height (12.74+3.9)*2=33.28 → 33 → 16.5
        assert_eq!(cell_size(7.8, 12.74, 3.9, 0.0, 2.0), (8.0, 16.5));
        // The old algorithm floored the width to 7.5 and ceiled the height to 17.0: both differ from the reference terminal
        assert_eq!(cell_size(7.74, 12.0, 4.0, 0.0, 2.0).0, 7.5, "15.48 → 15 → 7.5（四舍五入，不是向上）");
        assert_eq!(cell_size(8.0, 12.0, 4.0, 1.0, 1.0), (8.0, 17.0), "line_gap 计入行高");
    }
}
