//! Pure logic for dragging a divider (`SplitResizer` in `WorkspaceView.tsx`) + the "divider is being dragged" marker for terminals to read.
//!
//! Why test it separately: a wrong ratio = the line doesn't follow the mouse or jumps while dragging; a wrong hit area = the divider can't be grabbed or covers the tab strip.

use super::model::{Dir, Rect};

/// Hit-area thickness: the divider itself is 0 wide (RESIZER_PX = 0), so a 10px grab box straddles the boundary
pub const HIT_PX: f64 = 10.0;
pub const MIN_RATIO: f64 = 0.1;
pub const MAX_RATIO: f64 = 0.9;

/// New ratio while dragging: start ratio + displacement / (outer size - 6), clamped to 0.1–0.9.
/// The `- 6` is carried over from the TS version (left over from when the divider was 6px wide; keeps the same feel)
pub fn drag_ratio(start_ratio: f64, start_pos: f64, cur_pos: f64, outer_size: f64) -> f64 {
    let total = (outer_size - 6.0).max(1.0);
    (start_ratio + (cur_pos - start_pos) / total).clamp(MIN_RATIO, MAX_RATIO)
}

/// The divider's grab box (workspace coordinates): for a left/right split a 10px-wide vertical strip, for a top/bottom split a 10px-tall horizontal strip, both centered on the boundary
pub fn hit_rect(dir: Dir, line: Rect) -> Rect {
    match dir {
        Dir::V => Rect { x: line.x - HIT_PX / 2.0, y: line.y, width: HIT_PX, height: line.height },
        Dir::H => Rect { x: line.x, y: line.y - HIT_PX / 2.0, width: line.width, height: HIT_PX },
    }
}

/// "A divider is being dragged" (#203 rows and columns separated). Set to true while dragging; set to false on release, followed by `cx.refresh_windows()`.
///
/// **Interface intended for the terminal package**: when the terminal computes its new rows/cols in prepaint, it is meant to read `cx.try_global::<PaneResizing>()`:
/// while true, rows follow immediately and columns follow at a 33ms cadence (`planResize` + `createColsFollower` from `resizePlan.ts`);
/// on the frame it turns false (release), the deferred column count is applied immediately (= the TS `flushResize`). Currently only the workspace sets this global; no terminal code reads it yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaneResizing(pub bool);
impl gpui::Global for PaneResizing {}

#[cfg(test)]
mod tests {
    /// Split drag feedback (#348, #349): the accent line must fit inside the gap between the cards (a wider one would paint over the
    /// terminals), stay thin enough to look like a line, and the wash over the two sides faint (above ~10% it changes how text reads).
    #[test]
    fn split_line_fits_the_gap_and_the_wash_is_faint() {
        use crate::workspace::{PANE_GAP, SPLIT_LINE_OPACITY, SPLIT_LINE_W, SPLIT_TINT};
        assert!(SPLIT_LINE_W >= 1.5 && SPLIT_LINE_W < PANE_GAP);
        assert!(SPLIT_LINE_OPACITY > 0.5 && SPLIT_LINE_OPACITY <= 1.0);
        assert!(SPLIT_TINT > 0.0 && SPLIT_TINT <= 0.1);
    }


    use super::*;

    #[test]
    fn ratio_follows_the_mouse_and_clamps() {
        // outer 1006px → 1000px effective; moving right by 100px = +0.1
        assert!((drag_ratio(0.5, 300.0, 400.0, 1006.0) - 0.6).abs() < 1e-9);
        assert!((drag_ratio(0.5, 300.0, 200.0, 1006.0) - 0.4).abs() < 1e-9);
        assert_eq!(drag_ratio(0.5, 0.0, 5000.0, 1006.0), 0.9, "上限 0.9");
        assert_eq!(drag_ratio(0.5, 5000.0, 0.0, 1006.0), 0.1, "下限 0.1");
        assert_eq!(drag_ratio(0.5, 10.0, 10.0, 1006.0), 0.5, "没动就不变");
    }

    #[test]
    fn tiny_outer_size_does_not_divide_by_zero() {
        let r = drag_ratio(0.5, 0.0, 3.0, 4.0);
        assert!(r.is_finite() && (MIN_RATIO..=MAX_RATIO).contains(&r));
    }

    #[test]
    fn hit_rect_straddles_the_boundary() {
        let v = hit_rect(Dir::V, Rect { x: 500.0, y: 0.0, width: 0.0, height: 800.0 });
        assert_eq!(v, Rect { x: 495.0, y: 0.0, width: 10.0, height: 800.0 });
        let h = hit_rect(Dir::H, Rect { x: 0.0, y: 300.0, width: 600.0, height: 0.0 });
        assert_eq!(h, Rect { x: 0.0, y: 295.0, width: 600.0, height: 10.0 });
    }
}
