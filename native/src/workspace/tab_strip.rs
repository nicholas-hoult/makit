//! Which of a pane's tabs are drawn on its strip, and where a dragged tab lands among them (#366 §9.2 rule 4).
//!
//! A stopped tab (#287) holds no process: it only keeps the session's place so it can be resumed. A pane that has collected
//! dozens of them reads as a wall of names, so a stopped tab is tucked away behind a 「已停止 N」 (stopped N) chip at the end of the strip,
//! unless it is the active tab (the user is looking at it) or pinned (the user asked for it to stay in front). It is still one click
//! away: the chip's menu, the sidebar row, and ⌘K all switch to it, and switching makes it the active tab, which puts it back on the strip.
//!
//! Why test it separately: drops are computed in the pane's full tab list while the user only sees the shown subset. If the two are
//! mixed up the insert line is drawn in the wrong gap, or a tab dropped "after the last one" lands behind a hidden tab somewhere else.

use super::model::PaneTab;

/// (shown, tucked): indices into `tabs`, each in the pane's order
pub fn strip_tabs(tabs: &[PaneTab], active_id: &str) -> (Vec<usize>, Vec<usize>) {
    let mut shown = Vec::new();
    let mut tucked = Vec::new();
    for (i, t) in tabs.iter().enumerate() {
        if !t.stopped || t.pinned || t.id == active_id {
            shown.push(i);
        } else {
            tucked.push(i);
        }
    }
    (shown, tucked)
}

/// Where a tab dropped on the `pos`-th shown tab goes, as an index into the full list. The left half inserts before that tab;
/// the right half inserts before the **next shown** tab (or at the end), never between it and a tucked tab the user cannot see
pub fn drop_index(shown: &[usize], pos: usize, right_half: bool, len: usize) -> usize {
    if !right_half {
        return shown[pos];
    }
    shown.get(pos + 1).copied().unwrap_or(len)
}

/// Whether the `pos`-th shown tab draws an insert line (before, after). "After" is drawn only on the last shown tab for a drop at the end
pub fn drop_marker(drop: Option<usize>, shown: &[usize], pos: usize, len: usize) -> (bool, bool) {
    match drop {
        None => (false, false),
        Some(d) => (d == shown[pos], d == len && pos + 1 == shown.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::model::TabKind;

    fn tab(id: &str, stopped: bool, pinned: bool) -> PaneTab {
        PaneTab {
            id: id.into(),
            kind: TabKind::Resume,
            cwd: "/tmp".into(),
            init_command: None,
            session_id: None,
            session_short_id: None,
            label: String::new(),
            stopped,
            pinned,
        }
    }

    #[test]
    fn stopped_tabs_are_tucked_unless_active_or_pinned() {
        let tabs = vec![tab("a", false, false), tab("b", true, false), tab("c", true, true), tab("d", true, false), tab("e", false, false)];
        let (shown, tucked) = strip_tabs(&tabs, "d");
        assert_eq!(shown, vec![0, 2, 3, 4], "running ones, the pinned stopped one and the active stopped one stay");
        assert_eq!(tucked, vec![1], "only the stopped tab nobody is looking at is tucked");
    }

    #[test]
    fn nothing_is_lost() {
        let tabs: Vec<PaneTab> = (0..40).map(|i| tab(&format!("t{i}"), i % 3 == 0, i == 9)).collect();
        let (shown, tucked) = strip_tabs(&tabs, "t3");
        let mut all: Vec<usize> = shown.iter().chain(tucked.iter()).copied().collect();
        all.sort();
        assert_eq!(all, (0..40).collect::<Vec<_>>(), "every tab is either shown or in the chip's menu, exactly once");
    }

    #[test]
    fn a_pane_without_stopped_tabs_is_unchanged() {
        let tabs = vec![tab("a", false, false), tab("b", false, true)];
        assert_eq!(strip_tabs(&tabs, "a"), (vec![0, 1], vec![]));
    }

    #[test]
    fn dropping_right_of_a_tab_skips_the_hidden_tab_after_it() {
        // full list: 0 shown, 1 tucked, 2 shown; the user drops on the right half of the first shown tab
        let shown = vec![0, 2];
        assert_eq!(drop_index(&shown, 0, false, 3), 0, "left half: before it");
        assert_eq!(drop_index(&shown, 0, true, 3), 2, "right half: before the next tab the user can see, not between it and the hidden one");
        assert_eq!(drop_index(&shown, 1, true, 3), 3, "right half of the last shown tab: the end");
    }

    #[test]
    fn exactly_one_insert_line_is_drawn_for_each_drop() {
        let shown = vec![0, 2, 3];
        let len = 5; // 1 and 4 are tucked
        for d in [0usize, 2, 3, 5] {
            let lines: usize = (0..shown.len())
                .map(|p| {
                    let (b, a) = drop_marker(Some(d), &shown, p, len);
                    b as usize + a as usize
                })
                .sum();
            assert_eq!(lines, 1, "drop at {d}: one line, in the gap the user aimed at");
        }
        assert_eq!(drop_marker(Some(5), &shown, 2, len), (false, true), "a drop at the end is drawn after the last shown tab");
        assert_eq!(drop_marker(None, &shown, 0, len), (false, false));
    }
}
