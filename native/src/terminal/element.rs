//! The terminal's paint element: in prepaint it first resizes to the measured area (takes effect the same frame, no blank frame, #203), then locks the Term once,
//! snapshots the visible area into background rects + text runs + selection / search highlights / link underlines / cursor / scrollbar, draws them in paint, and attaches mouse listeners.
//!
//! Visual values follow the Tauri version (App.css / TerminalManager.ts / xterm 6.1 defaults):
//! - Font: matches the reference product (see `fonts.rs`) -- JetBrains Mono 13px, CJK fixed by system language to PingFang SC / TC / Hiragino Sans
//! - Cell: width = floor(advance × scale) / scale, height = ceil((ascent + descent) × scale) / scale (xterm's device-pixel rounding,
//!   so the column count matches the Tauri version in the same window)
//! - Selection: theme `--selection-bg` (unfocused `--selection-bg-inactive`), drawn under the text
//! - Cursor: block, fg color, 600ms blink, the character inside the block uses the background color; unfocused draws a hollow box; programs can switch it to a bar / underline (1px)
//! - Scrollbar: 14px wide, square corners, thumb fg × 0.2 (hover 0.4, drag 0.5), length capped at 1/4 of the track, min 20, fades out over 300ms after 900ms idle
//! - Minimum contrast 4.5, computed against each cell's actual background (search highlight included); dim is halved and then mixed 50% into the background

use crate::ts;
use gpui::{
    fill, outline, point, px, relative, size, App, BorderStyle, Bounds, CursorStyle, DispatchPhase, Element, ElementId,
    ElementInputHandler, Entity, Font, FontFallbacks, FontStyle, FontWeight, GlobalElementId, Hitbox, HitboxBehavior,
    Hsla, InspectorElementId, IntoElement, LayoutId, ModifiersChangedEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollWheelEvent, ShapedLine, SharedString, StrikethroughStyle, Style, TextRun, UnderlineStyle, Window,
};

use std::sync::OnceLock;

use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor};

use super::contrast::cell_fg;
use super::palette::TermColors;
use super::scrollbar::SCROLLBAR_W;
use super::{fonts, TerminalView, FONT_STACK};

pub(super) struct TerminalElement {
    pub(super) view: Entity<TerminalView>,
}

impl IntoElement for TerminalElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

struct TextLine {
    origin: Point<Pixels>,
    line: ShapedLine,
}

pub struct Frame {
    hitbox: Hitbox,
    rects: Vec<(Bounds<Pixels>, Hsla)>,
    /// Drawn above the text: search outlines
    outlines: Vec<(Bounds<Pixels>, Hsla)>,
    lines: Vec<TextLine>,
    /// Cursor: box + color + whether solid; the character inside a solid block cursor (redrawn in the background color)
    cursor: Option<(Bounds<Pixels>, Hsla, bool)>,
    cursor_text: Option<TextLine>,
    marked: Option<(Point<Pixels>, ShapedLine)>,
    scrollbar: Option<(Bounds<Pixels>, Hsla)>,
    line_h: Pixels,
    cursor_style: CursorStyle,
    animating: bool,
}

/// A contiguous run of characters with the same style and width
struct Run {
    col: usize,
    cells: usize,
    wide: bool,
    text: String,
    fg: u32,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

impl Run {
    fn same_style(&self, fg: u32, bold: bool, italic: bool, underline: bool, strike: bool, wide: bool) -> bool {
        self.fg == fg && self.bold == bold && self.italic == italic && self.underline == underline && self.strike == strike && self.wide == wide
    }
}

/// While an input method is composing (marked text), the preedit is painted over the cursor cell. Dim text to the
/// right of the cursor on the same row is a program's ghost text (a suggested prompt, a shell autosuggestion): it
/// would show through next to the preedit and read as overlapping it, so it is not drawn until the composition ends.
fn hidden_under_preedit(composing_at: Option<(i32, usize)>, row: i32, col: usize, dim: bool) -> bool {
    match composing_at {
        Some((cursor_row, cursor_col)) => dim && row == cursor_row && col >= cursor_col,
        None => false,
    }
}

#[cfg(test)]
mod preedit_tests {
    use super::hidden_under_preedit;

