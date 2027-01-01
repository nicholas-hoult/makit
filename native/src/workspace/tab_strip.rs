//! Which of a pane's tabs are drawn on its strip, and where a dragged tab lands among them (#366 §9.2 rule 4).
//!
//! A stopped tab (#287) holds no process: it only keeps the session's place so it can be resumed. A pane that has collected
//! dozens of them reads as a wall of names, so a stopped tab is tucked away behind a 「已停止 N」 (stopped N) chip at the end of the strip,
//! unless it is the active tab (the user is looking at it) or pinned (the user asked for it to stay in front). It is still one click
//! away: the chip's menu, the sidebar row, and ⌘K all switch to it, and switching makes it the active tab, which puts it back on the strip.
//!
//! The strip then holds only the pane's working set (#366 §9.2 rules 1–3): as many tabs as its width fits, chosen as the active tab,
//! every pinned tab and every tab waiting on the user (these three are never hidden, even past the width), then the most recently
//! used ones. The rest sit behind the same chip (「⋯ N」), processes untouched. The strip keeps the pane's own order, so the tabs the
//! user sees never reshuffle by recency; only which ones are drawn changes, and it is always the least recently used that steps off.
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

/// How many tabs fit in `avail_px` of strip at `slot_px` each; never fewer than one
pub fn capacity(avail_px: f32, slot_px: f32) -> usize {
    if slot_px <= 0.0 || !avail_px.is_finite() {
        return usize::MAX;
    }
    ((avail_px / slot_px).floor().max(0.0) as usize).max(1)
}

/// (shown, tucked) for a strip with room for `capacity` tabs. `history` is the pane's activation history (most recent last);
/// `needs_you` says whether a tab's session is waiting on the user
pub fn working_set(tabs: &[PaneTab], active_id: &str, history: &[String], needs_you: &dyn Fn(&PaneTab) -> bool, capacity: usize) -> (Vec<usize>, Vec<usize>) {
    let (eligible, mut tucked) = strip_tabs(tabs, active_id);
    let (must, mut rest): (Vec<usize>, Vec<usize>) = eligible.into_iter().partition(|&i| {
        let t = &tabs[i];
        t.id == active_id || t.pinned || needs_you(t)
    });
    // Most recently used first: the last place a tab appears in the history; never-activated tabs after, the newest (rightmost) first
    let recency = |i: usize| history.iter().rposition(|id| *id == tabs[i].id).map(|p| p as i64).unwrap_or(-1);
    rest.sort_by(|&a, &b| recency(b).cmp(&recency(a)).then(b.cmp(&a)));
    let room = capacity.saturating_sub(must.len());
    let mut shown = must;
    shown.extend(rest.iter().take(room).copied());
    tucked.extend(rest.iter().skip(room).copied());
    shown.sort_unstable();
    tucked.sort_unstable();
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

    fn ids(n: usize) -> Vec<PaneTab> {
        (0..n).map(|i| tab(&format!("t{i}"), false, false)).collect()
    }
    fn hist(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }
    const NOBODY: &dyn Fn(&PaneTab) -> bool = &|_| false;

    #[test]
    fn capacity_counts_whole_slots_and_never_zero() {
        assert_eq!(capacity(1000.0, 180.0), 5);
        assert_eq!(capacity(100.0, 180.0), 1, "a very narrow pane still shows the active tab");
        assert_eq!(capacity(f32::NAN, 180.0), usize::MAX, "no width known yet (first frame): show everything");
    }

    #[test]
    fn a_wide_enough_strip_shows_every_live_tab() {
        let tabs = vec![tab("a", false, false), tab("b", true, false), tab("c", false, false)];
        assert_eq!(working_set(&tabs, "a", &[], NOBODY, 10), strip_tabs(&tabs, "a"), "same as before when everything fits");
    }

    #[test]
    fn the_most_recently_used_fill_the_room_in_the_panes_own_order() {
        let tabs = ids(6);
        // t4 was used last, then t2, then t0; t5 is active
        let (shown, tucked) = working_set(&tabs, "t5", &hist(&["t0", "t2", "t4"]), NOBODY, 3);
        assert_eq!(shown, vec![2, 4, 5], "active + the two most recently used, drawn in pane order, not recency order");
        assert_eq!(tucked, vec![0, 1, 3]);
    }

    #[test]
    fn a_tab_waiting_on_the_user_is_never_hidden_even_past_the_width() {
        let tabs = ids(5);
        let waiting = |t: &PaneTab| t.id == "t1" || t.id == "t3";
        let (shown, _) = working_set(&tabs, "t0", &hist(&["t4"]), &waiting, 2);
        assert_eq!(shown, vec![0, 1, 3], "active and both waiting tabs stay; the recently used t4 has no room left");
    }

    #[test]
    fn pinned_tabs_always_stay() {
        let mut tabs = ids(4);
        tabs[3].pinned = true;
        let (shown, _) = working_set(&tabs, "t0", &hist(&["t1", "t2"]), NOBODY, 2);
        assert_eq!(shown, vec![0, 3], "active + pinned already fill two slots");
    }

    #[test]
    fn never_activated_tabs_rank_after_used_ones_newest_first() {
        let tabs = ids(5);
        let (shown, _) = working_set(&tabs, "t0", &hist(&["t1"]), NOBODY, 3);
        assert_eq!(shown, vec![0, 1, 4], "t1 was used; of the never-used ones the newest (t4) comes next");
    }

    #[test]
    fn stopped_tabs_stay_tucked_however_wide_and_nothing_is_lost() {
        let mut tabs = ids(8);
        tabs[2].stopped = true;
        tabs[6].stopped = true;
        let (shown, tucked) = working_set(&tabs, "t0", &hist(&["t6", "t5"]), NOBODY, 4);
        assert!(!shown.contains(&2) && !shown.contains(&6), "stopped tabs never take a slot");
        let mut all: Vec<usize> = shown.iter().chain(tucked.iter()).copied().collect();
        all.sort();
        assert_eq!(all, (0..8).collect::<Vec<_>>(), "every tab is shown or in the chip, exactly once");
        assert_eq!(shown.len(), 4);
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
