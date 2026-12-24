//! Terminal size: geometry, separate row / column throttling, PTY size ledger (#111 / #156 / #203).
//! Mirrors the TS `src/resizePlan.ts` + `src/ptySize.ts`; test vectors copied from `scripts/test-resize-plan.ts` and `test-pty-size.ts`.
//!
//! Invariants (alignment checklist 1 / 2 / 4 / 5 / 7):
//! - **One ledger for the size**: the size in `PtyLedger` must always equal the terminal grid's current cols×rows; deciding and recording are one action;
//!   a failed send reverts the entry, but only if the ledger still holds that same entry; a successful spawn records the spawn size. (#156)
//! - **Floor applied to both sides**: grid and PTY are both clamped to at least 20×5; never raise only the PTY. (#156)
//! - **No wasted scrollbar width**: cols = floor(available width / cell width); the overlay scrollbar takes no columns. (#111)
//! - **Rows and columns separate**: rows follow every frame; with a buffer ≥ 200 lines columns follow throttled at 33ms, with a final catch-up after stopping and immediately on release. (#203)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

pub const fn sz(cols: u16, rows: u16) -> Size {
    Size { cols, rows }
}

/// Below this many buffer lines reflow is cheap, so rows and columns both update immediately (same value as VS Code)
pub const SMALL_BUFFER_LINES: usize = 200;
/// Column follow cadence: reflow once per this interval while dragging (a bit more than one frame; measured to keep up)
pub const COLS_FOLLOW_MS: f64 = 33.0;
/// Scrollback lines (#203: changing columns reflows the whole scrollback to the new width, cost proportional to its length; re-measure before raising)
pub const SCROLLBACK: usize = 2000;
/// Floor for very narrow panes. TUIs below this size break completely, so give them a usable minimum instead
pub const MIN_COLS: u16 = 20;
pub const MIN_ROWS: u16 = 5;
/// Invisibility guard (#156): skip all fits when width < 50 or height < 20, otherwise it fits to a tiny size and then gets clamped to 20
pub const VISIBLE_MIN_W: f32 = 50.0;
pub const VISIBLE_MIN_H: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub rows_now: bool,
    pub cols_now: bool,
    pub cols_later: bool,
}

/// What to do for this resize. A row change always applies immediately (cheap); a column change applies immediately for a small buffer or `immediate`
/// (one-off changes: release, font zoom, maximize, tab switch), otherwise it is deferred.
pub fn plan_resize(current: Size, next: Size, buffer_lines: usize, immediate: bool) -> Plan {
    let rows_changed = next.rows != current.rows;
    let cols_changed = next.cols != current.cols;
    let cols_now = cols_changed && (immediate || buffer_lines < SMALL_BUFFER_LINES);
    Plan { rows_now: rows_changed, cols_now, cols_later: cols_changed && !cols_now }
}

/// How many rows and columns fit in the container (#111). Same formula as `FitAddon.proposeDimensions()` minus one term: no scrollbar width subtracted
/// (our scrollbar is an overlay and takes no layout width). Floor 2×1 (upstream FitAddon's floor)
pub fn propose_geometry(width: f32, height: f32, cell_w: f32, cell_h: f32) -> Size {
    if cell_w <= 0.0 || cell_h <= 0.0 {
        return sz(2, 1);
    }
    let cols = (width.max(0.0) / cell_w).floor().clamp(2.0, u16::MAX as f32) as u16;
    let rows = (height.max(0.0) / cell_h).floor().clamp(1.0, u16::MAX as f32) as u16;
    sz(cols, rows)
}

/// Clamp a fitted size to the floor. Callers must use this clamped value for both the grid and the PTY
pub fn clamp_size(s: Size) -> Size {
    sz(s.cols.max(MIN_COLS), s.rows.max(MIN_ROWS))
}

/// Fallback size for a hidden pane (another pane is maximized): with no real layout, compute once using the same numbers as the Tauri version's
/// `_spawnPty` 500ms timeout fallback (800×600 logical pixels); it cannot just never spawn,
/// since resume tabs restored in the background after a restart must start processes, report status and send notifications (#226). Once it is switched into view,
/// the next real layout corrects it immediately (`immediate` defaults to true in TerminalView::new)
pub const FALLBACK_W: f32 = 800.0;
pub const FALLBACK_H: f32 = 600.0;