    // Why a separate test: the overlap is only visible with a real input method, which synthetic events cannot drive,
    // so the decision is kept as a pure function. Wrong = a pinyin preedit drawn on top of a grey suggestion.
    #[test]
    fn only_dim_cells_right_of_the_cursor_on_its_row_are_hidden_while_composing() {
        let at = Some((5, 10));
        assert!(hidden_under_preedit(at, 5, 10, true), "ghost text starts at the cursor cell");
        assert!(hidden_under_preedit(at, 5, 40, true), "and runs to the right");
        assert!(!hidden_under_preedit(at, 5, 9, true), "dim text left of the cursor stays");
        assert!(!hidden_under_preedit(at, 4, 12, true), "other rows stay");
        assert!(!hidden_under_preedit(at, 5, 12, false), "normal-brightness text stays (editing mid-line)");
    }

    #[test]
    fn nothing_is_hidden_when_not_composing() {
        assert!(!hidden_under_preedit(None, 5, 12, true));
    }
}

fn hsla(v: u32) -> Hsla {
    gpui::rgb(v).into()
}

fn rgb_of(c: alacritty_terminal::vte::ansi::Rgb) -> u32 {
    ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32
}

/// Cell color → actual color: colors changed by the program via OSC take priority, otherwise the theme palette. Returns (color, is a dim variant)
fn resolve(color: AnsiColor, overrides: &Colors, c: &TermColors, bold: bool) -> (u32, bool) {
    match color {
        AnsiColor::Spec(rgb) => (rgb_of(rgb), false),
        AnsiColor::Indexed(i) => {
            // Bold 0–7 draws as the bright colors (xterm drawBoldTextInBrightColors is on by default)
            let i = if bold && i < 8 { i + 8 } else { i };
            (overrides[i as usize].map(rgb_of).unwrap_or_else(|| c.indexed(i)), false)
        }
        AnsiColor::Named(n) => {
            let mut idx = n as usize;
            if bold && idx < 8 {
                idx += 8;
            }
            if let Some(o) = overrides[idx] {
                return (rgb_of(o), false);
            }
            match n {
                NamedColor::Foreground | NamedColor::BrightForeground => (c.fg, false),
                NamedColor::Background => (c.bg, false),
                NamedColor::Cursor => (c.cursor, false),
                NamedColor::DimForeground => (c.fg, true),
                _ if idx < 16 => (c.ansi[idx], false),
                // Dim variants: from DimBlack on they map to ANSI 0..7
                _ => (c.ansi[(idx - NamedColor::DimBlack as usize).min(7)], true),
            }
        }
    }
}

static PICKED: OnceLock<SharedString> = OnceLock::new();

/// The monospace font actually in use (for the debug dump)
pub(super) fn picked_family() -> Option<SharedString> {
    PICKED.get().cloned()
}

/// The first loadable font in the stack (cached: picked only once per process)
fn font_family(window: &Window) -> SharedString {
    PICKED
        .get_or_init(|| {
            let ts = window.text_system();
            for f in FONT_STACK {
                // When resolve_font can't find a font it silently substitutes one from the default stack: it only counts as loaded if the returned family matches
                let id = ts.resolve_font(&gpui::font(*f));
                if ts.get_font_for_id(id).map(|got| got.family.as_ref() == *f).unwrap_or(false) {
                    return SharedString::from(*f);
                }
            }
            SharedString::from("Menlo")
        })
        .clone()
}

static CJK: OnceLock<Vec<String>> = OnceLock::new();

fn cjk_names() -> &'static Vec<String> {
    CJK.get_or_init(|| fonts::cjk_fallbacks(&fonts::system_preferred_languages()).into_iter().map(String::from).collect())
}

