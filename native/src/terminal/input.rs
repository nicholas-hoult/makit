//! Keyboard, IME, mouse, scroll wheel (TerminalView methods, called from the element's listeners).
//!
//! Parity-checklist invariants:
//! - 9 IME: while composing (marked text) nothing goes to the PTY (arrows, Enter, Backspace all go to the IME); commit sends the final text once.
//! - 11 Global shortcuts only use ⌘: ⌃ combos go to the PTY as is (`keys::key_to_bytes`); ⌘ combos never hit the PTY, they go to the shortcut table.
//! - 12 / 13 Scrollbar show/hide and drag, trackpad uses the reference terminal's algorithm + discrete wheel 3 lines per notch; scrollback only
//!   in the normal buffer with mouse reporting off, otherwise the wheel goes to the program (mouse reports / arrow keys).
//! - 14 / 15 / 16 Links: detected over the whole logical line, underlined only with ⌘, opened only on ⌘+click; double-click selects a word (whole link → CJK segmentation → the reference terminal's separators).

use crate::ts;
use std::ops::Range;

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as AlacPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Term, TermMode};
use gpui::{
    point, size, Bounds, Context, EntityInputHandler, KeyDownEvent, Modifiers, MouseButton, Pixels, Point, ScrollDelta,
    ScrollWheelEvent, UTF16Selection, Window,
};

use super::keys::{key_to_bytes, mouse_report, Mods, MouseBtn};
use super::links::{self, cjk_word_range, link_selection_at, osc8_target, row_links, Cell, LinkKind, Osc8Target, Row};
use super::scrollbar::{self, SCROLLBAR_W};
use super::{segment, wheel, HoverLink, LinkTarget, Listener, TerminalView};

/// How many wrapped lines link detection walks up and down, at most, in each direction
const MAX_WRAP_ROWS: i32 = 50;

/// Only ⌘ counts, not ⌃ (keys.ts `isCmd`: metaKey && !ctrlKey)
pub(crate) fn is_cmd(m: &Modifiers) -> bool {
    m.platform && !m.control
}

fn mods_of(m: &Modifiers) -> Mods {
    Mods { ctrl: m.control, alt: m.alt, shift: m.shift, cmd: m.platform }
}

/// Scrollbar geometry (relative to the terminal element's top-left corner)
pub(crate) struct ScrollbarGeom {
    pub x: f32,
    pub track_h: f32,
    pub slider_top: f32,
    pub slider_h: f32,
    pub history: usize,
}

impl TerminalView {
    fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    // ───────────────────────── Keyboard ─────────────────────────

