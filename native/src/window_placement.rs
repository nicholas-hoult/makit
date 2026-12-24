//! Window placement (#256 A7): the first size never exceeds the screen, the last position and size are remembered, and restore corrects against the **current** displays.
//!
//! Why test it separately: if this is wrong, the user sees the window half off screen, can't find it after unplugging an external display, or gets a window bigger than a small screen --
//! and all of this happens "on first launch / after changing displays", which manual regression rarely covers. So the pure geometry lives here; the GPUI wiring is in `app.rs`.
//! `MAKIT_DISPLAY=1280x800` overrides the display list in dev (see `parse_displays`), without actually swapping screens or pulling cables.

use crate::persist::state::SavedWindow;

/// Default window size (the cap on big screens) and minimum size
pub const DEFAULT_W: f32 = 1400.0;
pub const DEFAULT_H: f32 = 900.0;
pub const MIN_W: f32 = 900.0;
pub const MIN_H: f32 = 560.0;
/// Default size as a fraction of the screen (GPUI reports the full screen without subtracting the menu bar and Dock, so leave a margin)
const W_RATIO: f32 = 0.92;
const H_RATIO: f32 = 0.88;
/// Minimum distance from the window's top edge to the display's top edge (menu bar)
const MENU_BAR: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub rect: Rect,
    pub maximized: bool,
}

/// Size when nothing was saved: 1400×900, shrunk to 92% × 88% of the screen on small screens; never below the minimum (unless the screen itself is smaller)
pub fn default_size(display: Rect) -> (f32, f32) {
    // Size from the ratios, capped at 1400×900; not below the minimum when the screen fits it; and never beyond the screen (leaving the menu bar at the top)
    let usable_h = (display.h - MENU_BAR).max(1.0);
    let w = (display.w * W_RATIO).min(DEFAULT_W).max(MIN_W.min(display.w)).min(display.w);
    let h = (display.h * H_RATIO).min(DEFAULT_H).max(MIN_H.min(usable_h)).min(usable_h);
    (w, h)
}

/// Center a `w`×`h` window in the display's usable area (leaving the menu bar at the top)
fn centered_in(display: Rect, w: f32, h: f32) -> Rect {
    Rect { x: display.x + (display.w - w) / 2.0, y: display.y + MENU_BAR + (display.h - MENU_BAR - h) / 2.0, w, h }
}

/// Correct the saved window against the current displays. `displays[0]` is the primary screen
pub fn fit_window(saved: Option<&SavedWindow>, displays: &[Rect]) -> Placement {
    let primary = displays.first().copied().unwrap_or(Rect { x: 0.0, y: 0.0, w: 1440.0, h: 900.0 });
    // Saved values aren't trusted: any non-finite value, or a non-positive width / height -> treat as never saved
    let valid = saved.filter(|s| [s.x, s.y, s.w, s.h].iter().all(|v| v.is_finite()) && s.w > 0.0 && s.h > 0.0);
    let Some(s) = valid else {
        let (w, h) = default_size(primary);
        return Placement { rect: centered_in(primary, w, h), maximized: false };
    };
    // Which screen the window center lands on; none (external display unplugged) -> move to the primary screen, centered
    let (cx, cy) = (s.x + s.w / 2.0, s.y + s.h / 2.0);
    let found = displays.iter().find(|d| d.contains(cx, cy)).copied();
    let disp = found.unwrap_or(primary);
    let usable_h = (disp.h - MENU_BAR).max(1.0);
    let w = s.w.max(MIN_W.min(disp.w)).min(disp.w);
    let h = s.h.max(MIN_H.min(usable_h)).min(usable_h);
    let rect = if found.is_some() {
        // Pull the position back on screen (negative coordinates are valid: an external display left of the primary)
        Rect { x: s.x.clamp(disp.x, disp.x + disp.w - w), y: s.y.clamp(disp.y + MENU_BAR, disp.y + disp.h - h), w, h }
    } else {
        centered_in(disp, w, h)
    };
    Placement { rect, maximized: s.maximized }
}