/// Monospace font for elsewhere in the UI (the reader view): the main font + the same CJK fallbacks as the terminal.
/// With only `font_family("Menlo")`, Chinese goes through the system's own fallback, which picks a different font with mismatched glyphs (#231)
pub(crate) fn text_font(window: &Window) -> Font {
    let mut f = gpui::font(font_family(window));
    f.fallbacks = Some(FontFallbacks::from_fonts(cjk_names().clone()));
    f
}

/// Terminal font and cell size at the current font size (device-pixel rounding like the reference terminal, see `fonts::cell_size`)
pub(super) fn metrics(window: &Window, font_size: f32) -> (Font, Pixels, Pixels) {
    let mut f = gpui::font(font_family(window));
    f.fallbacks = Some(FontFallbacks::from_fonts(cjk_names().clone()));
    let ts = window.text_system();
    let id = ts.resolve_font(&f);
    let fs = px(font_size);
    let scale = window.scale_factor().max(1.0);
    let adv = ts.advance(id, fs, 'W').map(|s| f32::from(s.width)).unwrap_or(font_size * 0.6);
    let asc = f32::from(ts.ascent(id, fs));
    let desc = f32::from(ts.descent(id, fs)).abs();
    // line_gap: GPUI doesn't expose it; JetBrains Mono's hhea lineGap is 0 anyway
    let (cell_w, line_h) = fonts::cell_size(adv, asc, desc, 0.0, scale);
    (f, px(cell_w), px(line_h))
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        let _stall = crate::stall::section("terminal-prepaint");
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let font_size = self.view.read(cx).font_size;
        let (base_font, cell_w, line_h) = metrics(window, font_size);
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        // Resize first (takes effect the same frame), then snapshot the content
        self.view.update(cx, |v, cx| v.layout(w, h, cell_w, line_h, cx));
        self.view.update(cx, |v, _| v.update_active_region());

        let now_ms = self.view.read(cx).now_ms();
        let scroll_geom = self.view.read(cx).scrollbar_geom(w, h);
        let view = self.view.read(cx);
        let focused = view.focus.is_focused(window);
        let marked_text = view.marked_text.clone();
        let colors = view.colors.clone();
        let hover = view.hover.clone();
        let blink_on = view.blink_on;
        let (rows, cols) = (view.size.rows as usize, view.size.cols as usize);
        let search_hits: Vec<_> = view.search.matches.clone();
        let search_current = view.search.current;
        let gutter_hover = view.gutter_hover;
        let slider_hover = view.slider_hover;
        let dragging = view.slider_drag.is_some();
        let mouse_mode_cursor = view.term.lock().mode().intersects(TermMode::MOUSE_MODE);
        let activity = view.scroll_activity;
        let term_arc = view.term.clone();
        // Reflow view: draw only the active region start..=end, shifted to the top of the element (the terminal view is always Whole, so everything below is unchanged)
        let region = match view.active_show {
            super::active_region::Show::Region(r) if view.active_only => Some(r),
            _ => None,
        };
        let in_region = |row: usize| region.map_or(true, |r| row >= r.start && row <= r.end);
        let ts = window.text_system().clone();
        let fs = px(font_size);

        let term = term_arc.lock();
        let content = term.renderable_content();
        let overrides = content.colors;
        let offset = content.display_offset as i32;
        let composing_at = marked_text.is_some().then(|| (content.cursor.point.line.0 + offset, content.cursor.point.column.0));
        let origin = match region {
            Some(r) => point(bounds.origin.x, bounds.origin.y - line_h * r.start as f32),
            None => bounds.origin,
        };
        let cell_rect = |col: usize, row: usize, n: usize| {
            Bounds::new(point(origin.x + cell_w * col as f32, origin.y + line_h * row as f32), size(cell_w * n as f32, line_h))
        };

        // ── Search hits → per-cell background override (contrast is computed against it) + outlines ──
        let mut bg_override: Vec<Option<u32>> = vec![None; rows * cols];
        let mut outlines: Vec<(Bounds<Pixels>, Hsla)> = Vec::new();
        let view_top = -offset;
        let view_bottom = view_top + rows as i32 - 1;
        for (i, m) in search_hits.iter().enumerate() {
            let (s, e) = (*m.start(), *m.end());
            if e.line.0 < view_top || s.line.0 > view_bottom {
                continue;
            }
            let active = Some(i) == search_current;
            let (bg, border) =
                if active { (colors.active_match_bg, colors.active_match_border) } else { (colors.match_bg, colors.match_border) };
            for line in s.line.0.max(view_top)..=e.line.0.min(view_bottom) {
                let row = (line + offset) as usize;
                let from = if line == s.line.0 { s.column.0 } else { 0 };
                let to = if line == e.line.0 { e.column.0 } else { cols - 1 };
                for c in from..=to.min(cols - 1) {
                    bg_override[row * cols + c] = Some(bg);
                }
                outlines.push((cell_rect(from, row, to.min(cols - 1) + 1 - from), hsla(border)));
            }
        }
        // ── Link hovered with ⌘: underline ──
        let mut link_mask = vec![false; rows * cols];
        if let Some(h) = &hover {
            for &(r, a, b) in &h.segments {
                for c in a..=b.min(cols.saturating_sub(1)) {
                    if r < rows {
                        link_mask[r * cols + c] = true;
                    }
                }
            }
        }

        let mut rects: Vec<(Bounds<Pixels>, Hsla)> = Vec::new();
        let mut runs_by_row: Vec<Vec<Run>> = (0..rows).map(|_| Vec::new()).collect();
        // Background rects: merge adjacent same-color cells within a row
        let mut bg_run: Option<(usize, usize, usize, u32)> = None; // row, col, n, color
        let flush_bg = |r: &mut Option<(usize, usize, usize, u32)>, rects: &mut Vec<(Bounds<Pixels>, Hsla)>| {
            if let Some((row, col, n, c)) = r.take() {
                rects.push((cell_rect(col, row, n), hsla(c)));
            }
        };

        for cell in content.display_iter {
            let row_i = cell.point.line.0 + offset;
            let col = cell.point.column.0;
            if row_i < 0 || row_i as usize >= rows || col >= cols || !in_region(row_i as usize) {
                continue;
            }
            let row = row_i as usize;
            let flags = cell.flags;
            let bold = flags.contains(Flags::BOLD);
            let (mut fg, mut fg_dim) = resolve(cell.fg, overrides, &colors, bold);
            let (mut bg, _) = resolve(cell.bg, overrides, &colors, false);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
                fg_dim = false;
            }
            if let Some(o) = bg_override[row * cols + col] {
                bg = o;
            }
            if bg != colors.bg {
                match &mut bg_run {
                    Some((r, c, n, color)) if *r == row && *c + *n == col && *color == bg => *n += 1,
                    _ => {
                        flush_bg(&mut bg_run, &mut rects);
                        bg_run = Some((row, col, 1, bg));
                    }
                }
            }
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN) {
                continue;
            }
            let wide = flags.contains(Flags::WIDE_CHAR);
            let dim = fg_dim || flags.contains(Flags::DIM);
            if hidden_under_preedit(composing_at, row_i, col, dim) {
                continue;
            }
            let fg_rgb = cell_fg(bg, fg, dim, cell.c);
            let italic = flags.contains(Flags::ITALIC);
            let underline = flags.intersects(Flags::ALL_UNDERLINES) || link_mask[row * cols + col];
            let strike = flags.contains(Flags::STRIKEOUT);
            let runs = &mut runs_by_row[row];
            let width = if wide { 2 } else { 1 };
            let extend = match runs.last() {
                Some(r) => r.col + r.cells == col && r.same_style(fg_rgb, bold, italic, underline, strike, wide),
                None => false,
            };
            if cell.c == ' ' && !extend && !underline {
                continue; // a space doesn't start a new run
            }
            if extend {
                let r = runs.last_mut().unwrap();
                r.text.push(cell.c);
                r.cells += width;
            } else {
                runs.push(Run { col, cells: width, wide, text: cell.c.to_string(), fg: fg_rgb, bold, italic, underline, strike });
            }
            if let Some(zw) = cell.zerowidth() {
                let r = runs.last_mut().unwrap();
                r.text.extend(zw.iter());
            }
        }
        flush_bg(&mut bg_run, &mut rects);

        // Selection (translucent, under the text)
        if let Some(sel) = content.selection {
            let color = if focused { colors.selection } else { colors.selection_inactive };
            let start_row = sel.start.line.0 + offset;
            let end_row = sel.end.line.0 + offset;
            for row in start_row.max(0)..=end_row.min(rows as i32 - 1) {
                if !in_region(row as usize) {
                    continue;
                }
                let (from, to) = if sel.is_block {
                    (sel.start.column.0.min(sel.end.column.0), sel.start.column.0.max(sel.end.column.0))
                } else {
                    (if row == start_row { sel.start.column.0 } else { 0 }, if row == end_row { sel.end.column.0 } else { cols - 1 })
                };
                if to >= from {
                    rects.push((cell_rect(from, row as usize, to.min(cols - 1) - from + 1), color));
                }
            }
        }

        // Cursor
        let cur = content.cursor;
        let cursor_row = cur.point.line.0 + offset;
        let mut cursor = None;
        let mut cursor_text = None;
        if cur.shape != CursorShape::Hidden && cursor_row >= 0 && (cursor_row as usize) < rows && cur.point.column.0 < cols && in_region(cursor_row as usize) {
            let row = cursor_row as usize;
            let ccell = &term.grid()[cur.point];
            let wide = ccell.flags.contains(Flags::WIDE_CHAR);
            let mut b = cell_rect(cur.point.column.0, row, if wide { 2 } else { 1 });
            let ccolor = overrides[NamedColor::Cursor as usize].map(rgb_of).unwrap_or(colors.cursor);
            if !focused {
                // Unfocused: hollow box (xterm cursorInactiveStyle defaults to outline)
                cursor = Some((b, hsla(ccolor), false));
            } else if blink_on {
                match cur.shape {
                    CursorShape::Beam => {
                        b.size.width = px(1.0);
                        cursor = Some((b, hsla(ccolor), true));
                    }
                    CursorShape::Underline => {
                        b.origin.y += line_h - px(1.0);
                        b.size.height = px(1.0);
                        cursor = Some((b, hsla(ccolor), true));
                    }
                    CursorShape::HollowBlock => cursor = Some((b, hsla(ccolor), false)),
                    _ => {
                        cursor = Some((b, hsla(ccolor), true));
                        // Redraw the character inside the block cursor in the background color (xterm cursorAccent defaults to the background)
                        if ccell.c != ' ' && !ccell.flags.contains(Flags::HIDDEN) {
                            let mut text = ccell.c.to_string();
                            if let Some(zw) = ccell.zerowidth() {
                                text.extend(zw.iter());
                            }
                            let run = TextRun {
                                len: text.len(),
                                font: base_font.clone(),
                                color: hsla(colors.bg),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let force = if wide { cell_w * 2.0 } else { cell_w };
                            let shaped = ts.shape_line(SharedString::from(text), fs, &[run], Some(force));
                            cursor_text = Some(TextLine { origin: b.origin, line: shaped });
                        }
                    }
                }
            }
        }
        let cursor_origin = (cursor_row >= 0)
            .then(|| point(origin.x + cell_w * cur.point.column.0 as f32, origin.y + line_h * cursor_row.max(0) as f32));
        drop(term);

        // Scrollbar (drawn only when there is scrollable content; showing / hiding only changes opacity)
        let mut animating = false;
        // Active-region mode shows no scrollback, so no scrollbar either (scrolling belongs to the outer composite view)
        let scroll_geom = if region.is_some() { None } else { scroll_geom };
        let scrollbar = scroll_geom.and_then(|g| {
            animating = activity.animating(now_ms);
            let op = if gutter_hover || dragging { 1.0 } else { activity.opacity(now_ms) };
            if op <= 0.0 {
                return None;
            }
            let a = if dragging { 0.5 } else if slider_hover { 0.4 } else { 0.2 };
            let mut c = hsla(colors.fg);
            c.a = a * op;
            Some((
                Bounds::new(point(origin.x + px(g.x), origin.y + px(g.slider_top)), size(px(SCROLLBAR_W), px(g.slider_h))),
                c,
            ))
        });

        // Text: shape run by run (shaping is cached, so the same text isn't reshaped next frame)
        let mut lines = Vec::new();
        for (row, runs) in runs_by_row.into_iter().enumerate() {
            for mut r in runs {
                if !r.underline {
                    let trimmed = r.text.trim_end_matches(' ').len();
                    r.text.truncate(trimmed);
                }
                if r.text.is_empty() {
                    continue;
                }
                let mut f: Font = base_font.clone();
                if r.bold {
                    f.weight = FontWeight::BOLD;
                }
                if r.italic {
                    f.style = FontStyle::Italic;
                }
                let color = hsla(r.fg);
                let run = TextRun {
                    len: r.text.len(),
                    font: f,
                    color,
                    background_color: None,
                    underline: r.underline.then_some(UnderlineStyle { thickness: px(1.0), color: Some(color), wavy: false }),
                    strikethrough: r.strike.then_some(StrikethroughStyle { thickness: px(1.0), color: Some(color) }),
                };
                let force = if r.wide { cell_w * 2.0 } else { cell_w };
                let shaped = ts.shape_line(SharedString::from(r.text), fs, &[run], Some(force));
                lines.push(TextLine { origin: point(origin.x + cell_w * r.col as f32, origin.y + line_h * row as f32), line: shaped });
            }
        }

        let marked = match (marked_text, cursor_origin) {
            (Some(t), Some(o)) => {
                let color = hsla(colors.fg);
                let run = TextRun {
                    len: t.len(),
                    font: base_font.clone(),
                    color,
                    background_color: Some(hsla(colors.bg)),
                    underline: Some(UnderlineStyle { thickness: px(1.0), color: Some(color), wavy: false }),
                    strikethrough: None,
                };
                Some((o, ts.shape_line(SharedString::from(t), fs, &[run], None)))
            }
            _ => None,
        };

        let cursor_style = if gutter_hover || dragging {
            CursorStyle::Arrow
        } else if hover.is_some() {
            CursorStyle::PointingHand
        } else if mouse_mode_cursor {
            CursorStyle::Arrow
        } else {
            CursorStyle::IBeam
        };

        // Self-check dump (MAKIT_NATIVE_DUMP): which grid rows this frame actually drew -- verifies the reflow view "draws only the active region"
        if std::env::var_os("MAKIT_NATIVE_DUMP").is_some() {
            let top = f32::from(origin.y);
            let mut drawn: Vec<usize> = lines.iter().map(|l| ((f32::from(l.origin.y) - top) / f32::from(line_h)).round() as usize).collect();
            drawn.sort_unstable();
            drawn.dedup();
            let y0 = lines.iter().map(|l| f32::from(l.origin.y) - f32::from(bounds.origin.y)).fold(f32::INFINITY, f32::min);
            self.view.update(cx, |v, _| v.dbg_drawn = format!("drawn_rows={drawn:?} first_line_y={:.1}", if y0.is_finite() { y0 } else { -1.0 }));
        }

        Frame { hitbox, rects, outlines, lines, cursor, cursor_text, marked, scrollbar, line_h, cursor_style, animating }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _stall = crate::stall::section("terminal-paint");
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.view.clone()), cx);
        window.set_cursor_style(frame.cursor_style, &frame.hitbox);
        let line_h = frame.line_h;

        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for (b, c) in &frame.rects {
                window.paint_quad(fill(*b, *c));
            }
            for l in &frame.lines {
                let _ = l.line.paint(l.origin, line_h, window, cx);
            }
            for (b, c) in &frame.outlines {
                window.paint_quad(outline(*b, *c, BorderStyle::Solid));
            }
            if let Some((b, c, solid)) = frame.cursor {
                if solid {
                    window.paint_quad(fill(b, c));
                } else {
                    window.paint_quad(outline(b, c, BorderStyle::Solid));
                }
            }
            if let Some(t) = &frame.cursor_text {
                let _ = t.line.paint(t.origin, line_h, window, cx);
            }
            if let Some((o, line)) = &frame.marked {
                let _ = line.paint(*o, line_h, window, cx);
            }
            if let Some((b, c)) = frame.scrollbar {
                window.paint_quad(fill(b, c));
            }
        });
        if frame.animating {
            // The scrollbar is still appearing / fading out: keep requesting frames
            window.request_animation_frame();
        }

        // Mouse: selection, links, scrollbar, mouse reporting, wheel
        let view = self.view.clone();
        let hitbox = frame.hitbox.clone();
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        window.on_mouse_event({
            let view = view.clone();
            let hitbox = hitbox.clone();
            move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                    return;
                }
                let local = ev.position - bounds.origin;
                // Right click: when the program has taken over the mouse, forward it (vim's right-click menu etc.); otherwise show a menu only for selected text (same as Tauri;
                // no selection, no menu -- an empty box is worse). The selection is captured at the moment of the right click: once the menu opens, focus leaves the terminal and it may get cleared
                if ev.button == gpui::MouseButton::Right {
                    let (reporting, selection) = view.update(cx, |v, _| (v.mouse_reporting(&ev.modifiers), v.selection_text()));
                    if !reporting {
                        if super::input::terminal_menu(selection.as_deref()).is_some() {
                            let text = selection.unwrap();
                            let v2 = view.clone();
                            crate::overlays::show_context_menu(ev.position, window, cx, move |_| {
                                vec![
                                    crate::overlays::MenuItem::action(ts!("common.copy"), {
                                        let t = text.clone();
                                        move |_, cx| {
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(t.clone()));
                                            crate::overlays::show_toast(ts!("common.copied"), crate::overlays::toast::COPY_OK, cx);
                                        }
                                    }),
                                    crate::overlays::MenuItem::action(ts!("terminal.menu.search_selection"), {
                                        let (t, v2) = (text.clone(), v2.clone());
                                        move |window, cx| {
                                            v2.update(cx, |v, _| window.focus(&v.focus));
                                            crate::overlays::find_in_terminal(Some(t.clone()), window, cx);
                                        }
                                    }),
                                ]
                            });
                        }
                        return;
                    }
                }
                view.update(cx, |v, cx| {
                    window.focus(&v.focus);
                    v.mouse_down(ev.button, local, w, h, ev.click_count, &ev.modifiers, cx)
                });
            }
        });
        window.on_mouse_event({
            let view = view.clone();
            move |ev: &MouseMoveEvent, phase, _window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let local = ev.position - bounds.origin;
                view.update(cx, |v, cx| v.mouse_move(local, w, h, ev.pressed_button, &ev.modifiers, cx));
            }
        });
        window.on_mouse_event({
            let view = view.clone();
            move |ev: &MouseUpEvent, phase, _window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let local = ev.position - bounds.origin;
                view.update(cx, |v, cx| v.mouse_up(ev.button, local, &ev.modifiers, cx));
            }
        });
        window.on_mouse_event({
            let view = view.clone();
            move |ev: &ScrollWheelEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                    return;
                }
                let local = ev.position - bounds.origin;
                view.update(cx, |v, cx| v.scroll_wheel(ev, local, cx));
            }
        });
        window.on_modifiers_changed({
            let view = view.clone();
            move |ev: &ModifiersChangedEvent, _window, cx| {
                view.update(cx, |v, cx| v.modifiers_changed(&ev.modifiers, cx));
            }
        });

        self.view.update(cx, |v, _| {
            // The viewport left the bottom (keyboard paging / thumb drag / wheel) = a person is scrolling: show the scrollbar; new output while pinned to the bottom doesn't count
            let off = v.term.lock().grid().display_offset();
            if off != v.last_display_offset {
                v.last_display_offset = off;
                if off > 0 {
                    let now = v.now_ms();
                    v.scroll_activity.ping(now);
                }
            }
            v.on_painted()
        });
    }
}