    pub(super) fn on_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // Composing: send nothing, leave it to the IME (invariant 9)
        if self.marked_text.is_some() {
            return;
        }
        let m = &ev.keystroke.modifiers;
        let modified = m.platform || m.control || m.alt || m.shift || m.function;
        if super::exit_notice::resumes_on_key(self.exited, &ev.keystroke.key, modified) {
            cx.emit(super::TerminalEvent::ResumeRequested);
            cx.stop_propagation();
            return;
        }
        let mode = self.mode();
        if let Some(bytes) = key_to_bytes(&ev.keystroke.key, mods_of(m), mode.contains(TermMode::APP_CURSOR)) {
            self.write_user_cx(bytes, cx);
            cx.stop_propagation();
            cx.notify();
        }
    }

    // ───────────────────────── Mouse ─────────────────────────

    pub(crate) fn cell_at(&self, local: Point<Pixels>) -> (usize, usize) {
        super::grid::point_to_cell(
            f32::from(local.x),
            // Active-region mode: the picture is shifted up by row_shift rows, so the click lands on a lower grid row
            f32::from(local.y) + f32::from(self.line_h) * self.row_shift() as f32,
            f32::from(self.cell_w),
            f32::from(self.line_h),
            self.size.cols,
            self.size.rows,
        )
    }

    fn side_at(&self, local: Point<Pixels>) -> Side {
        let w = f32::from(self.cell_w);
        if w <= 0.0 {
            return Side::Left;
        }
        if (f32::from(local.x).max(0.0) % w) < w / 2.0 { Side::Left } else { Side::Right }
    }

    /// Viewport (col, row) → alacritty grid point (including the scrollback offset)
    fn grid_point(&self, col: usize, row: usize) -> AlacPoint {
        let offset = self.term.lock().grid().display_offset() as i32;
        AlacPoint::new(Line(row as i32 - offset), Column(col))
    }

    /// The program turned on mouse reporting and Shift is not held (holding Shift forces local selection, as in xterm / iTerm2)
    pub(super) fn mouse_reporting(&self, m: &Modifiers) -> bool {
        self.mode().intersects(TermMode::MOUSE_MODE) && !m.shift
    }

    fn report(&mut self, btn: MouseBtn, pressed: bool, motion: bool, col: usize, row: usize, m: &Modifiers) {
        let sgr = self.mode().contains(TermMode::SGR_MOUSE);
        if let Some(b) = mouse_report(btn, pressed, motion, col, row, mods_of(m), sgr) {
            self.write_pty(b);
        }
    }

    /// The scrollbar exists when there is something to scroll (normal buffer, has scrollback): hittable, draggable (show/hide only affects opacity)
    pub(crate) fn scrollbar_geom(&self, width: f32, height: f32) -> Option<ScrollbarGeom> {
        let term = self.term.lock();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return None;
        }
        let history = term.grid().history_size();
        if history == 0 || height <= 0.0 {
            return None;
        }
        let rows = term.screen_lines();
        let top_line = history - term.grid().display_offset();
        let (size, top) = scrollbar::xterm_slider(height, rows, history + rows, top_line);
        let (slider_h, slider_top) = scrollbar::cap_slider(height, size, top, scrollbar::MAX_SLIDER_RATIO);
        Some(ScrollbarGeom { x: width - SCROLLBAR_W, track_h: height, slider_top, slider_h, history })
    }

    pub(crate) fn mouse_down(
        &mut self,
        btn: MouseButton,
        local: Point<Pixels>,
        width: f32,
        height: f32,
        click_count: usize,
        m: &Modifiers,
        cx: &mut Context<Self>,
    ) {
        let (x, y) = (f32::from(local.x), f32::from(local.y));
        // Scrollbar: grab the thumb to drag (#228), click empty track to page
        if btn == MouseButton::Left {
            if let Some(g) = self.scrollbar_geom(width, height) {
                if x >= g.x {
                    if y >= g.slider_top && y < g.slider_top + g.slider_h {
                        self.slider_drag = Some(y - g.slider_top);
                    } else {
                        let up = y < g.slider_top;
                        self.term.lock().scroll_display(if up { Scroll::PageUp } else { Scroll::PageDown });
                    }
                    self.scroll_activity.ping(self.now_ms());
                    cx.notify();
                    return;
                }
            }
        }
        // ⌘+click opens a link
        if btn == MouseButton::Left && is_cmd(m) {
            self.update_hover(local, m);
            if let Some(h) = self.hover.clone() {
                self.open_link(&h.target, cx);
                return;
            }
        }
        let (col, row) = self.cell_at(local);
        // The program owns the mouse (claude full-screen UI, vim...): clicks and double-clicks go to the program
        if self.mouse_reporting(m) {
            let b = match btn {
                MouseButton::Left => MouseBtn::Left,
                MouseButton::Middle => MouseBtn::Middle,
                MouseButton::Right => MouseBtn::Right,
                _ => return,
            };
            self.mouse_btn_down = Some(b);
            self.last_report_cell = Some((col, row));
            self.report(b, true, false, col, row, m);
            cx.notify();
            return;
        }
        if btn != MouseButton::Left {
            return;
        }
        let p = self.grid_point(col, row);
        if click_count == 2 {
            self.select_word(col, row, p, local);
        } else {
            let ty = if click_count >= 3 { SelectionType::Lines } else { SelectionType::Simple };
            self.term.lock().selection = Some(Selection::new(ty, p, self.side_at(local)));
        }
        self.selecting = true;
        cx.notify();
    }

    pub(crate) fn mouse_move(
        &mut self,
        local: Point<Pixels>,
        width: f32,
        height: f32,
        pressed: Option<MouseButton>,
        m: &Modifiers,
        cx: &mut Context<Self>,
    ) {
        let (x, y) = (f32::from(local.x), f32::from(local.y));
        self.last_mouse = Some(local);
        let mut dirty = false;
        // Right edge 14px: the scrollbar shows and can be grabbed directly (#206)
        let in_gutter = x >= 0.0 && y >= 0.0 && y <= height && scrollbar::is_in_scrollbar_gutter(x, width);
        if in_gutter != self.gutter_hover {
            self.gutter_hover = in_gutter;
            dirty = true;
        }
        let slider_hover = self
            .scrollbar_geom(width, height)
            .map(|g| in_gutter && y >= g.slider_top && y < g.slider_top + g.slider_h)
            .unwrap_or(false);
        if slider_hover != self.slider_hover {
            self.slider_hover = slider_hover;
            dirty = true;
        }
        // Dragging the thumb
        if let (Some(grab), Some(MouseButton::Left)) = (self.slider_drag, pressed) {
            if let Some(g) = self.scrollbar_geom(width, height) {
                let line = scrollbar::drag_to_line(0.0, g.track_h, g.slider_h, grab, y, g.history);
                let mut term = self.term.lock();
                let target = (g.history - line.min(g.history)) as i32;
                let cur = term.grid().display_offset() as i32;
                if target != cur {
                    term.scroll_display(Scroll::Delta(target - cur));
                }
            }
            self.scroll_activity.ping(self.now_ms());
            cx.notify();
            return;
        }
        // ⌘ hover over a link
        let before = self.hover.clone();
        if is_cmd(m) {
            self.update_hover(local, m);
        } else {
            self.hover = None;
        }
        if self.hover != before {
            dirty = true;
        }
        // Mouse reporting: drag (1002) / any motion (1003)
        let (col, row) = self.cell_at(local);
        let mode = self.mode();
        if self.mouse_reporting(m) && Some((col, row)) != self.last_report_cell {
            let report_drag = mode.contains(TermMode::MOUSE_DRAG) && self.mouse_btn_down.is_some();
            let report_motion = mode.contains(TermMode::MOUSE_MOTION);
            if report_drag || report_motion {
                self.last_report_cell = Some((col, row));
                match self.mouse_btn_down {
                    Some(b) => self.report(b, true, true, col, row, m),
                    // Motion with no button pressed: button code 3 + 32
                    None => {
                        let sgr = mode.contains(TermMode::SGR_MOUSE);
                        let code = 35 + 4 * m.shift as u32 + 8 * m.alt as u32 + 16 * m.control as u32;
                        let bytes = if sgr {
                            Some(format!("\x1b[<{code};{};{}M", col + 1, row + 1).into_bytes())
                        } else if col <= 222 && row <= 222 {
                            Some(vec![0x1b, b'[', b'M', 32 + code as u8, 33 + col as u8, 33 + row as u8])
                        } else {
                            None
                        };
                        if let Some(b) = bytes {
                            self.write_pty(b);
                        }
                    }
                }
            }
        }
        // Selection
        if self.selecting && pressed == Some(MouseButton::Left) {
            let p = self.grid_point(col, row);
            let side = self.side_at(local);
            if let Some(sel) = self.term.lock().selection.as_mut() {
                sel.update(p, side);
            }
            dirty = true;
        }
        if dirty {
            cx.notify();
        }
    }

    pub(crate) fn mouse_up(&mut self, btn: MouseButton, local: Point<Pixels>, m: &Modifiers, cx: &mut Context<Self>) {
        if btn == MouseButton::Left && self.slider_drag.take().is_some() {
            cx.notify();
            return;
        }
        if let Some(b) = self.mouse_btn_down.take() {
            let (col, row) = self.cell_at(local);
            self.report(b, false, false, col, row, m);
            self.last_report_cell = None;
            return;
        }
        if btn == MouseButton::Left && self.selecting {
            self.selecting = false;
            let mut term = self.term.lock();
            if term.selection.as_ref().map(|s| s.is_empty()).unwrap_or(false) {
                term.selection = None;
            }
            cx.notify();
        }
    }

    pub(crate) fn modifiers_changed(&mut self, m: &Modifiers, cx: &mut Context<Self>) {
        let before = self.hover.clone();
        match (is_cmd(m), self.last_mouse) {
            (true, Some(local)) => self.update_hover(local, m),
            _ => self.hover = None,
        }
        if self.hover != before {
            cx.notify();
        }
    }

    // ───────────────────────── Scroll wheel ─────────────────────────

    pub(crate) fn scroll_wheel(&mut self, ev: &ScrollWheelEvent, local: Point<Pixels>, cx: &mut Context<Self>) {
        let now = self.now_ms();
        self.scroll_activity.ping(now);
        let (lines, dy) = match ev.delta {
            ScrollDelta::Pixels(p) => {
                self.discrete_pending = 0.0;
                let (n, rest) = wheel::precise_pixels_to_rows(self.precise_pending, f32::from(p.y), f32::from(self.line_h), 1.0);
                self.precise_pending = rest;
                (n, f32::from(p.y))
            }
            ScrollDelta::Lines(l) => {
                // Discrete wheel: clear the trackpad remainder (same as the TS version)
                self.precise_pending = 0.0;
                let (n, rest) = wheel::discrete_lines_to_rows(self.discrete_pending, l.y);
                self.discrete_pending = rest;
                (n, l.y)
            }
        };
        if dy == 0.0 {
            self.precise_pending = 0.0;
        }
        if lines == 0 {
            cx.notify();
            return;
        }
        let mode = self.mode();
        if self.mouse_reporting(&ev.modifiers) {
            // The program wants mouse events itself: report the wheel to it
            let (col, row) = self.cell_at(local);
            let btn = if lines > 0 { MouseBtn::WheelUp } else { MouseBtn::WheelDown };
            for _ in 0..lines.unsigned_abs().min(100) {
                self.report(btn, true, false, col, row, &ev.modifiers);
            }
        } else if mode.contains(TermMode::ALT_SCREEN) {
            // Full-screen programs (less, vim...): turn the wheel into up/down arrow keys (same as xterm)
            if mode.contains(TermMode::ALTERNATE_SCROLL) {
                let key = if lines > 0 { "up" } else { "down" };
                let bytes = key_to_bytes(key, Mods::default(), mode.contains(TermMode::APP_CURSOR)).unwrap_or_default();
                let mut all = Vec::new();
                for _ in 0..lines.unsigned_abs().min(100) {
                    all.extend_from_slice(&bytes);
                }
                self.write_pty(all);
            }
        } else {
            self.term.lock().scroll_display(Scroll::Delta(lines));
        }
        cx.notify();
    }

    // ───────────────────────── Links ─────────────────────────

    /// Walk up and down along wraps from this row to recover the whole logical line (at most 50 rows each way).
    /// There are two kinds of wraps: the terminal's own (WRAPLINE flag at line end) and the program's (real newline + indent, no flag; Claude Code's
    /// reply body looks like this; see `links::hard_wrap_indent`). For the latter the leading indent of continuation rows is stripped so path text joins up
    fn logical_rows(term: &Term<Listener>, line: Line) -> Vec<Row> {
        let top = term.topmost_line();
        let bottom = term.bottommost_line();
        let cols = term.columns();
        let row_cells = |l: Line| -> Vec<Cell> {
            (0..cols)
                .map(|c| {
                    let cell = &term.grid()[l][Column(c)];
                    if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                        return Cell::new("", 0);
                    }
                    let mut s = cell.c.to_string();
                    if let Some(zw) = cell.zerowidth() {
                        s.extend(zw.iter());
                    }
                    Cell::new(s, if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 })
                })
                .collect()
        };
        let soft = |l: Line| term.grid()[l][Column(cols - 1)].flags.contains(Flags::WRAPLINE);
        // does row `l` continue on row `l + 1`?
        let joined = |l: Line| soft(l) || links::hard_wrap_indent(&row_cells(l), &row_cells(l + 1)).is_some();
        let mut start = line;
        for _ in 0..MAX_WRAP_ROWS {
            if start <= top || !joined(start - 1) {
                break;
            }
            start = start - 1;
        }
        let mut end = line;
        for _ in 0..MAX_WRAP_ROWS {
            if end >= bottom || !joined(end) {
                break;
            }
            end = end + 1;
        }
        let mut rows = Vec::new();
        let mut prev: Option<Vec<Cell>> = None;
        let mut l = start;
        while l <= end {
            let mut cells = row_cells(l);
            if let Some(p) = &prev {
                if !soft(l - 1) {
                    if let Some(n) = links::hard_wrap_indent(p, &cells) {
                        links::blank_indent(&mut cells, n);
                    }
                }
            }
            prev = Some(row_cells(l));
            rows.push(Row { y: l.0, cells });
            l = l + 1;
        }
        rows
    }

    /// ⌘ hover: OSC 8 first, then URL / path (candidate paths are checked on disk, cached for 5 seconds)
    fn update_hover(&mut self, local: Point<Pixels>, _m: &Modifiers) {
        let (col, row) = self.cell_at(local);
        let cwd = self.cwd();
        let now = self.now_ms();
        let term = self.term.lock();
        let offset = term.grid().display_offset() as i32;
        let line = Line(row as i32 - offset);
        let rows_n = term.screen_lines();
        let to_view = |l: i32| -> Option<usize> {
            let r = l + offset;
            (r >= 0 && (r as usize) < rows_n).then_some(r as usize)
        };
        // OSC 8: consecutive cells with the same hyperlink id
        if let Some(h) = term.grid()[line][Column(col)].hyperlink() {
            let target = match osc8_target(h.uri()) {
                Some(Osc8Target::Url(u)) => Some(LinkTarget::Url(u)),
                Some(Osc8Target::File(p)) => Some(LinkTarget::Path(p)),
                None => None,
            };
            drop(term);
            self.hover = target.map(|target| HoverLink { segments: self.osc8_segments(row, &h), target });
            return;
        }
        let rows = Self::logical_rows(&term, line);
        drop(term);
        let mut offset_cells = 0;
        let mut hit = None;
        for r in &rows {
            if r.y == line.0 {
                let mut h = offset_cells + col;
                if col > 0 && r.cells.get(col).map(|c| c.width == 0).unwrap_or(false) {
                    h -= 1;
                }
                hit = Some(h);
                break;
            }
            offset_cells += r.cells.len();
        }
        let Some(hit) = hit else {
            self.hover = None;
            return;
        };
        let found = row_links(&rows).into_iter().find(|l| hit >= l.start_cell && hit < l.start_cell + l.cells);
        let Some(l) = found else {
            self.hover = None;
            return;
        };
        let target = match l.kind {
            LinkKind::Url => LinkTarget::Url(l.text.clone()),
            LinkKind::Path => {
                let (path, _, _) = links::parse_path_text(&l.text);
                // The agent writes relative paths against its own working directory, which the shell never hears about
                // when it changes (#300): the shell's directory first, then the session's latest one
                let session = self.session_cwd(now);
                let bases: Vec<&str> = std::iter::once(cwd.as_str()).chain(session.as_deref()).collect();
                let cache = &mut self.exist_cache;
                let abs = links::resolve_with_bases(&path, &bases, |p| {
                    cache.existing(&[p.to_string()], now, makit_core::paths::paths_exist).first().copied().unwrap_or(false)
                });
                if l.verify {
                    let ok = cache.existing(std::slice::from_ref(&abs), now, makit_core::paths::paths_exist);
                    if !ok.first().copied().unwrap_or(false) {
                        self.hover = None;
                        return;
                    }
                }
                LinkTarget::Path(abs)
            }
        };
        // Cells covered by the link → row spans in the viewport (across wraps)
        let cols = self.size.cols as usize;
        let mut segments = Vec::new();
        let start_y = rows[0].y;
        let (s, e) = (l.start_cell, l.start_cell + l.cells - 1);
        for (i, r) in rows.iter().enumerate() {
            let (rs, re) = (i * cols, i * cols + cols - 1);
            if e < rs || s > re {
                continue;
            }
            if let Some(vr) = to_view(start_y + i as i32) {
                let (mut a, b) = (s.max(rs) - rs, e.min(re) - rs);
                // the indent of a program-wrapped continuation row is blanked: start the underline after it
                while a < b && r.cells.get(a).map(|c| c.width == 0 && c.chars.is_empty()).unwrap_or(false) {
                    a += 1;
                }
                segments.push((vr, a, b));
            }
        }
        self.hover = Some(HoverLink { segments, target });
    }

    /// The directory the session's agent works in now, from its session file; re-read at most every 5 seconds
    fn session_cwd(&mut self, now: f64) -> Option<String> {
        if let Some((at, v)) = &self.session_cwd {
            if now - at <= links::EXIST_TTL_MS {
                return v.clone();
            }
        }
        let v = self.spec.session_id.as_deref().and_then(makit_core::pty_prep::session_last_cwd);
        self.session_cwd = Some((now, v.clone()));
        v
    }

    fn osc8_segments(&self, row: usize, h: &alacritty_terminal::term::cell::Hyperlink) -> Vec<(usize, usize, usize)> {
        let term = self.term.lock();
        let offset = term.grid().display_offset() as i32;
        let cols = term.columns();
        let mut segs = Vec::new();
        for r in 0..term.screen_lines() {
            let line = Line(r as i32 - offset);
            let mut run: Option<(usize, usize)> = None;
            for c in 0..cols {
                let same = term.grid()[line][Column(c)].hyperlink().map(|x| x.id() == h.id()).unwrap_or(false);
                match (&mut run, same) {
                    (Some((_, e)), true) => *e = c,
                    (None, true) => run = Some((c, c)),
                    (Some((s, e)), false) => {
                        segs.push((r, *s, *e));
                        run = None;
                    }
                    (None, false) => {}
                }
            }
            if let Some((s, e)) = run {
                segs.push((r, s, e));
            }
        }
        let _ = row;
        segs
    }

    fn open_link(&mut self, target: &LinkTarget, cx: &mut Context<Self>) {
        match target {
            LinkTarget::Url(u) => cx.open_url(u),
            LinkTarget::Path(p) => {
                // Files open in the default program, directories in Finder (open_path expands ~ and errors when the path is gone).
                // A failure must be visible (#348): it used to be one log line, so a click that did nothing just got repeated
                // (the log shows the same path clicked twice within 3 s)
                let p = p.clone();
                cx.spawn(async move |_this, cx| {
                    let result = cx.background_executor().spawn(async move { makit_core::paths::open_path(p, false) }).await;
                    if let Err(e) = result {
                        log::warn!(target: "terminal", "failed to open the link: {e}");
                        let _ = cx.update(|cx| crate::overlays::show_toast(e, crate::overlays::toast::OPEN_LINK_FAIL, cx));
                    }
                })
                .detach();
            }
        }
    }

    // ───────────────────────── Double-click word selection ─────────────────────────

    /// ① A definite link is selected whole (may span rows, path without `:line:col`) → ② CJK text selects one word via system segmentation → ③ the reference terminal's separators
    fn select_word(&mut self, col: usize, row: usize, p: AlacPoint, local: Point<Pixels>) {
        let side = self.side_at(local);
        let mut term = self.term.lock();
        let rows = Self::logical_rows(&term, p.line);
        let cols = term.columns();
        let span = |start_col: usize, start_line: i32, len: usize| {
            let start = AlacPoint::new(Line(start_line), Column(start_col));
            let flat_end = start_col + len.max(1) - 1;
            let end = AlacPoint::new(Line(start_line + (flat_end / cols) as i32), Column(flat_end % cols));
            let mut sel = Selection::new(SelectionType::Simple, start, Side::Left);
            sel.update(end, Side::Right);
            sel
        };
        if let Some((c, l, len)) = link_selection_at(&rows, col, p.line.0) {
            term.selection = Some(span(c, l, len));
            return;
        }
        if let Some(here) = rows.iter().find(|r| r.y == p.line.0) {
            if let Some((c, len)) = cjk_word_range(&here.cells, col, &segment::segment_words) {
                term.selection = Some(span(c, p.line.0, len));
                return;
            }
        }
        let _ = row;
        term.selection = Some(Selection::new(SelectionType::Semantic, p, side));
    }
}