/// Value of `MAKIT_DISPLAY`: `1280x800` or `1280x800,1920x1080@-1920,0` (`@x,y` is the global position of that screen's top-left corner). Returns None if unparseable
pub fn parse_displays(value: &str) -> Option<Vec<Rect>> {
    let parts: Vec<String> = value.split(',').map(|s| s.trim().to_ascii_lowercase()).collect();
    let size = |s: &str| -> Option<(f32, f32)> {
        let (w, h) = s.split_once('x')?;
        let (w, h) = (w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?);
        (w > 0.0 && h > 0.0).then_some((w, h))
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        // `WxH@x,y`: the comma in the coordinates was split above, so a part with @ takes the next part as y
        if let Some((sz, x)) = parts[i].split_once('@') {
            let (w, h) = size(sz)?;
            let x = x.trim().parse::<f32>().ok()?;
            let y = parts.get(i + 1)?.parse::<f32>().ok()?;
            out.push(Rect { x, y, w, h });
            i += 2;
        } else {
            let (w, h) = size(&parts[i])?;
            out.push(Rect { x: 0.0, y: 0.0, w, h });
            i += 1;
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    fn saved(x: f32, y: f32, w: f32, h: f32, maximized: bool) -> SavedWindow {
        SavedWindow { x, y, w, h, maximized }
    }
    fn inside(r: &Rect, screen: &Rect) -> bool {
        r.x >= screen.x && r.y >= screen.y + MENU_BAR - 0.01 && r.x + r.w <= screen.x + screen.w + 0.01 && r.y + r.h <= screen.y + screen.h + 0.01
    }
    const BIG: Rect = Rect { x: 0.0, y: 0.0, w: 2560.0, h: 1440.0 };
    const SMALL: Rect = Rect { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };

    // ---- Default size ----

    /// Why test: if the window is bigger than a small screen, the user can't reach the input box at the bottom or anything beyond the title bar
    #[test]
    fn default_size_shrinks_on_small_screens_and_caps_on_big_ones() {
        assert_eq!(default_size(BIG), (DEFAULT_W, DEFAULT_H), "大屏仍是 1400×900");
        let (w, h) = default_size(SMALL);
        assert!((w - 1280.0 * 0.92).abs() < 0.5 && (h - 800.0 * 0.88).abs() < 0.5, "小屏按比例：{w}×{h}");
        assert!(w <= SMALL.w && h <= SMALL.h);
    }

    #[test]
    fn default_size_never_exceeds_a_tiny_screen_even_below_the_minimum() {
        let tiny = d(0.0, 0.0, 800.0, 500.0);
        let (w, h) = default_size(tiny);
        assert!(w <= 800.0 && h <= 500.0, "屏幕比最小尺寸还小：宁可小于最小尺寸也不超出屏幕：{w}×{h}");
        let mid = d(0.0, 0.0, 1024.0, 640.0);
        let (w, h) = default_size(mid);
        assert!(w >= MIN_W && h >= MIN_H, "够放最小尺寸时不低于它：{w}×{h}");
    }

    // ---- fit_window ----

    #[test]
    fn nothing_saved_on_a_small_screen_gives_a_shrunk_centered_window() {
        let p = fit_window(None, &[SMALL]);
        assert!(inside(&p.rect, &SMALL), "{p:?}");
        assert!(!p.maximized);
        let (w, h) = default_size(SMALL);
        assert!((p.rect.w - w).abs() < 0.5 && (p.rect.h - h).abs() < 0.5);
        assert!((p.rect.x - (SMALL.w - p.rect.w) / 2.0).abs() < 0.5, "水平居中");
    }

    #[test]
    fn nothing_saved_on_a_big_screen_is_the_default_size() {
        let p = fit_window(None, &[BIG]);
        assert_eq!((p.rect.w, p.rect.h), (DEFAULT_W, DEFAULT_H));
        assert!(inside(&p.rect, &BIG));
    }

    /// Why test: after unplugging an external display the saved position is on a screen that no longer exists, so the window opens off screen and the user can't find it
    #[test]
    fn saved_on_a_disconnected_display_moves_to_the_primary() {
        let s = saved(3000.0, 200.0, 1200.0, 800.0, false); // Was on an external display to the right
        let p = fit_window(Some(&s), &[BIG]);
        assert!(inside(&p.rect, &BIG), "{p:?}");
        assert_eq!((p.rect.w, p.rect.h), (1200.0, 800.0), "尺寸保留");
    }

    #[test]
    fn saved_larger_than_the_display_is_clamped_inside() {
        let s = saved(0.0, 0.0, 1400.0, 900.0, false);
        let p = fit_window(Some(&s), &[SMALL]);
        assert!(inside(&p.rect, &SMALL), "{p:?}");
        assert!(p.rect.w <= SMALL.w && p.rect.h <= SMALL.h);
    }

    #[test]
    fn saved_with_only_a_corner_on_screen_is_pulled_back() {
        let s = saved(1000.0, 700.0, 1200.0, 800.0, false); // Mostly off the bottom-right of the screen
        let p = fit_window(Some(&s), &[BIG]);
        assert!(inside(&p.rect, &BIG), "{p:?}");
        let s2 = saved(-900.0, -300.0, 1200.0, 800.0, false); // Top-left out of bounds, center off screen
        let p2 = fit_window(Some(&s2), &[BIG]);
        assert!(inside(&p2.rect, &BIG), "{p2:?}");
    }

    /// Why test: an external display left of the primary has negative coordinates. Treating them as "out of bounds" and pulling back would move the window to the primary on every launch
    #[test]
    fn negative_coordinates_on_a_left_display_are_valid() {
        let left = d(-1920.0, 0.0, 1920.0, 1080.0);
        let s = saved(-1700.0, 100.0, 1200.0, 800.0, false);
        let p = fit_window(Some(&s), &[BIG, left]);
        assert_eq!((p.rect.x, p.rect.y, p.rect.w, p.rect.h), (-1700.0, 100.0, 1200.0, 800.0), "原样保留在左边那块屏上");
    }

    #[test]
    fn window_on_the_second_display_stays_there() {
        let right = d(2560.0, 0.0, 1920.0, 1080.0);
        let s = saved(2700.0, 120.0, 1000.0, 700.0, false);
        let p = fit_window(Some(&s), &[BIG, right]);
        assert_eq!((p.rect.x, p.rect.y), (2700.0, 120.0));
        assert!(inside(&p.rect, &right));
    }

    #[test]
    fn maximized_flag_and_restore_size_are_kept() {
        let s = saved(100.0, 80.0, 1100.0, 700.0, true);
        let p = fit_window(Some(&s), &[BIG]);
        assert!(p.maximized, "最大化保留");
        assert_eq!((p.rect.w, p.rect.h), (1100.0, 700.0), "rect 是还原大小");
    }

    #[test]
    fn zero_or_garbage_sizes_fall_back_to_the_default() {
        for s in [saved(0.0, 0.0, 0.0, 0.0, false), saved(10.0, 10.0, -5.0, 300.0, false), saved(f32::NAN, 0.0, 800.0, 600.0, false), saved(0.0, 0.0, f32::INFINITY, 600.0, false)] {
            let p = fit_window(Some(&s), &[BIG]);
            assert_eq!((p.rect.w, p.rect.h), (DEFAULT_W, DEFAULT_H), "{s:?} → {p:?}");
            assert!(inside(&p.rect, &BIG));
        }
    }

    #[test]
    fn tiny_saved_size_is_raised_to_the_minimum() {
        let s = saved(100.0, 100.0, 300.0, 200.0, false);
        let p = fit_window(Some(&s), &[BIG]);
        assert_eq!((p.rect.w, p.rect.h), (MIN_W, MIN_H));
    }

    #[test]
    fn no_displays_at_all_still_returns_something_sane() {
        let p = fit_window(None, &[]);
        assert!(p.rect.w > 0.0 && p.rect.h > 0.0);
    }

    // ---- MAKIT_DISPLAY ----

    #[test]
    fn display_override_parsing() {
        assert_eq!(parse_displays("1280x800"), Some(vec![d(0.0, 0.0, 1280.0, 800.0)]));
        assert_eq!(parse_displays("1280x800,1920x1080@-1920,0"), Some(vec![d(0.0, 0.0, 1280.0, 800.0), d(-1920.0, 0.0, 1920.0, 1080.0)]));
        assert_eq!(parse_displays(" 1280X800 "), Some(vec![d(0.0, 0.0, 1280.0, 800.0)]), "忽略空白和大小写");
        for bad in ["", "乱写", "1280", "0x800", "1280x-5", "1280x800@1"] {
            assert_eq!(parse_displays(bad), None, "{bad:?}");
        }
    }
}
