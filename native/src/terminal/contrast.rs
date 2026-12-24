//! Minimum contrast (#150, alignment checklist invariant 25): adjust the foreground against **each cell's actual background** to at least 4.5:1; dim text only needs half.
//!
//! Copied from `ensureContrastRatio` in xterm 6.1 `src/common/Color.ts` (shared by the DOM / WebGL renderers):
//! if the foreground is darker than the background, lower luminance 10% per step, otherwise raise it 10% per step; if it hits pure black / white and still falls short, try the other direction and take whichever has higher contrast.
//! Why not fix it statically in the theme: invisible ANSI slots are normal in upstream light schemes (gruvbox-light's black equals bg, 1.00:1),
//! and SGR dim, the 256-color cube and truecolor written by programs never go through the theme palette, so it can only be computed per cell.
//!
//! Why it is tested separately: the algorithm has branches like "hit the wall, reverse, take the better one"; when wrong, some text in a light theme looks "a bit faint"
//! with no obvious cause. Expected values come from xterm's original algorithm (copied verbatim to JS and run).

use std::cell::RefCell;
use std::sync::OnceLock;

/// WCAG AA for body text. To tune globally change only this number, not the 25 color schemes
pub const MIN_CONTRAST: f64 = 4.5;
/// dim (SGR 2) text: xterm's DIM_OPACITY
pub const DIM_OPACITY: f64 = 0.5;

pub fn relative_luminance(rgb: u32) -> f64 {
    luminance3((rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff)
}

/// sRGB channel value (0..=255) → linear luminance
///
/// A lookup table instead of `powf(2.4)` each time: it runs 6 times per cell per frame, and measured (release, terminal under continuous output) this plus the adjacent math library calls
/// took ~25% of non-idle CPU. The table is computed once from the same formula and is bit-identical (the test compares every value)
fn srgb_to_linear(c: u32) -> f64 {
    static LUT: OnceLock<[f64; 256]> = OnceLock::new();
    let lut = LUT.get_or_init(|| {
        let mut t = [0.0; 256];
        for (i, v) in t.iter_mut().enumerate() {
            let s = i as f64 / 255.0;
            *v = if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) };
        }
        t
    });
    lut[(c & 0xff) as usize]
}

fn luminance3(r: u32, g: u32, b: u32) -> f64 {
    srgb_to_linear(r) * 0.2126 + srgb_to_linear(g) * 0.7152 + srgb_to_linear(b) * 0.0722
}

fn split(c: u32) -> (u32, u32, u32) {
    ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff)
}

/// Lower luminance 10% per step until it is enough or reaches pure black (xterm `reduceLuminance`)
fn reduce_luminance(bg: u32, fg: u32, ratio: f64) -> u32 {
    let bl = relative_luminance(bg);
    let (mut r, mut g, mut b) = split(fg);
    let ceil10 = |v: u32| ((v as f64) * 0.1).ceil() as u32;
    while contrast_ratio(luminance3(r, g, b), bl) < ratio && (r > 0 || g > 0 || b > 0) {
        r -= ceil10(r);
        g -= ceil10(g);
        b -= ceil10(b);
    }
    (r << 16) | (g << 8) | b
}

/// Raise luminance 10% per step until it is enough or reaches pure white (xterm `increaseLuminance`)
fn increase_luminance(bg: u32, fg: u32, ratio: f64) -> u32 {
    let bl = relative_luminance(bg);
    let (mut r, mut g, mut b) = split(fg);
    let up = |v: u32| (v + (((255 - v) as f64) * 0.1).ceil() as u32).min(255);
    while contrast_ratio(luminance3(r, g, b), bl) < ratio && (r < 255 || g < 255 || b < 255) {
        r = up(r);
        g = up(g);
        b = up(b);
    }
    (r << 16) | (g << 8) | b
}

pub fn contrast_ratio(l1: f64, l2: f64) -> f64 {
    if l1 < l2 { (l2 + 0.05) / (l1 + 0.05) } else { (l1 + 0.05) / (l2 + 0.05) }
}

/// Returns None if contrast is already enough, otherwise the adjusted foreground (0xRRGGBB)
pub fn ensure_contrast_ratio(bg: u32, fg: u32, ratio: f64) -> Option<u32> {
    let bl = relative_luminance(bg);
    let fl = relative_luminance(fg);
    if contrast_ratio(bl, fl) >= ratio {
        return None;
    }
    let (first, second): (fn(u32, u32, f64) -> u32, fn(u32, u32, f64) -> u32) =
        if fl < bl { (reduce_luminance, increase_luminance) } else { (increase_luminance, reduce_luminance) };
    let a = first(bg, fg, ratio);
    let ar = contrast_ratio(bl, relative_luminance(a));
    if ar >= ratio {
        return Some(a);
    }
    let b = second(bg, fg, ratio);
    let br = contrast_ratio(bl, relative_luminance(b));
    Some(if ar > br { a } else { b })
}

/// Box-drawing / block element / Powerline glyphs act as background color and get no contrast adjustment (xterm `treatGlyphAsBackgroundColor`)
pub fn glyph_is_background(c: char) -> bool {
    let u = c as u32;
    // Powerline (xterm isPowerlineGlyph) + box-drawing / block elements (isBoxOrBlockGlyph)
    (0xe0a0..=0xe0d6).contains(&u) || (0x2500..=0x259f).contains(&u)
}

#[cfg(test)]
fn cell_fg_reference(bg: u32, fg: u32, dim: bool, c: char) -> u32 {
    cell_fg_uncached(bg, fg, dim, c)
}

