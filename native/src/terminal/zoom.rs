//! Pure logic for font zoom + the ⌘F search count (the TS version's `src/fontZoom.ts` and `src/searchCount.ts`).
//!
//! Font size: applies only to the current pane and is not persisted (a deliberate choice, same as the reference terminal); after a change it goes through the same fit path to sync the PTY (#156,
//! no separate resize path allowed). Key matching (⌘= / ⌘⇧= / ⌘- / ⌘0, without ⌃⌥) is owned by the shortcut table, see actions/mod.rs.
//!
//! Search count: `index` starts at 0 (display adds 1); above the highlight limit index is -1 → report only the total; count 0 shows "no results"
//! (this check must come before index < 0); an empty search term shows nothing.
//!
//! Why test it separately: boundary values (hitting a limit returns the input unchanged = the caller skips fit; off-by-one errors like 0/17) aren't obvious in the UI, but the number is wrong.

use crate::ts;
pub const DEFAULT_FONT_SIZE: f32 = 13.0;
pub const MIN_FONT_SIZE: f32 = 8.0;
pub const MAX_FONT_SIZE: f32 = 32.0;
/// Search highlight limit (highlightLimit of the xterm search addon): above it index is -1
pub const HIGHLIGHT_LIMIT: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zoom {
    In,
    Out,
    Reset,
}

/// Current font size + action → new font size (clamped to 8–32). A return value equal to cur means a limit was hit, and the caller skips fit accordingly
pub fn next_font_size(cur: f32, a: Zoom) -> f32 {
    let raw = match a {
        Zoom::In => cur + 1.0,
        Zoom::Out => cur - 1.0,
        Zoom::Reset => DEFAULT_FONT_SIZE,
    };
    raw.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
}

/// "3/17". `progress` = (index, count); pass None if no result has been received yet
pub fn format_search_count(term: &str, progress: Option<(i64, usize)>) -> Option<String> {
    if term.trim().is_empty() {
        return None;
    }
    let (index, count) = progress?;
    if count == 0 {
        return Some(ts!("search.no_results").into());
    }
    if index < 0 || index as usize >= count {
        return Some(ts!("search.results", n = count));
    }
    Some(format!("{}/{count}", index + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_size() {
        assert_eq!((DEFAULT_FONT_SIZE, MIN_FONT_SIZE, MAX_FONT_SIZE), (13.0, 8.0, 32.0));
        assert_eq!(next_font_size(13.0, Zoom::In), 14.0);
        assert_eq!(next_font_size(13.0, Zoom::Out), 12.0);
        assert_eq!(next_font_size(8.0, Zoom::Out), 8.0, "撞下限停在 8（等于入参 → 跳过 fit）");
        assert_eq!(next_font_size(32.0, Zoom::In), 32.0, "撞上限停在 32");
        assert_eq!(next_font_size(20.0, Zoom::Reset), 13.0);
        assert_eq!(next_font_size(13.0, Zoom::Reset), 13.0, "已经是 13 时 reset 还是 13（等于入参）");
    }

    #[test]
    fn search_count() {
        let s = |t: &str, p| format_search_count(t, p);
        assert_eq!(s("foo", Some((0, 17))).as_deref(), Some("1/17"), "第一个匹配显示 1/17");
        assert_eq!(s("foo", Some((4, 17))).as_deref(), Some("5/17"));
        assert_eq!(s("foo", Some((16, 17))).as_deref(), Some("17/17"));
        assert_eq!(s("foo", Some((0, 1))).as_deref(), Some("1/1"));
        assert_eq!(s("zzz", Some((-1, 0))).as_deref(), Some("无结果"), "没有匹配显示无结果（排在 index<0 之前）");
        assert_eq!(s("foo", Some((-1, 1500))).as_deref(), Some("1500 个结果"), "超过高亮上限只报总数");
        assert_eq!(s("foo", Some((20, 17))).as_deref(), Some("17 个结果"), "越界也只报总数");
        assert_eq!(s("", Some((-1, 0))), None, "搜索词为空 → 不显示");
        assert_eq!(s("  ", Some((-1, 0))), None, "只有空白 → 不显示");
        assert_eq!(s("foo", None), None, "还没收到任何结果 → 不显示");
    }
}
