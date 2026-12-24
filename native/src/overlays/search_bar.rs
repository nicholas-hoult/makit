//! **Appearance and input interaction** of the ⌘F in-terminal search bar (per App.tsx:2271-2322 + App.css `.terminal-search-*`).
//! The search itself (which terminal to search, how to highlight, result counts) belongs to package A (terminal), plugged in through this interface:
//!
//! ```ignore
//! // package A installs this once at startup
//! overlays::search_bar::set_hooks(SearchHooks {
//!     search: Rc::new(|term, dir, window, cx| { /* search for term in the current terminal; dir = Incremental / Next / Prev */ }),
//!     clear: Rc::new(|window, cx| { /* clear highlights */ }),
//!     anchor: Rc::new(|cx| /* the current pane's rect in the window, None if unavailable */ None),
//! }, cx);
//! // push once whenever results change (including the reset on tab switch); None = no results yet
//! overlays::search_bar::report_progress(Some(SearchProgress { index: 2, count: 17 }), cx);
//! ```
//! Without hooks installed the search bar still opens and accepts input, it just doesn't search (packages are developed in parallel).

use crate::ts;
use std::rc::Rc;

use gpui::{div, prelude::*, svg, App, Bounds, Context, Entity, EventEmitter, FocusHandle, Global, Pixels, Window};
// #277: the anchor-relative gaps (px(4.0)/px(8.0)) and the no-anchor fallback position are both design choices,
// not real measurements, so they follow the whole-interface scale; `b`/`vp.width` themselves stay untouched.
use crate::ui_scale::px;

use super::icons;
use super::search_count::{format_search_count, SearchProgress};
use super::style::*;
use super::text_input::{TextInput, TextInputEvent};
use crate::actions::overlays as act;
use crate::theme::ActiveTheme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchDir {
    /// On input change (find the first match from the current position)
    Incremental,
    Next,
    Prev,
}

#[derive(Clone)]
pub struct SearchHooks {
    pub search: Rc<dyn Fn(&str, SearchDir, &mut Window, &mut App)>,
    pub clear: Rc<dyn Fn(&mut Window, &mut App)>,
    /// The current pane's rect in window coordinates (the search bar sits at its top-right corner)
    pub anchor: Rc<dyn Fn(&App) -> Option<Bounds<Pixels>>>,
}

impl Global for SearchHooks {}

pub fn set_hooks(h: SearchHooks, cx: &mut App) {
    cx.set_global(h);
}

/// Package A pushes search progress (the equivalent of `onDidChangeResults`)
pub fn report_progress(p: Option<SearchProgress>, cx: &mut App) {
    if let Some(h) = super::host(cx) {
        let bar = h.read(cx).search_bar();
        if let Some(bar) = bar {
            bar.update(cx, |b, cx| {
                b.progress = p;
                cx.notify();
            });
        }
    }
}

pub enum SearchBarEvent {
    Close,
}

pub struct SearchBar {
    input: Entity<TextInput>,
    progress: Option<SearchProgress>,
}

impl EventEmitter<SearchBarEvent> for SearchBar {}

fn hooks(cx: &App) -> Option<SearchHooks> {
    cx.try_global::<SearchHooks>().cloned()
}

impl SearchBar {
    pub fn new(initial: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(ts!("search.placeholder_terminal"), cx));
        cx.subscribe_in(&input, window, |this, input, _: &TextInputEvent, window, cx| {
            let term = input.read(cx).text().to_string();
            if let Some(h) = hooks(cx) {
                if term.is_empty() {
                    (h.clear)(window, cx);
                } else {
                    (h.search)(&term, SearchDir::Incremental, window, cx);
                }
            }
            if term.is_empty() {
                this.progress = None;
            }
            cx.notify();
        })
        .detach();
        let bar = Self { input, progress: None };
        if let Some(t) = initial {
            bar.input.update(cx, |i, cx| i.set_text(t, cx));
        }
        bar.focus(window, cx);
        bar
    }

    /// ⌘F pressed again: focus and select all
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.input.read(cx).focus_handle(cx));
        self.input.update(cx, |i, cx| i.select_all_text(cx));
    }

    pub fn set_text(&self, t: String, cx: &mut App) {
        self.input.update(cx, |i, cx| i.set_text(t, cx));
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }

    fn go(&mut self, dir: SearchDir, window: &mut Window, cx: &mut Context<Self>) {
        let term = self.input.read(cx).text().to_string();
        if let (Some(h), false) = (hooks(cx), term.is_empty()) {
            (h.search)(&term, dir, window, cx);
        }
    }

    /// Close: clear highlights and the search term (Esc / ×)
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(h) = hooks(cx) {
            (h.clear)(window, cx);
        }
        cx.emit(SearchBarEvent::Close);
    }
}

use gpui::Focusable as _;

impl Render for SearchBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let term = self.input.read(cx).text().to_string();
        let count = format_search_count(&term, self.progress);
        let vp = window.viewport_size();
        // Pinned to the current pane's top-right corner (top+4, right+8); falls back to a fixed position when unavailable (top 12, right 24)
        let (top, right) = match hooks(cx).and_then(|h| (h.anchor)(cx)) {
            Some(b) => (b.top() + px(4.0), vp.width - b.right() + px(8.0)),
            None => (px(12.0), px(24.0)),
        };
        let btn = |id: &'static str, glyph: &'static str| {
            let (hover, fg) = (theme.bg_hover, theme.fg);
            div()
                .id(id)
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(RADIUS_SM))
                .text_size(px(12.0))
                .line_height(px(14.0))
                .text_color(theme.fg_muted)
                .cursor_pointer()
                .hover(move |s| s.bg(hover).text_color(fg))
                .child(glyph)
        };
        div()
            .id("terminal-search-bar")
            .key_context("Overlay TerminalSearch")
            .on_action(cx.listener(|this, _: &act::Dismiss, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &act::Confirm, window, cx| this.go(SearchDir::Next, window, cx)))
            .on_action(cx.listener(|this, _: &act::ConfirmReverse, window, cx| this.go(SearchDir::Prev, window, cx)))
            .occlude()
            .absolute()
            .top(top)
            .right(right)
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(8.0))
            .py(px(6.0))
            .bg(theme.bg_soft)
            .border_1()
            .border_color(theme.border)
            .rounded(px(RADIUS_MD))
            .shadow(vec![shadow(4.0, 16.0, theme.shadow)])
            .text_color(theme.fg_muted)
            .child(svg().path(icons::SEARCH).size(px(14.0)).flex_none().text_color(theme.fg_muted))
            .child(div().w(px(220.0)).px(px(4.0)).py(px(2.0)).text_size(px(12.0)).line_height(px(16.0)).text_color(theme.fg).flex().child(self.input.clone()))
            // Count: not rendered for an empty string (otherwise the gap leaves a seam); min-width 5ch, right-aligned, so buttons don't jump when the number changes
            .children(count.map(|c| div().text_size(px(11.0)).text_color(theme.fg_muted).min_w(px(33.0)).pl(px(2.0)).flex().justify_end().whitespace_nowrap().child(c)))
            .child(btn("search-prev", "↑").on_click(cx.listener(|this, _, window, cx| this.go(SearchDir::Prev, window, cx))))
            .child(btn("search-next", "↓").on_click(cx.listener(|this, _, window, cx| this.go(SearchDir::Next, window, cx))))
            .child(btn("search-close", "×").on_click(cx.listener(|this, _, window, cx| this.close(window, cx))))
    }
}