pub fn fallback_size(cell_w: f32, cell_h: f32) -> Size {
    clamp_size(propose_geometry(FALLBACK_W, FALLBACK_H, cell_w, cell_h))
}

/// Whether this area is large enough (when invisible / an ancestor is hidden it measures near 0, so skip the fit)
pub fn is_visible_area(width: f32, height: f32) -> bool {
    width >= VISIBLE_MIN_W && height >= VISIBLE_MIN_H
}

/// Column follow throttle (pure state machine version of `createColsFollower`): runs immediately the first time, then once every 33ms,
/// with a final catch-up after stopping; `flush` (release) runs immediately and cancels the pending run. The caller passes the clock (milliseconds)
#[derive(Clone, Debug)]
pub struct ColsFollower {
    ms: f64,
    last_run: f64,
    /// When the queued "final catch-up" is due
    pending_at: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Follow {
    /// Run now
    RunNow,
    /// One run is already queued (or was just queued); call `fire` at `at`
    Scheduled { at: f64 },
}

impl ColsFollower {
    pub fn new(ms: f64) -> Self {
        Self { ms, last_run: f64::NEG_INFINITY, pending_at: None }
    }
    pub fn request(&mut self, now: f64) -> Follow {
        if now - self.last_run >= self.ms {
            self.pending_at = None;
            self.last_run = now;
            return Follow::RunNow;
        }
        // If a "final catch-up" is already queued, do not reschedule
        let at = *self.pending_at.get_or_insert(self.last_run + self.ms);
        Follow::Scheduled { at }
    }
    /// Timer fired: returns true only if there really is a pending run (the caller runs it then)
    pub fn fire(&mut self, now: f64) -> bool {
        match self.pending_at {
            Some(at) if now >= at => {
                self.pending_at = None;
                self.last_run = now;
                true
            }
            _ => false,
        }
    }
    /// Release: if a run is pending, run it now (returns true) and cancel it
    pub fn flush(&mut self, now: f64) -> bool {
        if self.pending_at.take().is_none() {
            return false;
        }
        self.last_run = now;
        true
    }
    pub fn pending(&self) -> bool {
        self.pending_at.is_some()
    }
}

/// Whether to actually send this time, and what the PTY knew before sending (used to roll back on failure)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Claim {
    pub send: bool,
    pub prev: Option<Size>,
}

/// PTY size ledger: **exactly one per pane** (each terminal view owns one; it goes away when the terminal is destroyed = forgetPane)
#[derive(Default, Clone, Debug)]
pub struct PtyLedger {
    known: Option<Size>,
}

