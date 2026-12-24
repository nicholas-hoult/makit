//! Pure drag-and-drop logic: the four drop zones, the drop overlay, the tab insert line, and inserting dragged file paths.
//!
//! Ported from `computeDropZone` / `DropOverlay` in `WorkspaceView.tsx`, the insert line in `ContainerView.tsx`,
//! `src/paneDrop.ts` (whether to accept this drag), and `src/dropPaths.ts` (quoting paths). Test vectors come from
//! `scripts/test-pane-drop.ts` and `scripts/test-drop-paths.ts`.
//!
//! Why test this separately: a wrong drop zone = the drop splits to the other side; a wrong insert line = the drop lands elsewhere;
//! wrong path quoting = inserting something into the user's command line that the shell splits / expands (the #175 "overlay won't clear" bug is guarded here too).
//!
//! In GPUI the drag payload is a Rust type (`TabDrag` / `SessionDrag` / `ExternalPaths`), not a MIME string,
//! so paneDrop.ts's "MIME literal may appear only once" rule holds by construction; the "allowlist" semantics live on `DragKind`.
//! GPUI hands files dragged from Finder over as `PathBuf` directly, with no `text/uri-list` to parse, so `fileUrlToPath` /
//! `parseDroppedPaths` were not ported (no callers).

use super::model::{Dir, Side};

/// What is being dragged into a pane
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragKind {
    /// A tab in the workspace (reorder in the tab bar / move across panes / drag to an edge to split)
    Tab,
    /// A session row from the sidebar (drag to an edge to split)
    Session,
    /// Files dragged from Finder (insert paths, no split)
    Files,
    /// Anything else (selected text, links...)
    Other,
}

/// The pane drop overlay: drawn only for the two drags that split (allowlist; files insert text, so drawing "release to split" would be a lie, #175)
pub fn accepts_pane_drop(kind: DragKind) -> bool {
    matches!(kind, DragKind::Tab | DragKind::Session)
}

/// The tab bar's "insert here" line: only tab drags count (the tab bar's drop accepts only them)
pub fn is_tab_drag(kind: DragKind) -> bool {
    kind == DragKind::Tab
}

/// Which side of the pane the drop lands on: whichever edge is nearest. `(lx, ly)` is the mouse position relative to the pane's top-left.
/// Tie priority is left > right > top > bottom (same `if` order as the TS)
pub fn drop_zone(width: f32, height: f32, lx: f32, ly: f32) -> (Dir, Side) {
    let (fx, fy) = (lx / width, ly / height);
    let (dl, dr, dt, db) = (fx, 1.0 - fx, fy, 1.0 - fy);
    let min = dl.min(dr).min(dt).min(db);
    if min == dl {
        (Dir::V, Side::Before)
    } else if min == dr {
        (Dir::V, Side::After)
    } else if min == dt {
        (Dir::H, Side::Before)
    } else {
        (Dir::H, Side::After)
    }
}

/// Which half of the pane the drop overlay covers, as (x, y, w, h) fractions (0–1)
pub fn overlay_fraction(dir: Dir, side: Side) -> (f32, f32, f32, f32) {
    match (dir, side) {
        (Dir::V, Side::Before) => (0.0, 0.0, 0.5, 1.0),
        (Dir::V, Side::After) => (0.5, 0.0, 0.5, 1.0),
        (Dir::H, Side::Before) => (0.0, 0.0, 1.0, 0.5),
        (Dir::H, Side::After) => (0.0, 0.5, 1.0, 0.5),
    }
}

/// A tab dragged over tab `idx`: on its left half insert before it (idx), on its right half insert after it (idx + 1)
pub fn tab_insert_index(idx: usize, mouse_x: f32, tab_left: f32, tab_width: f32) -> usize {
    if mouse_x < tab_left + tab_width / 2.0 {
        idx
    } else {
        idx + 1
    }
}

/// Whether tab `idx` draws an insert line: (one before, one after).
/// Same as ContainerView: `dropIdx == idx` draws before it; inserting at the end (`dropIdx == len`) draws only after the last tab
pub fn insert_marker(drop_idx: Option<usize>, idx: usize, len: usize) -> (bool, bool) {
    match drop_idx {
        None => (false, false),
        Some(d) => (d == idx, d == idx + 1 && idx + 1 == len),
    }
}

/// Characters with special meaning in the shell (denylist: non-ASCII is ordinary in the shell, so Chinese paths shouldn't get quoted)
fn is_shell_special(c: char) -> bool {
    c.is_whitespace() || "|&;<>()$`\\\"'*?[]{}~!#".contains(c)
}

/// Quote a path by POSIX rules. Inside a single-quoted string the only thing to handle is the single quote itself
pub fn quote_for_shell(path: &str) -> String {
    if !path.chars().any(is_shell_special) {
        return path.to_string();
    }
    format!("'{}'", path.replace('\'', "'\\''"))
}