// ── IME: committed Chinese text comes through here, pinyin composition (marked text) is drawn at the cursor ──
impl EntityInputHandler for TerminalView {
    fn text_for_range(&mut self, _: Range<usize>, _: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_text.as_ref().map(|t| 0..t.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked_text = None;
        cx.notify();
    }

    /// Commit: send the final text this one time only (invariant 9)
    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.marked_text = None;
        if !text.is_empty() {
            self.write_user_cx(text.as_bytes().to_vec(), cx);
        }
        cx.notify();
    }

    /// Intermediate composition state: draw only, don't send
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = if new_text.is_empty() { None } else { Some(new_text.to_string()) };
        cx.notify();
    }

    fn bounds_for_range(&mut self, _: Range<usize>, element_bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        // The candidate window sits right at the cursor
        let term = self.term.lock();
        let c = term.grid().cursor.point;
        let offset = term.grid().display_offset() as i32;
        let row = (c.line.0 + offset).max(0) as f32 - self.row_shift() as f32;
        Some(Bounds::new(
            point(element_bounds.origin.x + self.cell_w * c.column.0 as f32, element_bounds.origin.y + self.line_h * row),
            size(self.cell_w, self.line_h),
        ))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}

/// Whether the terminal context menu opens and with which items (same as the terminal branch of Tauri App.tsx paneMenuItems):
/// it only acts on selected text; no selection, no menu (an empty box is worse). The selection is captured at right-click time (focus leaves the terminal once the menu opens and it may be cleared)
pub fn terminal_menu(selection: Option<&str>) -> Option<(String, String)> {
    // An empty string is not a selection (xterm returns this when it has no selection); pure whitespace was really selected and can still be copied
    selection.filter(|s| !s.is_empty()).map(|_| (ts!("common.copy"), ts!("terminal.menu.search_selection")))
}

