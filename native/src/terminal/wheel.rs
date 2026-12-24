//! Wheel conversion, following the native reference terminal (#189, TS version `src/terminalWheel.ts`).
//!
//! Three things copied:
//! 1. "Harder means faster" comes from macOS itself -- the deltas the system sends are already accelerated by hand speed, so the terminal adds no nonlinear acceleration;
//! 2. Precise scrolling (trackpad, including the momentum phase) deltas × 2 -- what the reference terminal does in `SurfaceView_AppKit.swift`;
//! 3. Pixels -> rows: accumulate until a full row before scrolling, truncate, carry the remainder to next time (same algorithm as scrollCallback in the reference terminal's `Surface.zig`);
//!    dropping the old remainder when the direction flips is makit's own addition (the reference terminal keeps it, so reverse scrolling cancels pending).
//! Discrete wheel (mouse, notch by notch) scrolls 3 rows per notch, same as the reference terminal's `discrete:3` (also the xterm default).
//!
//! Device detection: in a WebView a single event can't tell "trackpad exactly 40px" from "mouse 1 notch", so the TS version relied on `WheelClassifier`
//! guessing from event stream context; natively NSEvent carries `hasPreciseScrollingDeltas` and GPUI already splits it into
//! `ScrollDelta::Pixels` (precise) and `ScrollDelta::Lines` (discrete), so no guessing -- which is why the classifier wasn't ported.
//!
//! Sign: positive here = look up into history (same sign as GPUI's `delta.y`: finger sliding down is positive),
//! same sign as alacritty's `Scroll::Delta`, so the result can be fed in directly.
//!
//! Why test it separately: moving one row at a time on a slow push, never dropping or adding rows, depends entirely on these edge cases; mistakes are felt immediately,
//! but can't be asserted in the UI.

/// Fixed boost for precise scrolling (same as the reference terminal)
pub const PRECISE_BOOST: f32 = 2.0;
/// Rows per notch for the discrete wheel (same as the reference terminal's `discrete:3`, xterm default)
pub const DISCRETE_LINES: f32 = 3.0;

/// The reference terminal's precise scroll conversion. `speed` is an extra scroll speed multiplier (default 1), reserved for a future setting.
/// Returns (rows to scroll this time, remainder pixels carried to next time).
pub fn precise_pixels_to_rows(pending: f32, delta_px: f32, cell_h: f32, speed: f32) -> (i32, f32) {
    if cell_h <= 0.0 {
        return (0, 0.0);
    }
    let px = delta_px * PRECISE_BOOST * speed;
    // Drop the old remainder when the direction flips (makit-specific, not taken from the reference terminal)
    let carried = if pending != 0.0 && pending.signum() != px.signum() { 0.0 } else { pending };
    let total = carried + px;
    let rows = (total / cell_h).trunc();
    (rows as i32, total - rows * cell_h)
}

/// Discrete wheel: `lines` is the notch count from NSEvent (the system may accelerate it into fractions / several notches); × 3, then accumulate and truncate the same way
pub fn discrete_lines_to_rows(pending: f32, lines: f32) -> (i32, f32) {
    let v = lines * DISCRETE_LINES;
    let carried = if pending != 0.0 && pending.signum() != v.signum() { 0.0 } else { pending };
    let total = carried + v;
    let rows = total.trunc();
    (rows as i32, total - rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: f32 = 17.0;

    fn r(p: f32, d: f32) -> (i32, f32) {
        precise_pixels_to_rows(p, d, H, 1.0)
    }
    fn near(a: (i32, f32), b: (i32, f32)) -> bool {
        a.0 == b.0 && (a.1 - b.1).abs() < 1e-4
    }

    // Vectors copied from scripts/test-terminal-wheel.ts (row height 17, boost 2×, speed 1)
    #[test]
    fn precise_reference_vectors() {
        assert!(near(r(0.0, 5.0), (0, 10.0)), "不满一行：不滚，全留作余数");
        assert!(near(r(10.0, 5.0), (1, 3.0)), "余数累积到满一行才滚");
        assert!(near(r(0.0, 40.0), (4, 12.0)), "一次多行：截断取整，余数保留");
        assert!(near(r(0.0, -40.0), (-4, -12.0)), "反方向对称");
        assert!(near(r(12.0, -5.0), (0, -10.0)), "方向反转：丢掉旧余数");
        assert_eq!(r(0.0, 840.0).0, 98, "840px 快划 = 98 行");
        assert!(near(precise_pixels_to_rows(0.0, 34.0, H, 0.5), (2, 0.0)), "speed 0.5 抵消 boost = 1:1");
        assert!(near(precise_pixels_to_rows(0.0, 40.0, 0.0, 1.0), (0, 0.0)), "行高未知（0）：不滚");
    }

    #[test]
    fn discrete_three_lines_per_notch() {
        assert!(near(discrete_lines_to_rows(0.0, 1.0), (3, 0.0)), "一格 3 行");
        assert!(near(discrete_lines_to_rows(0.0, -2.0), (-6, 0.0)), "反向两格");
        let (n, p) = discrete_lines_to_rows(0.0, 0.1);
        assert_eq!(n, 0, "系统给的零点几格先攒着");
        let (n, _) = discrete_lines_to_rows(p, 0.3);
        assert_eq!(n, 1, "攒满一行再滚");
        assert!(near(discrete_lines_to_rows(0.9, -1.0), (-3, 0.0)), "反向丢掉旧余数");
    }
}
