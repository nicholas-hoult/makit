//! Engine side of ⌘F in-terminal search (the search bar UI belongs to package D (overlays); it calls `search_*` here and subscribes to `SearchResults`).
//!
//! Semantics follow the xterm search addon (which the TS version used):
//! - Case-insensitive, literal match (not regex), across the whole buffer (scrollback + screen); a match spanning a wrapped line counts once;
//! - Live search while typing: when the query changes, search forward from the start of the current match (inclusive); re-searching the same query starts from its end;
//!   if nothing is found, wrap around from the top; previous works the same way backwards. The current match is also selected (⌘C copies it) and scrolled to mid-viewport if off screen;
//! - All matches get a yellow background, the current one orange, both with a 1px border (colors derived from the theme, must be opaque, see theme `--search-match-*`);
//! - Count: above the highlight limit (1000) index reports -1 (the search bar then shows only 「N 个结果」 (N results)), same as the addon.
//! While output is still streaming, results are recomputed at most every 250ms.

use std::time::Duration;

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Point as AlacPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::term::Term;
use gpui::Context;

use super::zoom::HIGHLIGHT_LIMIT;
use super::{Listener, SearchResults, TerminalView};

/// Maximum number of matches counted (avoids a stall when a single letter marks all 2000 lines of scrollback)
const MAX_MATCHES: usize = 20_000;

#[derive(Default)]
pub(crate) struct SearchState {
    pub query: String,
    pub matches: Vec<Match>,
    pub current: Option<usize>,
    refresh_scheduled: bool,
}

impl SearchState {
    pub fn active(&self) -> bool {
        !self.query.is_empty()
    }
}

fn find_all(term: &Term<Listener>, query: &str) -> Vec<Match> {
    // (?i) forces case-insensitive (alacritty defaults to "case-sensitive only if the query has uppercase"); regex::escape ensures a literal match
    let Ok(mut re) = RegexSearch::new(&format!("(?i){}", regex::escape(query))) else { return Vec::new() };
    let start = AlacPoint::new(term.topmost_line(), Column(0));
    let end = AlacPoint::new(term.bottommost_line(), term.last_column());
    RegexIter::new(start, end, Direction::Right, term, &mut re).take(MAX_MATCHES).collect()
}

impl TerminalView {
    /// The query changed (called live while typing). Empty string = clear highlights
    pub fn search_set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if query == self.search.query {
            return;
        }
        let anchor = self.search_anchor();
        self.search.query = query.to_string();
        if query.is_empty() {
            self.search_clear(cx);
            return;
        }
        self.search.matches = find_all(&self.term.lock(), query);
        // New query: search forward from the start of the current match (or selection), inclusive
        let next = match anchor {
            Some(a) => self.search.matches.iter().position(|m| *m.start() >= a.0).or(if self.search.matches.is_empty() { None } else { Some(0) }),
            None => (!self.search.matches.is_empty()).then_some(0),
        };
        self.search_select(next, cx);
    }

    /// Enter / ↓: next; ⇧Enter / ↑: previous (wraps around)
    pub fn search_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.search.matches.is_empty() {
            self.emit_results(cx);
            return;
        }
        let n = self.search.matches.len();
        let next = match (self.search.current, forward) {
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
            (None, true) => match self.search_anchor() {
                Some((_, end)) => self.search.matches.iter().position(|m| *m.start() > end).unwrap_or(0),
                None => 0,
            },
            (None, false) => match self.search_anchor() {
                Some((start, _)) => self.search.matches.iter().rposition(|m| *m.start() < start).unwrap_or(n - 1),
                None => n - 1,
            },
        };
        self.search_select(Some(next), cx);
    }

    /// Search bar closed: clear highlights (the selection stays, same as xterm clearDecorations)
    pub fn search_clear(&mut self, cx: &mut Context<Self>) {
        self.search.query.clear();
        self.search.matches.clear();
        self.search.current = None;
        self.emit_results(cx);
        cx.notify();
    }

    /// Current result (for the search bar's "3/17": `zoom::format_search_count(query, progress)`)
    pub fn search_progress(&self) -> Option<(i64, usize)> {
        if !self.search.active() {
            return None;
        }
        let count = self.search.matches.len();
        let index = match self.search.current {
            Some(i) if count <= HIGHLIGHT_LIMIT => i as i64,
            _ => -1,
        };
        Some((index, count))
    }

    pub fn search_query(&self) -> &str {
        &self.search.query
    }

    /// Anchor: the current match, otherwise the current selection (xterm uses the selection position)
    fn search_anchor(&self) -> Option<(AlacPoint, AlacPoint)> {
        if let Some(m) = self.search.current.and_then(|i| self.search.matches.get(i)) {
            return Some((*m.start(), *m.end()));
        }
        let term = self.term.lock();
        term.selection.as_ref().and_then(|s| s.to_range(&term)).map(|r| (r.start, r.end))
    }

    fn search_select(&mut self, idx: Option<usize>, cx: &mut Context<Self>) {
        self.search.current = idx;
        if let Some(m) = idx.and_then(|i| self.search.matches.get(i)).cloned() {
            let mut term = self.term.lock();
            let mut sel = Selection::new(SelectionType::Simple, *m.start(), Side::Left);
            sel.update(*m.end(), Side::Right);
            term.selection = Some(sel);
            // If it's outside the viewport, scroll it to mid-viewport
            let rows = term.screen_lines() as i32;
            let offset = term.grid().display_offset() as i32;
            let (top, bottom) = (-offset, -offset + rows - 1);
            let line = m.start().line.0;
            if line < top || line > bottom {
                let history = term.grid().history_size() as i32;
                let target = (rows / 2 - line).clamp(0, history);
                term.scroll_display(Scroll::Delta(target - offset));
            }
        }
        self.emit_results(cx);
        cx.notify();
    }

    fn emit_results(&mut self, cx: &mut Context<Self>) {
        let (index, count) = self.search_progress().unwrap_or((-1, 0));
        cx.emit(SearchResults { index, count });
    }

    /// On new output: throttled recompute (new output shifts match positions), trying to keep "which one is current"
    pub(super) fn search_schedule_refresh(&mut self, cx: &mut Context<Self>) {
        if self.search.refresh_scheduled {
            return;
        }
        self.search.refresh_scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(super::SEARCH_REFRESH_MS)).await;
            let _ = this.update(cx, |v, cx| {
                v.search.refresh_scheduled = false;
                if !v.search.active() {
                    return;
                }
                let cur = v.search.current.and_then(|i| v.search.matches.get(i)).map(|m| *m.start());
                let q = v.search.query.clone();
                v.search.matches = find_all(&v.term.lock(), &q);
                v.search.current = cur.and_then(|c| v.search.matches.iter().position(|m| *m.start() >= c));
                v.emit_results(cx);
                cx.notify();
            });
        })
        .detach();
    }
}