#[cfg(test)]
mod menu_tests {
    use super::terminal_menu;

    #[test]
    fn right_click_menu_only_with_selection() {
        assert_eq!(terminal_menu(None), None);
        assert_eq!(terminal_menu(Some("")), None, "空选区不弹");
        assert_eq!(terminal_menu(Some("   ")), Some(("复制".to_string(), "搜索选中内容".to_string())), "空白也是用户选的内容，照样可以复制");
        assert_eq!(terminal_menu(Some("error: foo")), Some(("复制".to_string(), "搜索选中内容".to_string())));
    }
}

#[cfg(test)]
mod wrap_link_tests {
    use alacritty_terminal::index::Line;
    use alacritty_terminal::term::{Config, Term};
    use alacritty_terminal::vte::ansi::Processor;
    use futures::channel::mpsc::unbounded;

    use super::super::links::row_links;
    use super::super::{Listener, TermSize};
    use super::TerminalView;

    fn links_after(cols: usize, bytes: &str) -> Vec<(String, (usize, i32), (usize, i32))> {
        links_from(cols, bytes, 0)
    }

    /// The links of the logical row that contains screen row `from`
    fn links_from(cols: usize, bytes: &str, from: i32) -> Vec<(String, (usize, i32), (usize, i32))> {
        let (tx, _rx) = unbounded();
        let mut term = Term::new(Config::default(), &TermSize { cols, rows: 10 }, Listener(tx));
        let mut p: Processor = Processor::new();
        p.advance(&mut term, bytes.as_bytes());
        let rows = TerminalView::logical_rows(&term, Line(from));
        row_links(&rows).into_iter().map(|l| (l.text, l.start, l.end)).collect()
    }

