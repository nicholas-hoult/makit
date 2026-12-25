//! Geometry conversions for the terminal grid (#221): pixels ↔ rows/columns, wheel pixels → line count.
//!
//! Why test it separately: a size off by one row shows up as the bottom line of claude's full-screen UI being cropped, or the input box
//! running outside the window; a click conversion off by one cell makes the selection and the copied text differ by one character; a wrong wheel accumulation
//! makes slow trackpad swipes do nothing at all (increments smaller than one line get dropped).

/// How many columns / rows fit in the available area. Rounded down; at least 2 columns and 1 row (a PTY doesn't accept 0)
pub fn grid_size(width: f32, height: f32, cell_w: f32, line_h: f32) -> (u16, u16) {
    if cell_w <= 0.0 || line_h <= 0.0 {
        return (2, 1);
    }
    let cols = (width / cell_w).floor().max(2.0).min(u16::MAX as f32) as u16;
    let rows = (height / line_h).floor().max(1.0).min(u16::MAX as f32) as u16;
    (cols, rows)
}

/// Pixel coordinates relative to the terminal's top-left → (column, row), clamped to the grid
pub fn point_to_cell(x: f32, y: f32, cell_w: f32, line_h: f32, cols: u16, rows: u16) -> (usize, usize) {
    let cell = |v: f32, size: f32, n: u16| {
        if size <= 0.0 || v <= 0.0 {
            return 0;
        }
        ((v / size).floor() as usize).min(n.saturating_sub(1) as usize)
    };
    (cell(x, cell_w, cols), cell(y, line_h, rows))
}

/// Wheel: accumulate pixel deltas and scroll only once a full line is reached. Returns (lines to scroll, new remainder).
/// Positive = look up into history (same sign as GPUI's delta.y: swiping the finger down is positive)
pub fn wheel_lines(accum: f32, delta_px: f32, line_h: f32) -> (i32, f32) {
    if line_h <= 0.0 {
        return (0, 0.0);
    }
    let total = accum + delta_px;
    let lines = (total / line_h).trunc();
    (lines as i32, total - lines * line_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_size_floors_and_has_minimum() {
        assert_eq!(grid_size(805.0, 410.0, 8.0, 20.0), (100, 20));
        assert_eq!(grid_size(0.0, 0.0, 8.0, 20.0), (2, 1));
        assert_eq!(grid_size(800.0, 400.0, 0.0, 0.0), (2, 1), "字体还没量出来时不能除零");
    }

    #[test]
    fn point_to_cell_clamps() {
        assert_eq!(point_to_cell(17.0, 41.0, 8.0, 20.0, 100, 20), (2, 2));
        assert_eq!(point_to_cell(-5.0, -5.0, 8.0, 20.0, 100, 20), (0, 0));
        assert_eq!(point_to_cell(9999.0, 9999.0, 8.0, 20.0, 100, 20), (99, 19));
    }

    #[test]
    fn wheel_accumulates_sub_line_deltas() {
        let (n, acc) = wheel_lines(0.0, 7.0, 20.0);
        assert_eq!(n, 0);
        let (n, acc) = wheel_lines(acc, 7.0, 20.0);
        assert_eq!(n, 0);
        let (n, acc) = wheel_lines(acc, 7.0, 20.0);
        assert_eq!(n, 1);
        assert!((acc - 1.0).abs() < 1e-4);
        let (n, _) = wheel_lines(0.0, -45.0, 20.0);
        assert_eq!(n, -2);
    }
}