/// Build the text to write to the PTY: quote each path on its own, separate with spaces, add one trailing space (Terminal.app / iTerm2 convention).
/// An empty list returns an empty string, which the caller uses to tell "this drag has nothing to insert"
pub fn format_paths_for_terminal(paths: &[String]) -> String {
    if paths.is_empty() {
        return String::new();
    }
    let mut s = paths.iter().map(|p| quote_for_shell(p)).collect::<Vec<_>>().join(" ");
    s.push(' ');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- Accept or not (test-pane-drop.ts) ----
    #[test]
    fn only_tab_and_session_drags_show_the_pane_overlay() {
        assert!(accepts_pane_drop(DragKind::Tab), "标签拖拽被 pane 接受（拖到边缘分屏）");
        assert!(accepts_pane_drop(DragKind::Session), "会话拖拽被 pane 接受");
        assert!(!accepts_pane_drop(DragKind::Files), "Finder 拖文件不画浮层（#175）");
        assert!(!accepts_pane_drop(DragKind::Other), "拖文本 / 链接不画浮层");
    }

    #[test]
    fn only_tab_drags_show_the_insert_line() {
        assert!(is_tab_drag(DragKind::Tab));
        assert!(!is_tab_drag(DragKind::Session), "会话拖拽不画标签插入线（标签条不处理它）");
        assert!(!is_tab_drag(DragKind::Files));
    }

    // ---- Four zones (computeDropZone) ----
    #[test]
    fn drop_zone_picks_the_nearest_edge() {
        assert_eq!(drop_zone(100.0, 100.0, 5.0, 50.0), (Dir::V, Side::Before), "靠左 → 左右分、新的在左");
        assert_eq!(drop_zone(100.0, 100.0, 95.0, 50.0), (Dir::V, Side::After), "靠右");
        assert_eq!(drop_zone(100.0, 100.0, 50.0, 5.0), (Dir::H, Side::Before), "靠上");
        assert_eq!(drop_zone(100.0, 100.0, 50.0, 95.0), (Dir::H, Side::After), "靠下");
        // By fraction, not pixels: at width 400 height 100, x=40 (10%) is closer to an edge than y=20 (20%)
        assert_eq!(drop_zone(400.0, 100.0, 40.0, 20.0), (Dir::V, Side::Before));
        // Dead center is equidistant from all four edges: left wins
        assert_eq!(drop_zone(100.0, 100.0, 50.0, 50.0), (Dir::V, Side::Before));
    }

    #[test]
    fn overlay_covers_the_half_that_will_be_the_new_pane() {
        assert_eq!(overlay_fraction(Dir::V, Side::Before), (0.0, 0.0, 0.5, 1.0));
        assert_eq!(overlay_fraction(Dir::V, Side::After), (0.5, 0.0, 0.5, 1.0));
        assert_eq!(overlay_fraction(Dir::H, Side::Before), (0.0, 0.0, 1.0, 0.5));
        assert_eq!(overlay_fraction(Dir::H, Side::After), (0.0, 0.5, 1.0, 0.5));
    }

    // ---- Tab insert line (ContainerView onDragOver + className) ----
    #[test]
    fn tab_insert_index_by_half() {
        assert_eq!(tab_insert_index(2, 110.0, 100.0, 40.0), 2, "左半边 → 插到它前面");
        assert_eq!(tab_insert_index(2, 125.0, 100.0, 40.0), 3, "右半边 → 插到它后面");
        assert_eq!(tab_insert_index(0, 120.0, 100.0, 40.0), 1, "正中间算右半边（TS 用的是 <）");
    }

    #[test]
    fn insert_marker_draws_one_line_only() {
        assert_eq!(insert_marker(None, 0, 3), (false, false));
        assert_eq!(insert_marker(Some(1), 1, 3), (true, false), "插到第 1 个前面");
        assert_eq!(insert_marker(Some(1), 0, 3), (false, false), "idx+1 的线不画在前一个后面（避免同一位置两根线）");
        assert_eq!(insert_marker(Some(3), 2, 3), (false, true), "插到末尾：画在最后一个后面");
        assert_eq!(insert_marker(Some(3), 1, 3), (false, false));
    }

    // ---- Quoting (test-drop-paths.ts) ----
    #[test]
    fn quote_for_shell_vectors() {
        assert_eq!(quote_for_shell("/Users/me/a.txt"), "/Users/me/a.txt", "普通路径不加引号");
        assert_eq!(quote_for_shell("/Users/me/My File.txt"), "'/Users/me/My File.txt'", "带空格必须加引号");
        assert_eq!(quote_for_shell("/Users/me/文档.txt"), "/Users/me/文档.txt", "中文路径不加引号");
        assert_eq!(quote_for_shell("/Users/me/it's.txt"), "'/Users/me/it'\\''s.txt'", "单引号用 '\\'' 拼接");
        assert_eq!(quote_for_shell("/Users/me/a$b"), "'/Users/me/a$b'", "$ 要加引号");
        assert_eq!(quote_for_shell("/Users/me/a&b"), "'/Users/me/a&b'", "& 要加引号");
        assert_eq!(quote_for_shell("/Users/me/a!b"), "'/Users/me/a!b'", "! 要加引号（历史展开）");
        assert_eq!(quote_for_shell("/Users/me/a*b"), "'/Users/me/a*b'", "* 要加引号（glob）");
        assert_eq!(quote_for_shell("/Users/me/a-b_c.1,2@3=4"), "/Users/me/a-b_c.1,2@3=4", "常见字符不必加引号");
    }

    #[test]
    fn format_paths_vectors() {
        let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(format_paths_for_terminal(&v(&["/a.txt"])), "/a.txt ", "单个文件，带尾随空格");
        assert_eq!(format_paths_for_terminal(&v(&["/a.txt", "/b.txt"])), "/a.txt /b.txt ", "多个文件用空格分隔");
        assert_eq!(format_paths_for_terminal(&v(&["/a b.txt", "/c.txt"])), "'/a b.txt' /c.txt ", "各自判断引号");
        assert_eq!(format_paths_for_terminal(&[]), "", "空数组 → 空串");
    }
}