    /// Links the terminal itself wrapped (soft wrap, `WRAPLINE`) are one link across the rows, including a wide
    /// character that does not fit in the last column. A regression here shows up as a path that is underlined on
    /// one row only and opens the wrong thing when clicked on the other
    #[test]
    fn soft_wrapped_links_span_the_rows() {
        let only = |cols: usize, text: &str| -> (String, (usize, i32), (usize, i32)) {
            links_after(cols, text).into_iter().find(|l| l.0.len() > 8).expect("a link")
        };
        assert_eq!(only(20, "see ~/docs/issue/88-abc.md ok"), ("~/docs/issue/88-abc.md".to_string(), (4, 0), (5, 1)));
        assert_eq!(only(20, "see https://example.com/a/b/c/d.html ok").1, (4, 0));
        let cjk = "see ~/docs/issue/88-【方案中】存储模式.md ok";
        for cols in [19, 20] {
            let (text, start, end) = only(cols, cjk);
            assert_eq!(text, "~/docs/issue/88-【方案中】存储模式.md", "cols = {cols}");
            assert_eq!((start, end.1), ((4, 0), 2), "cols = {cols}: starts on row 0 and ends on row 2");
        }
    }

    /// Claude Code's own wrapping: the first row is filled to the last column, a real newline follows, and the rest
    /// is indented by two spaces. The path must be one link whichever of the rows the mouse is over
    #[test]
    fn a_path_the_program_wrapped_is_one_link_from_either_row() {
        let text = "  see ~/docs/issue/88-abc\r\n  def-ghi.md ok";
        for from in [0, 1] {
            let l = links_from(25, text, from).into_iter().find(|l| l.0.len() > 12).expect("a link");
            assert_eq!(l, ("~/docs/issue/88-abcdef-ghi.md".to_string(), (6, 0), (11, 1)), "from row {from}");
        }
        // not glued: the first row is not flush with the edge
        let apart = links_from(26, "  see ~/docs/issue/88-abc\r\n  def-ghi.md ok", 1);
        assert!(apart.iter().all(|l| l.0 != "~/docs/issue/88-abcdef-ghi.md"), "{apart:?}");
    }
}
