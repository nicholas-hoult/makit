//! Reflowable view (#231 step 3.2): one continuous scroll surface = history drawn from the session file + the live terminal's active region.
//!
//! - History: a GPUI variable-height list (bottom-aligned; when pinned to the bottom the view follows appended content); on a width change it rewraps at the new width that same frame, without going through the PTY
//! - The last item is the real terminal, height = active-region rows × line height; the terminal draws only those rows (`TerminalView.active_only`)
//! - The PTY is still sized to the whole pane's height (`layout_h_override`), otherwise claude lays out menus for a few rows and options get cut off
//! - Active region not recognized (claude exited back to the shell, fullscreen mode, screen cleared): draw the whole terminal and **hide the history** (otherwise the previous session's history hangs above the shell)
//!
//! Design: private repo #231 TRD §15–§18.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{canvas, div, list, prelude::*, px, Context, Entity, ListAlignment, ListState, Subscription, Window};
use makit_core::transcript::Item;

use super::feed::poll;
use super::logic::{list_ops, ListOp};
use super::render::{render_item, Toggle};
use crate::terminal::active_region::Show;
use crate::terminal::{TerminalView, INSET_BOTTOM, INSET_LEFT, INSET_RIGHT, INSET_TOP};
use crate::theme::ActiveTheme;

/// Session file poll interval (step 3.3 will adapt it to PTY activity)
const POLL_MS: u64 = 300;
/// Retry delay while the session file does not exist yet: starts here and doubles up to `OPEN_RETRY_MAX_MS` (#362). Each look scans the
/// Claude projects dir, the Codex sessions dir and the OpenCode database, so a session that never gets a file must not cost that every second
const OPEN_RETRY_MS: u64 = 1000;
const OPEN_RETRY_MAX_MS: u64 = 10_000;

fn next_open_retry(delay_ms: u64) -> u64 {
    (delay_ms * 2).min(OPEN_RETRY_MAX_MS)
}

pub struct HybridView {
    terminal: Entity<TerminalView>,
    pub session_id: String,
    items: Rc<RefCell<Vec<Item>>>,
    expanded: Rc<RefCell<HashSet<String>>>,
    list: ListState,
    /// Row count of the active-region item last frame (when it changes, the list must re-measure the last item)
    last_rows: usize,
    /// Height of the whole pane (measured by a canvas each frame, passed to the terminal as the PTY layout height)
    pane_h: Rc<Cell<f32>>,
    _observe: Subscription,
}

impl HybridView {
    pub fn new(terminal: Entity<TerminalView>, session_id: String, cx: &mut Context<Self>) -> Self {
        terminal.update(cx, |t, _| t.active_only = true);
        // Every terminal redraw (new output, active-region change) must re-render this view: the active region's row count may have changed
        let observe = cx.observe(&terminal, |_, _, cx| cx.notify());
        let id = session_id.clone();
        cx.spawn(async move |this, cx| {
            // No session file yet (claude just started, no first message sent): stay empty and look again (backing off) until it appears
            // or the view goes away (#362: this used to give up after the first try, so a freshly started session never showed history)
            let mut delay = OPEN_RETRY_MS;
            let (reader, p) = loop {
                let id = id.clone();
                let first = cx
                    .background_executor()
                    .spawn(async move {
                        let mut reader = makit_core::sessions::open_transcript(&id)?;
                        let p = poll(&mut reader).ok()?;
                        Some((Arc::new(Mutex::new(reader)), p))
                    })
                    .await;
                if let Some(v) = first {
                    break v;
                }
                cx.background_executor().timer(Duration::from_millis(delay)).await;
                delay = next_open_retry(delay);
                if this.update(cx, |_, _| ()).is_err() {
                    return;
                }
            };
            if this.update(cx, |h, cx| h.apply(p, true, cx)).is_err() {
                return;
            }
            loop {
                cx.background_executor().timer(Duration::from_millis(POLL_MS)).await;
                if this.update(cx, |_, _| ()).is_err() {
                    break;
                }
                let r = reader.clone();
                if let Ok(p) = cx.background_executor().spawn(async move { poll(&mut r.lock().unwrap()) }).await {
                    if !(p.changes.appended.is_empty() && p.changes.updated.is_empty() && !p.changes.reset) {
                        let _ = this.update(cx, |h, cx| h.apply(p, false, cx));
                    }
                }
            }
        })
        .detach();
        Self {
            terminal,
            session_id,
            items: Rc::default(),
            expanded: Rc::default(),
            // List items = history entries + the terminal as the last item
            list: ListState::new(1, ListAlignment::Bottom, px(600.0)),
            last_rows: 0,
            pane_h: Rc::new(Cell::new(0.0)),
            _observe: observe,
        }
    }