impl PtyLedger {
    /// The terminal is now `size`; asks "does the PTY need to be told?". If so, records it right away: deciding and recording are one action
    pub fn claim(&mut self, size: Size) -> Claim {
        let prev = self.known;
        if prev == Some(size) {
            return Claim { send: false, prev };
        }
        self.known = Some(size);
        Claim { send: true, prev }
    }
    /// Not delivered, so revert the entry. **Only revert if the ledger still holds the entry I recorded** (a late failure receipt must not overwrite a newer successful entry)
    pub fn revert(&mut self, sent: Size, prev: Option<Size>) {
        if self.known == Some(sent) {
            self.known = prev;
        }
    }
    /// The size the PTY currently thinks it has. None if it has never been told
    pub fn known(&self) -> Option<Size> {
        self.known
    }
    /// On successful spawn, record the spawn size (avoids a wasted SIGWINCH on the first fit)
    pub fn spawned(&mut self, size: Size) {
        self.known = Some(size);
    }
    pub fn forget(&mut self) {
        self.known = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_size_uses_800x600_and_still_respects_the_floor() {
        // 8×16 cells: 800/8=100 cols, 600/16=37 rows, matching Tauri's 800×600 fallback conversion
        assert_eq!(fallback_size(8.0, 16.0), sz(100, 37));
        // Even with abnormally large cells (font zoomed way up) it must not collapse to 0; both sides are clamped to the floor
        assert_eq!(fallback_size(500.0, 500.0), sz(MIN_COLS, MIN_ROWS));
    }

    #[test]
    fn plan_vectors() {
        let cur = sz(120, 40);
        let big = 5000;
        let p = |r, c, l| Plan { rows_now: r, cols_now: c, cols_later: l };
        assert_eq!(plan_resize(cur, sz(120, 40), big, false), p(false, false, false), "尺寸没变：什么都不做");
        assert_eq!(plan_resize(cur, sz(120, 30), big, false), p(true, false, false), "只改行数：立即");
        assert_eq!(plan_resize(cur, sz(90, 40), big, false), p(false, false, true), "只改列数（大缓冲区）：延后");
        assert_eq!(plan_resize(cur, sz(90, 30), big, false), p(true, false, true), "行列都改（大缓冲区）：行立即、列延后");
        assert_eq!(plan_resize(cur, sz(90, 30), SMALL_BUFFER_LINES - 1, false), p(true, true, false), "小缓冲区：列也立即");
        assert_eq!(plan_resize(cur, sz(90, 40), big, true), p(false, true, false), "显式立即：列也立即");
        assert_eq!(plan_resize(cur, sz(120, 40), big, true), p(false, false, false), "显式立即但尺寸没变：什么都不做");
    }

    /// Fake clock driver: when request returns Scheduled, note the due time; advance fires once it is due
    struct Harness {
        f: ColsFollower,
        now: f64,
        timer: Option<f64>,
        runs: u32,
    }
    impl Harness {
        fn request(&mut self) {
            match self.f.request(self.now) {
                Follow::RunNow => self.runs += 1,
                Follow::Scheduled { at } => self.timer = Some(at),
            }
        }
        fn advance(&mut self, ms: f64) {
            self.now += ms;
            if let Some(at) = self.timer {
                if at <= self.now {
                    self.timer = None;
                    if self.f.fire(at) {
                        self.runs += 1;
                    }
                }
            }
        }
        fn flush(&mut self) {
            if self.f.flush(self.now) {
                self.runs += 1;
            }
            self.timer = None;
        }
    }

    #[test]
    fn cols_follower_cadence() {
        let mut h = Harness { f: ColsFollower::new(COLS_FOLLOW_MS), now: 0.0, timer: None, runs: 0 };
        h.request();
        assert_eq!(h.runs, 1, "第一次请求立即跟（起手不延迟）");
        h.advance(16.0);
        h.request();
        assert_eq!(h.runs, 1, "16ms 后再请求：还没到节奏，不跟");
        h.advance(17.0);
        h.request();
        assert_eq!(h.runs, 2, "满 33ms 再跟一次");
        let before = h.runs;
        for _ in 0..30 {
            h.advance(16.0);
            h.request();
        }
        let drag = h.runs - before;
        assert!((8..=15).contains(&drag), "连续拖动按节奏跟随：30 帧重排 {drag} 次");
        let before_idle = h.runs;
        h.advance(COLS_FOLLOW_MS);
        assert_eq!(h.runs, before_idle + 1, "停手后补最后一次（停在哪就折到哪）");
        h.advance(1000.0);
        assert_eq!(h.runs, before_idle + 1, "之后不再重复");
        h.request();
        assert_eq!(h.runs, before_idle + 2, "久未拖动后再拖，第一次立即跟");
        h.advance(5.0);
        h.request();
        h.flush();
        assert_eq!(h.runs, before_idle + 3, "松手 flush 立即兑现待办");
        h.advance(1000.0);
        assert_eq!(h.runs, before_idle + 3, "flush 后待办已取消，不会再跟一次");
        assert!(!h.f.flush(h.now), "没有待办时 flush 什么都不做");
    }

    #[test]
    fn geometry_does_not_reserve_scrollbar() {
        // #111: 720px container, cell width 8: upstream FitAddon subtracts 16px and gets 87 cols; it should be 90
        assert_eq!(propose_geometry(720.0, 400.0, 8.0, 16.0), sz(90, 25));
        assert_eq!(propose_geometry(0.0, 0.0, 8.0, 16.0), sz(2, 1), "下限 2×1");
        assert_eq!(propose_geometry(800.0, 400.0, 0.0, 0.0), sz(2, 1), "字体还没量出来时不能除零");
    }

    /// Three fit paths share one ledger (the Tauri version's doFit / fit / fitAll; here they all go through the same ledger)
    fn go(l: &mut PtyLedger, pty: &mut Option<Size>, s: Size, ok: bool) {
        let c = l.claim(s);
        if !c.send {
            return;
        }
        if ok {
            *pty = Some(s);
        } else {
            l.revert(s, c.prev);
        }
    }

    #[test]
    fn ledger_root_cause_sequences() {
        // Root-cause sequence: drag the divider → switch to a tab and back → drag back to the original position
        let (mut l, mut pty) = (PtyLedger::default(), None);
        go(&mut l, &mut pty, sz(80, 24), true);
        go(&mut l, &mut pty, sz(100, 30), true);
        go(&mut l, &mut pty, sz(80, 24), true);
        assert_eq!(pty, Some(sz(80, 24)), "同一序列下 PTY 跟上了终端");
        // A failed send must roll back
        let (mut l, mut pty) = (PtyLedger::default(), None);
        go(&mut l, &mut pty, sz(80, 24), true);
        go(&mut l, &mut pty, sz(60, 20), false);
        assert_eq!(l.known(), Some(sz(80, 24)), "失败后账退回去了");
        go(&mut l, &mut pty, sz(60, 20), true);
        assert_eq!(pty, Some(sz(60, 20)), "所以下一次同尺寸的 fit 仍然会发");
    }

    #[test]
    fn ledger_dedups_and_forgets() {
        let mut l = PtyLedger::default();
        assert!(l.claim(sz(80, 24)).send, "首次必发");
        assert!(!l.claim(sz(80, 24)).send, "同尺寸不重发");
        assert!(l.claim(sz(81, 24)).send, "只有 cols 变也要发");
        assert!(l.claim(sz(81, 25)).send, "只有 rows 变也要发");
        assert!(!l.claim(sz(81, 25)).send, "再问一次还是不发");
        l.forget();
        assert_eq!(l.known(), None);
        assert!(l.claim(sz(81, 25)).send, "forget 之后首次必发");
        let mut l = PtyLedger::default();
        l.spawned(sz(90, 30));
        assert!(!l.claim(sz(90, 30)).send, "spawn 时按 spawn 尺寸记过账，第一次 fit 不白发");
    }

    #[test]
    fn ledger_all_sequences_hold_invariant() {
        let sizes = [sz(80, 24), sz(100, 30)];
        let mut total = 0;
        for i in 0..2 {
            for j in 0..2 {
                for k in 0..2 {
                    for fail_mid in [false, true] {
                        total += 1;
                        let (mut l, mut pty) = (PtyLedger::default(), None);
                        go(&mut l, &mut pty, sizes[i], true);
                        go(&mut l, &mut pty, sizes[j], !fail_mid);
                        go(&mut l, &mut pty, sizes[k], true);
                        assert_eq!(pty, Some(sizes[k]), "序列 {i}{j}{k} fail_mid={fail_mid}");
                    }
                }
            }
        }
        assert_eq!(total, 16);
    }

    #[test]
    fn late_failure_does_not_overwrite_newer_claim() {
        let mut l = PtyLedger::default();
        let a = l.claim(sz(100, 30)); // A sends 100, will fail later
        l.claim(sz(80, 24)); // B sends 80, succeeds
        l.revert(sz(100, 30), a.prev); // A's failure receipt arrives late
        assert_eq!(l.known(), Some(sz(80, 24)), "迟到的退账被忽略");
        assert!(!l.claim(sz(80, 24)).send, "所以同尺寸的下一次 fit 仍然被正确去重");
        let c = l.claim(sz(120, 40));
        l.revert(sz(120, 40), c.prev);
        assert_eq!(l.known(), Some(sz(80, 24)), "没人后发时退账生效");
    }

    #[test]
    fn clamp_is_min_20x5_and_idempotent() {
        assert_eq!(clamp_size(sz(80, 24)), sz(80, 24), "正常尺寸不动");
        assert_eq!(clamp_size(sz(7, 24)), sz(20, 24), "过窄抬到 20 列");
        assert_eq!(clamp_size(sz(80, 2)), sz(80, 5), "过矮抬到 5 行");
        assert_eq!(clamp_size(sz(20, 5)), sz(20, 5), "边界值本身不动");
        assert_eq!(clamp_size(clamp_size(sz(3, 1))), clamp_size(sz(3, 1)), "夹两次和夹一次一样");
    }

    #[test]
    fn visibility_guard() {
        assert!(!is_visible_area(0.0, 0.0), "display:none / 还没布局");
        assert!(!is_visible_area(49.0, 400.0));
        assert!(!is_visible_area(400.0, 19.0));
        assert!(is_visible_area(50.0, 20.0));
    }
}
