//! Count text for the ⌘F search bar (follows `src/searchCount.ts`).
//!
//! Why it is tested on its own is all in the edges: the result index the terminal reports is **0-based**, and it is **-1** when the match count exceeds the highlight cap.
//! Get either wrong and the user sees an off-by-one like 「0/17」, or a search with over a thousand matches showing 「0/1234」.

use crate::ts;
/// Search progress reported by the terminal (package A pushes it via `search_bar::report_progress`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchProgress {
    /// Which match it is currently on (0-based); -1 when it can't tell
    pub index: i64,
    pub count: usize,
}

/// Empty search term / no result received yet → None (so a just-opened search bar doesn't flash 「无结果」 (no results) first)
pub fn format_search_count(term: &str, p: Option<SearchProgress>) -> Option<String> {
    if term.trim().is_empty() {
        return None;
    }
    let p = p?;
    // count==0 must come before index<0: with no matches both conditions hold at once
    if p.count == 0 {
        return Some(ts!("search.no_results").into());
    }
    if p.index < 0 || p.index as usize >= p.count {
        return Some(ts!("search.results", n = p.count));
    }
    Some(format!("{}/{}", p.index + 1, p.count))
}

#[cfg(test)]
mod tests {
    //! Test vectors copied from `scripts/test-search-count.ts`
    use super::*;

    fn p(index: i64, count: usize) -> Option<SearchProgress> {
        Some(SearchProgress { index, count })
    }

    #[test]
    fn matches_ts_vectors() {
        assert_eq!(format_search_count("foo", p(0, 17)).as_deref(), Some("1/17"), "0-based → 1-based");
        assert_eq!(format_search_count("foo", p(4, 17)).as_deref(), Some("5/17"));
        assert_eq!(format_search_count("foo", p(16, 17)).as_deref(), Some("17/17"));
        assert_eq!(format_search_count("foo", p(0, 1)).as_deref(), Some("1/1"));
        assert_eq!(format_search_count("zzz", p(-1, 0)).as_deref(), Some("无结果"), "count=0 排在 index<0 前面");
        assert_eq!(format_search_count("a", p(-1, 1000)).as_deref(), Some("1000 个结果"), "超出高亮上限只报总数");
        assert_eq!(format_search_count("", p(-1, 0)), None);
        assert_eq!(format_search_count("  ", p(-1, 0)), None);
        assert_eq!(format_search_count("foo", None), None);
        assert_eq!(format_search_count("foo", p(17, 17)).as_deref(), Some("17 个结果"), "越界退回只报总数");
    }
}