    /// The real terminal underneath (when the reflowable view is torn down, the caller restores it to whole-pane drawing)
    pub fn terminal(&self) -> Entity<TerminalView> {
        self.terminal.clone()
    }

    fn apply(&mut self, p: super::feed::Poll, initial: bool, cx: &mut Context<Self>) {
        let prev_len = self.items.borrow().len();
        {
            let mut items = self.items.borrow_mut();
            if p.changes.reset {
                items.clear();
            }
            items.extend(p.appended);
            for (i, item) in p.updated {
                if let Some(slot) = items.get_mut(i) {
                    *slot = item;
                }
            }
        }
        if initial {
            self.list.reset(p.total + 1);
        } else {
            // Old → new: appended items go before the terminal item (index prev_len), updated ones are re-measured in place
            for op in list_ops(&p.changes, prev_len, p.total, false) {
                match op {
                    ListOp::Reset(n) => self.list.reset(n + 1),
                    ListOp::Splice { old, count } => self.list.splice(old, count),
                }
            }
        }
        cx.notify();
    }

    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        {
            let mut e = self.expanded.borrow_mut();
            if !e.remove(id) {
                e.insert(id.to_string());
            }
        }
        if let Some(ix) = self.items.borrow().iter().position(|i| i.id == id) {
            self.list.splice(ix..ix + 1, 1);
        }
        cx.notify();
    }
}

impl Render for HybridView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _stall = crate::stall::section("transcript-render");
        let theme = cx.theme().clone();
        let pane_h = self.pane_h.clone();
        // Measure the whole pane's height (measured this frame, used next frame; the PTY row count follows it)
        let measure = canvas(move |b, _, _| pane_h.set(f32::from(b.size.height)), |_, _, _, _| {}).absolute().size_full();
        let h = self.pane_h.get();
        let (show, line_h) = {
            let t = self.terminal.read(cx);
            (t.active_show, t.line_h_px())
        };
        self.terminal.update(cx, |t, _| t.layout_h_override = (h > 0.0).then_some(h - INSET_TOP - INSET_BOTTOM));

        let region = match show {
            Show::Region(r) => r,
            // Active region not recognized: draw the whole terminal, hide the history
            Show::Whole => {
                if let Some(path) = std::env::var_os("MAKIT_NATIVE_DUMP_HYBRID") {
                    let _ = std::fs::write(path, format!("items={} whole pane_h={h:.0}\n", self.items.borrow().len()));
                }
                return div().relative().size_full().bg(theme.bg).child(self.terminal.clone()).child(measure).into_any_element();
            }
        };
        let rows = region.rows();
        let n = self.items.borrow().len();
        // Self-check dump (MAKIT_NATIVE_DUMP_HYBRID=<file>): history count, list item count, active-region rows, PTY layout height
        if let Some(path) = std::env::var_os("MAKIT_NATIVE_DUMP_HYBRID") {
            let _ = std::fs::write(path, format!("items={n} list_count={} term_rows={rows} region={}..={} pane_h={h:.0}\n", self.list.item_count(), region.start, region.end));
        }
        if rows != self.last_rows {
            self.last_rows = rows;
            self.list.splice(n..n + 1, 1);
        }
        let term_h = rows as f32 * line_h + INSET_TOP + INSET_BOTTOM;
        let (items, expanded, th, terminal) = (self.items.clone(), self.expanded.clone(), theme.clone(), self.terminal.clone());
        let font = crate::terminal::text_font(window);
        let this = cx.entity().downgrade();
        let toggle: Toggle = Rc::new(move |id, _, cx| {
            let _ = this.update(cx, |h, cx| h.toggle(id, cx));
        });
        let body = list(self.list.clone(), move |ix, _, _| {
            let items = items.borrow();
            if ix >= items.len() {
                // Last item: the real terminal's active region
                return div().w_full().h(px(term_h)).child(terminal.clone()).into_any_element();
            }
            let item = &items[ix];
            let open = expanded.borrow().contains(&item.id);
            div().pl(px(INSET_LEFT + 6.0)).pr(px(INSET_RIGHT + 6.0)).pt(if ix == 0 { px(8.0) } else { px(0.0) }).child(render_item(item, open, &th, &font, &toggle)).into_any_element()
        })
        .size_full();
        div().relative().size_full().bg(theme.bg).child(body).child(measure).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why this is tested: while a new session has no file yet the view keeps looking for it (#362); each look scans three tool
    /// directories, so the delay must grow and stop at a ceiling instead of looking every second forever (or never again).
    #[test]
    fn open_retry_backs_off_to_a_ceiling() {
        let mut d = OPEN_RETRY_MS;
        let mut seen = vec![d];
        for _ in 0..6 {
            d = next_open_retry(d);
            seen.push(d);
        }
        assert_eq!(seen, vec![1000, 2000, 4000, 8000, 10_000, 10_000, 10_000]);
    }
}