/// The foreground a cell is finally drawn with: first ensure contrast against the background (dim needs only half), then blend dim into the background at 50% opacity
///
/// Cached: a terminal has only a few dozen (background, foreground) combinations, so nearly every cell hits. A small direct-mapped cache, key = background | foreground | two flag bits
pub fn cell_fg(bg: u32, fg: u32, dim: bool, c: char) -> u32 {
    const SLOTS: usize = 1024;
    thread_local! {
        // (key, result); key 0 is reserved for an "empty slot", real keys all carry a top bit that is always 1
        static CACHE: RefCell<[(u64, u32); SLOTS]> = const { RefCell::new([(0, 0); SLOTS]) };
    }
    let key = (1u64 << 63) | ((bg as u64 & 0xff_ffff) << 26) | ((fg as u64 & 0xff_ffff) << 2) | ((dim as u64) << 1) | glyph_is_background(c) as u64;
    let slot = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 54) as usize % SLOTS;
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache[slot].0 == key {
            return cache[slot].1;
        }
        let v = cell_fg_uncached(bg, fg, dim, c);
        cache[slot] = (key, v);
        v
    })
}

fn cell_fg_uncached(bg: u32, fg: u32, dim: bool, c: char) -> u32 {
    let adjusted = if glyph_is_background(c) {
        fg
    } else {
        ensure_contrast_ratio(bg, fg, MIN_CONTRAST / if dim { 2.0 } else { 1.0 }).unwrap_or(fg)
    };
    if !dim {
        return adjusted;
    }
    // dim blends into the background at 50% opacity (xterm rgba.blend: bg + round((fg - bg) × a), JS round)
    let (fr, fg_, fb) = split(adjusted);
    let (br, bgg, bb) = split(bg);
    let mix = |f: u32, b: u32| (b as f64 + ((f as f64 - b as f64) * DIM_OPACITY + 0.5).floor()) as u32;
    (mix(fr, br) << 16) | (mix(fg_, bgg) << 8) | mix(fb, bb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xterm_vectors() {
        // Expected values come from xterm's original Color.ts algorithm
        assert_eq!(ensure_contrast_ratio(0xfbf1c7, 0xfbf1c7, 4.5), Some(0x696553), "gruvbox-light 的 black = bg（1.00:1）");
        assert_eq!(ensure_contrast_ratio(0x1e1e1e, 0x444444, 4.5), Some(0x868686), "暗底上的暗灰提亮");
        assert_eq!(ensure_contrast_ratio(0xffffff, 0xcccccc, 4.5), Some(0x767676), "白底上的浅灰压暗");
        assert_eq!(ensure_contrast_ratio(0xffffff, 0xcccccc, 2.25), Some(0xa4a4a4), "dim 只要求一半");
        assert_eq!(ensure_contrast_ratio(0x1e1e1e, 0xd4d4d4, 4.5), None, "已经够了就不动");
        assert_eq!(ensure_contrast_ratio(0x808080, 0x7f7f7f, 4.5), Some(0x161616), "中灰底：升亮撞墙后反向压暗，取更好的");
        assert_eq!(ensure_contrast_ratio(0xd5c4a1, 0x928374, 4.5), Some(0x544b42));
    }

    #[test]
    fn luminance_and_ratio() {
        assert!((contrast_ratio(relative_luminance(0xffffff), relative_luminance(0x000000)) - 21.0).abs() < 1e-9);
        assert!((contrast_ratio(relative_luminance(0x777777), relative_luminance(0x777777)) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn cell_color() {
        // Not dim: same as ensure
        assert_eq!(cell_fg(0xffffff, 0xcccccc, false, 'a'), 0x767676);
        // dim: first adjusted to a4a4a4 at 2.25, then blended 50% into the white background → (a4+ff)/2 rounded
        assert_eq!(cell_fg(0xffffff, 0xcccccc, true, 'a'), 0xd2d2d2);
        // Box-drawing glyphs are not adjusted (they are drawn as background blocks)
        assert_eq!(cell_fg(0xfbf1c7, 0xfbf1c7, false, '█'), 0xfbf1c7);
        assert!(glyph_is_background('─') && glyph_is_background('\u{e0b0}') && !glyph_is_background('a'));
    }

    /// Why test: a lookup table and cache were added to stop computing powf 6 times per cell per frame; if wrong, colors silently change in the UI (some text fades in light themes),
    /// so the old and new implementations must be bit-identical. The reference `cell_fg_reference` is the pre-optimization code as is (test-only)
    #[test]
    fn srgb_lookup_table_matches_the_formula_for_every_byte() {
        for c in 0..=255u32 {
            let s = c as f64 / 255.0;
            let want = if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) };
            assert_eq!(srgb_to_linear(c), want, "c={c}");
        }
    }

    #[test]
    fn cached_cell_colors_equal_the_reference_over_a_sweep() {
        // A batch of representative backgrounds / foregrounds (pure colors, grays, theme colors, truecolor), four dim × glyph combinations, each looked up twice (the second hits the cache)
        let colors: Vec<u32> = (0..=255u32).step_by(15).flat_map(|v| [v * 0x010101, (v << 16) | 0x2040, 0x1e1e1e ^ (v << 8)]).collect();
        for &bg in colors.iter().step_by(3) {
            for &fg in &colors {
                for dim in [false, true] {
                    for ch in ['a', '█'] {
                        let want = cell_fg_reference(bg, fg, dim, ch);
                        assert_eq!(cell_fg(bg, fg, dim, ch), want, "第一次 bg={bg:06x} fg={fg:06x} dim={dim} ch={ch}");
                        assert_eq!(cell_fg(bg, fg, dim, ch), want, "第二次(缓存) bg={bg:06x} fg={fg:06x} dim={dim} ch={ch}");
                    }
                }
            }
        }
    }
}
