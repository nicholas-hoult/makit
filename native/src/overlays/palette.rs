//! ⌘K command palette view (after `src/CommandPalette.tsx` + App.css `.palette*`). Pure logic is in `palette_logic`.
//!
//! Each open creates a new entity: query cleared, cursor back on the first item, filter bar collapsed, history re-read -- exactly what the TS version's
//! `useEffect([open])` reset. Filters / sort / collapsed groups / history are stored in `prefs.palette`.


use crate::tr;
use gpui::{
    div, prelude::*, relative, svg, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, HighlightStyle, Hsla, ScrollHandle, SharedString, StyledText, Transformation, Window,
};
// #277: no real coordinates in this file (vp.height is only ever used as a bare ratio, never wrapped in px), so
// every design size here follows the whole-interface scale.
use crate::ui_scale::px;

use super::palette_logic::*;
use super::style::*;
use super::text_input::{TextInput, TextInputEvent};
use super::{icons, session_ops, MenuItem};
use crate::actions::overlays as act;
use crate::state::AppState;
use crate::theme::{ActiveTheme, Theme};
use crate::workspace::model::Dir;

pub enum PaletteEvent {
    Close,
}

#[derive(Clone, Copy)]
enum Mode {
    Default,
    SplitRight,
    SplitDown,
}

pub struct PaletteView {
    state: Entity<AppState>,
    input: Entity<TextInput>,
    query: String,
    active: usize,
    filter_open: bool,
    filter: PaletteFilter,
    sort: SortKey,
    history: Vec<String>,
    collapsed: Vec<String>,
    /// Hover changes the highlight only after the mouse has really moved (when the palette pops up with the mouse resting on a row, it must not steal the keyboard cursor)
    mouse_moved: bool,
    scroll: ScrollHandle,
    scrollbar: Entity<crate::scrollbar::Scrollbar>,
    scroll_to_active: bool,
    /// #212/#D-2134: "content match" results, cached here once computed after the debounce; searching afresh on every keystroke takes 50-70ms on real data,
    /// which would make typing feel laggy if it sat on the render path, so the search itself runs once, CONTENT_DEBOUNCE_MS after typing stops
    content_matches: Vec<PaletteItem>,
    /// Incremented on every query change; when the debounce fires it checks this is still the current input, and drops the results if not (an old query's response must not overwrite a newer one)
    content_seq: u64,
}

/// How long after typing stops before content is actually searched (#D-2134): one search is 50-70ms on real data, laggy if run on every keystroke; with the debounce it's paid only once typing pauses
const CONTENT_DEBOUNCE_MS: u64 = 120;

impl EventEmitter<PaletteEvent> for PaletteView {}

impl PaletteView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(tr!("palette.placeholder"), cx));
        cx.subscribe(&input, |this, input, _: &TextInputEvent, cx| {
            this.query = input.read(cx).text().to_string();
            this.active = 0;
            this.scroll_to_active = true;
            this.schedule_content_search(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        window.focus(&input.focus_handle(cx));
        let scroll = ScrollHandle::new();
        let scrollbar = crate::scrollbar::Scrollbar::handle(&scroll, cx);
        let p = &state.read(cx).prefs.palette;
        Self {
            filter: PaletteFilter::from_json(p.filter.as_ref()),
            sort: SortKey::parse(p.sort.as_deref()),
            history: p.history.iter().take(MAX_HISTORY).cloned().collect(),
            collapsed: p.collapsed.clone(),
            state,
            input,
            query: String::new(),
            active: 0,
            filter_open: false,
            mouse_moved: false,
            scroll,
            scrollbar,
            scroll_to_active: true,
            content_matches: Vec::new(),
            content_seq: 0,
        }
    }

    /// For self-checks: the list's scroll handle and its scrollbar
    pub fn debug_scroll(&self) -> (ScrollHandle, Entity<crate::scrollbar::Scrollbar>) {
        (self.scroll.clone(), self.scrollbar.clone())
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }

    fn items(&self, cx: &App) -> Vec<PaletteItem> {
        let s = self.state.read(cx);
        let mut items = build_items(&s.sessions, &s.prefs.pinned_sessions, self.sort);
        // #212: a second, additive group of content matches, already computed (debounced, #D-2134) by
        // `schedule_content_search` -- never searched inline here, that cost (50-70ms on real data) must not
        // sit on every render.
        if !self.query.trim().is_empty() {
            items.extend(self.content_matches.iter().cloned());
        }
        items
    }

    /// #212/#D-2134/#D-2146: actually run the "content match" search, only [`CONTENT_DEBOUNCE_MS`] after typing stops, and even that one
    /// search itself (50-70ms single-threaded; about 15-20ms parallelized over this machine's 4 physical cores, see `search_index::Handle::search`)
    /// moves to a background thread, never occupying the main thread even once. It also keeps the cross-session index cache fresh (`ensure_fresh`: a full build the first time,
    /// afterwards only re-parsing sessions whose mtime changed)
    fn schedule_content_search(&mut self, cx: &mut Context<Self>) {
        self.content_seq += 1;
        let seq = self.content_seq;
        if self.query.trim().is_empty() {
            self.content_matches.clear();
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(CONTENT_DEBOUNCE_MS)).await;
            let Ok(Some((q, handle))) = this.update(cx, |this, cx| {
                if this.content_seq != seq {
                    return None; // more typing happened meanwhile, skip this search
                }
                let q = this.query.trim().to_string();
                let sessions: Vec<(String, i64)> = this.state.read(cx).sessions.iter().map(|m| (m.session_id.clone(), m.mtime)).collect();
                crate::search_index::ensure_fresh(sessions, cx);
                Some((q, crate::search_index::handle(cx)))
            }) else {
                return;
            };
            let hits = cx.background_executor().spawn(async move { handle.search(&q) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.content_seq != seq {
                    return; // more typing during these tens of ms of searching; these results are stale and must not overwrite newer ones
                }
                this.content_matches = hits.into_iter().filter_map(|(sid, hit)| this.state.read(cx).session(&sid).map(|meta| content_match_item(meta, &hit))).collect();
                cx.notify();
            });
        })
        .detach();
    }

    fn flat(&self, cx: &App) -> Vec<PaletteItem> {
        let items = self.items(cx);
        let filtered = filter_items(&items, &self.filter, &self.query, now());
        let groups = group_items(filtered, self.sort);
        visible_flat(&groups, &self.collapsed, &self.query).into_iter().cloned().collect()
    }

    // ---- Persistence ----

    fn save_filter(&mut self, cx: &mut Context<Self>) {
        let v = self.filter.to_json();
        self.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.palette.filter = Some(v)));
        self.active = 0;
        cx.notify();
    }

    fn set_sort(&mut self, k: SortKey, cx: &mut Context<Self>) {
        self.sort = k;
        self.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.palette.sort = Some(k.as_str().into())));
        cx.notify();
    }

    fn toggle_group(&mut self, g: String, cx: &mut Context<Self>) {
        if let Some(i) = self.collapsed.iter().position(|x| *x == g) {
            self.collapsed.remove(i);
        } else {
            self.collapsed.push(g);
        }
        let c = self.collapsed.clone();
        self.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.palette.collapsed = c));
        self.active = 0;
        cx.notify();
    }

    fn clear_history(&mut self, cx: &mut Context<Self>) {
        self.history.clear();
        self.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.palette.history.clear()));
        cx.notify();
    }

    // ---- Keyboard ----

    fn step(&mut self, delta: i32, cx: &mut Context<Self>) {
        let len = self.flat(cx).len();
        self.active = step_index(self.active, len, delta);
        self.scroll_to_active = true;
        cx.notify();
    }

    fn activate(&mut self, item: &PaletteItem, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let hist = push_history(&self.history, &self.query);
        self.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.palette.history = hist));
        cx.emit(PaletteEvent::Close);
        let sid = item.session_id.clone();
        // #212: a content match result doesn't resume the session; it jumps straight to the matching entry in the detail panel
        if item.item_type == CONTENT_MATCH_TYPE {
            super::open_detail_at(&sid, item.matched_item_id.clone(), window, cx);
            return;
        }
        match mode {
            Mode::Default => session_ops::open_session(&sid, window, cx),
            Mode::SplitRight => session_ops::open_session_split(&sid, Dir::V, window, cx),
            Mode::SplitDown => session_ops::open_session_split(&sid, Dir::H, window, cx),
        }
    }

    fn confirm(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(it) = self.flat(cx).get(self.active).cloned() {
            self.activate(&it, mode, window, cx);
        }
    }

    fn open_project_menu(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let roots = project_roots(&self.state.read(cx).sessions);
        let current = self.filter.project.clone();
        let this = cx.entity().downgrade();
        let pick = move |v: String| {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |p, cx| {
                    p.filter.project = v.clone();
                    p.save_filter(cx);
                });
            }
        };
        super::show_context_menu(ev.position(), window, cx, move |_| {
            let mut items = vec![MenuItem::action(tr!("palette.filter.all"), pick(String::new())).checked(current.is_empty())];
            for r in &roots {
                items.push(MenuItem::action(project_label(r).to_string(), pick(r.clone())).checked(*r == current));
            }
            items
        });
    }

    // ---- Rendering ----

    fn render_item(&self, it: &PaletteItem, idx: usize, q: &str, theme: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let active = idx == self.active;
        let accent_text = theme.var("--accent-text");
        // Match highlight: text color + weight, no background fill; on the cursor row use --fg + 700 instead (accent text on an accent background is unreadable)
        let mark = if active {
            HighlightStyle { color: Some(theme.fg), font_weight: Some(FontWeight::BOLD), ..Default::default() }
        } else {
            HighlightStyle { color: Some(accent_text), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() }
        };
        let hl = |text: &str| {
            let ranges = highlight_ranges(text, q);
            StyledText::new(text.to_string()).with_highlights(ranges.into_iter().map(|r| (r, mark)))
        };
        let dot_color = match it.status {
            // `attention`, not `warning` (#278): same colour as the sidebar's status badge for this state
            ItemStatus::Waiting => theme.attention,
            ItemStatus::Busy => theme.info,
            ItemStatus::Idle => mix_alpha(theme.fg_muted, 0.5),
            ItemStatus::Stopped => mix_alpha(theme.fg_muted, 0.3),
            ItemStatus::Archived => mix_alpha(theme.accent_alt, 0.6),
        };
        let dot = div().size(px(8.0)).rounded(px(4.0)).flex_none().bg(dot_color);
        let dot = if it.status == ItemStatus::Waiting {
            // waiting is the only state that "needs a human": an outer glow (no longer breathing: breathing redraws the whole window, see status_icon.rs #290)
            let ring = mix_alpha(theme.attention, 0.3);
            dot.border_2()
                .border_color(ring)
                .size(px(12.0))
                .rounded(px(6.0))
                .ml(px(-2.0))
                .mr(px(-2.0))
                .into_any_element()
        } else {
            dot.into_any_element()
        };
        let pill = (shows_status_pill(it.status) && !it.status_label.is_empty()).then(|| {
            let c = if it.status == ItemStatus::Waiting { theme.attention } else { theme.accent_alt };
            div()
                .text_size(px(10.0))
                .line_height(px(15.0))
                .px(px(7.0))
                .py(px(2.0))
                .rounded_full()
                .flex_none()
                .font_weight(FontWeight::MEDIUM)
                .bg(mix_alpha(c, 0.18))
                .text_color(c)
                .child(it.status_label.clone())
        });
        let item = it.clone();
        let hover_idx = idx;
        div()
            .id(SharedString::from(format!("pi-{}", it.id)))
            .relative()
            .flex()
            .items_center()
            .gap(px(8.0))
            .mx(px(6.0))
            .px(px(8.0))
            .py(px(5.0))
            .min_h(px(34.0))
            .rounded(px(RADIUS))
            .cursor_pointer()
            .text_size(px(13.0))
            .when(active, |d| {
                d.bg(theme.bg_active).child(
                    // Cursor left rail: a short vertical capsule, 2×16
                    div().absolute().left_0().top(px(0.0)).bottom(px(0.0)).flex().items_center().child(div().w(px(2.0)).h(px(16.0)).rounded(px(1.0)).bg(theme.accent)),
                )
            })
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if !this.mouse_moved {
                    this.mouse_moved = true;
                }
                if this.active != hover_idx {
                    this.active = hover_idx;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                let m = ev.modifiers();
                let mode = if m.platform && m.shift {
                    Mode::SplitDown
                } else if m.platform {
                    Mode::SplitRight
                } else {
                    Mode::Default
                };
                this.activate(&item, mode, window, cx);
            }))
            // Fixed-width 20px leading slot: status dot + ★, takes space even when empty, so titles share one straight left edge
            .child(
                div()
                    .w(px(20.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .child(dot)
                    .when(it.pinned, |d| d.child(div().text_size(px(9.0)).line_height(px(9.0)).text_color(theme.warning).child("★"))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .text_color(theme.fg)
                            .line_height(relative(1.35))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(hl(&it.title)),
                    )
                    .when(!it.subtitle.is_empty(), |d| {
                        d.child(
                            div()
                                .text_color(theme.fg_subtle)
                                .text_size(px(11.0))
                                .line_height(relative(1.3))
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(hl(&it.subtitle)),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .flex_none()
                    .children(pill)
                    .when(!it.hint.is_empty(), |d| {
                        d.child(div().text_color(theme.fg_subtle).text_size(px(11.0)).min_w(px(52.0)).flex().justify_end().child(it.hint.clone()))
                    }),
            )
            .into_any_element()
    }

    fn render_filter_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let label = |t: &str| {
            div().text_size(px(11.0)).text_color(theme.fg_subtle).mb(px(6.0)).font_weight(FontWeight::SEMIBOLD).child(t.to_string())
        };
        let row = |id: SharedString, checked: bool, radio: bool, glyph: Option<(&'static str, Hsla)>, text: &str| {
            let hover = theme.bg_hover;
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.0))
                .mx(px(-6.0))
                .px(px(6.0))
                .py(px(4.0))
                .rounded(px(RADIUS))
                .text_size(px(12.0))
                .text_color(theme.fg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(check_box(theme, checked, radio, 13.0))
                .when_some(glyph, |d, (g, c)| d.child(div().w(px(13.0)).flex_none().flex().justify_center().text_size(px(11.0)).text_color(c).child(g)))
                .child(text.to_string())
        };
        let section = || div().px(px(14.0)).py(px(12.0));
        let project_name = if self.filter.project.is_empty() { tr!("palette.filter.all").to_string() } else { project_label(&self.filter.project).to_string() };

        let time_rows = TimeFilter::ALL.map(|t| {
            row(SharedString::from(format!("ft-{}", t.as_str())), self.filter.time == t, true, None, &t.label())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filter.time = t;
                    this.save_filter(cx);
                }))
        });
        let status_rows = StatusKey::ALL.map(|k| {
            let c = match k {
                StatusKey::WaitingApproval | StatusKey::WaitingUser => theme.attention,
                StatusKey::Busy => theme.info,
                StatusKey::Archived => theme.accent_alt,
                _ => theme.fg_subtle,
            };
            row(SharedString::from(format!("fs-{}", k.as_str())), self.filter.status.contains(&k), false, Some((k.glyph(), c)), &k.label())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filter.toggle_status(k);
                    this.save_filter(cx);
                }))
        });
        let sort_rows = SortKey::ALL.map(|k| {
            row(SharedString::from(format!("fo-{}", k.as_str())), self.sort == k, true, None, &k.label()).on_click(cx.listener(move |this, _, _, cx| this.set_sort(k, cx)))
        });
        let (hover_bg, strong) = (theme.bg_hover, theme.border_strong);

        div()
            .id("palette-filter-panel")
            .w(px(240.0))
            .flex_none()
            .bg(theme.bg)
            .border_l_1()
            .border_color(theme.border)
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .child(
                div()
                    .h(px(48.0))
                    .flex_none()
                    .px(px(14.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme.border)
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("palette.filter.title"))
                    .child(icon_btn(theme, "filter-close", "×", 22.0).on_click(cx.listener(|this, _, _, cx| {
                        this.filter_open = false;
                        cx.notify();
                    }))),
            )
            .child(
                section().child(label(&tr!("palette.filter.project"))).child(
                    div()
                        .id("filter-project")
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .bg(theme.bg_soft)
                        .text_color(theme.fg)
                        .border_1()
                        .border_color(theme.border)
                        .rounded(px(RADIUS))
                        .px(px(6.0))
                        .py(px(5.0))
                        .text_size(px(12.0))
                        .cursor_pointer()
                        .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(project_name))
                        .child(div().text_color(theme.fg_subtle).child("▾"))
                        .on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.open_project_menu(ev, window, cx))),
                ),
            )
            .child(section().border_t_1().border_color(theme.border).child(label(&tr!("palette.filter.time"))).children(time_rows))
            .child(section().border_t_1().border_color(theme.border).child(label(&tr!("palette.filter.status"))).children(status_rows))
            .child(
                section()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(label(&tr!("palette.filter.tags")))
                    .child(row("f-pinned".into(), self.filter.pinned_only, false, None, &tr!("palette.filter.pinned_only")).on_click(cx.listener(|this, _, _, cx| {
                        this.filter.pinned_only = !this.filter.pinned_only;
                        this.save_filter(cx);
                    })))
                    .child(label(&tr!("sidebar.options.sort")).mt(px(12.0)))
                    .children(sort_rows),
            )
            .when(self.filter.has_filters(), |d| {
                d.child(
                    div()
                        .id("filter-clear")
                        .mx(px(14.0))
                        .my(px(12.0))
                        .px(px(12.0))
                        .py(px(6.0))
                        .flex()
                        .justify_center()
                        .bg(theme.bg_soft)
                        .border_1()
                        .border_color(theme.border)
                        .text_color(theme.fg)
                        .rounded(px(RADIUS))
                        .text_size(px(12.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg).border_color(strong))
                        .child(tr!("palette.filter.clear_all"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.filter.clear();
                            this.save_filter(cx);
                        })),
                )
            })
            .into_any_element()
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl Render for PaletteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _stall = crate::stall::section("palette-render");
        let theme = cx.theme().clone();
        let items = self.items(cx);
        let filtered = filter_items(&items, &self.filter, &self.query, now());
        let groups = group_items(filtered, self.sort);
        let flat_len = visible_flat(&groups, &self.collapsed, &self.query).len();
        if self.active >= flat_len {
            self.active = flat_len.saturating_sub(1);
        }
        let q = self.query.trim().to_string();
        let cap = max_per_group(&self.query);
        let has_filters = self.filter.has_filters();

        // body's children are one flat sequence (history / group headers / items), so ScrollHandle can scroll the cursor row into view by index
        let mut body: Vec<gpui::AnyElement> = Vec::new();
        let mut active_child = None;
        if self.query.is_empty() && !self.history.is_empty() {
            let chips = self.history.iter().enumerate().map(|(i, h)| {
                let h2 = h.clone();
                let (hover, strong, fg) = (theme.bg_hover, theme.border_strong, theme.fg);
                div()
                    .id(("hist", i))
                    .bg(theme.bg)
                    .border_1()
                    .border_color(theme.border)
                    .text_color(theme.fg_muted)
                    .px(px(10.0))
                    .py(px(3.0))
                    .text_size(px(11.0))
                    .rounded_full()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover).text_color(fg).border_color(strong))
                    .child(h.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.input.update(cx, |i, cx| i.set_text(h2.clone(), cx))))
            });
            body.push(
                div()
                    .py(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(14.0))
                            .pt(px(10.0))
                            .pb(px(4.0))
                            .text_size(px(11.0))
                            .text_color(theme.fg_subtle)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr!("palette.history"))
                            .child(
                                div()
                                    .id("hist-clear")
                                    .text_size(px(14.0))
                                    .px(px(4.0))
                                    .cursor_pointer()
                                    .hover({
                                        let fg = theme.fg;
                                        move |s| s.text_color(fg)
                                    })
                                    .child("×")
                                    .on_click(cx.listener(|this, _, _, cx| this.clear_history(cx))),
                            ),
                    )
                    .child(div().flex().flex_wrap().gap(px(6.0)).px(px(14.0)).pt(px(4.0)).pb(px(8.0)).children(chips))
                    .into_any_element(),
            );
        }
        if groups.is_empty() {
            let (hover, strong, fg) = (theme.bg_hover, theme.border_strong, theme.fg);
            body.push(
                div()
                    .pt(px(44.0))
                    .pb(px(48.0))
                    .px(px(16.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .child(if q.is_empty() {
                        div().text_color(theme.fg_muted).text_size(px(13.0)).child(tr!("palette.empty"))
                    } else if crate::search_index::is_building(cx) {
                        // #D-2134: the content index is still being built in the background, so "no match" would be false -- not truly none, just not done searching
                        div().text_color(theme.fg_muted).text_size(px(13.0)).child(tr!("palette.indexing"))
                    } else {
                        div()
                            .flex()
                            .text_color(theme.fg_muted)
                            .text_size(px(13.0))
                            .child(tr!("palette.no_match_before"))
                            .child(div().text_color(theme.var("--accent-text")).font_weight(FontWeight::SEMIBOLD).child(q.clone()))
                            .child(tr!("palette.no_match_after"))
                    })
                    // Filters persist across launches: if 「只看置顶」 (pinned only) was left on last time, this is the one place that should say so
                    .when(has_filters, |d| {
                        d.child(
                            div()
                                .id("empty-clear")
                                .border_1()
                                .border_color(theme.border)
                                .rounded_full()
                                .text_color(theme.fg_muted)
                                .px(px(12.0))
                                .py(px(4.0))
                                .text_size(px(11.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover).text_color(fg).border_color(strong))
                                .child(tr!("palette.filter.active_hint"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.filter.clear();
                                    this.save_filter(cx);
                                })),
                        )
                    })
                    .into_any_element(),
            );
        }
        let mut idx = 0;
        for g in &groups {
            let collapsed = self.collapsed.contains(&g.name);
            if !g.name.is_empty() {
                let name = g.name.clone();
                let (fg, hover) = (theme.fg, theme.bg_hover);
                let chevron = svg()
                    .path(icons::CHEVRON_RIGHT)
                    .size(px(9.0))
                    .text_color(theme.fg_subtle)
                    .with_transformation(Transformation::rotate(gpui::radians(if collapsed { 0.0 } else { std::f32::consts::FRAC_PI_2 })));
                body.push(
                    div()
                        .id(SharedString::from(format!("grp-{}", g.name)))
                        .mt(px(2.0))
                        .mx(px(6.0))
                        .px(px(8.0))
                        .pt(px(10.0))
                        .pb(px(4.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .rounded(px(RADIUS))
                        .text_size(px(11.0))
                        .text_color(theme.fg_subtle)
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(fg).bg(hover))
                        .child(div().w(px(12.0)).flex_none().flex().justify_center().child(chevron))
                        .child(g.name.clone())
                        .child(
                            div()
                                .ml_auto()
                                .bg(theme.bg_hover)
                                .text_color(theme.fg_subtle)
                                .px(px(7.0))
                                .py(px(1.0))
                                .rounded_full()
                                .text_size(px(10.0))
                                .font_weight(FontWeight::MEDIUM)
                                .child(g.items.len().to_string()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_group(name.clone(), cx)))
                        .into_any_element(),
                );
            }
            if collapsed {
                continue;
            }
            for it in g.items.iter().take(cap) {
                if idx == self.active {
                    active_child = Some(body.len());
                }
                let el = self.render_item(it, idx, &q, &theme, cx);
                body.push(el);
                idx += 1;
            }
        }
        if self.scroll_to_active {
            self.scroll_to_active = false;
            if let Some(c) = active_child {
                self.scroll.scroll_to_item(c);
            }
        }

        let vp = window.viewport_size();
        let accent_text = theme.var("--accent-text");
        let filter_btn = {
            let (hover, fg) = (theme.bg_hover, theme.fg);
            let open = self.filter_open;
            div()
                .id("palette-filter-btn")
                .flex()
                .items_center()
                .gap(px(5.0))
                .border_1()
                .rounded_full()
                .px(px(10.0))
                .py(px(4.0))
                .text_size(px(12.0))
                .line_height(px(12.0))
                .flex_none()
                .cursor_pointer()
                .map(|d| {
                    if open {
                        d.bg(theme.bg_active).text_color(accent_text).border_color(mix_alpha(theme.accent, 0.45))
                    } else {
                        d.border_color(theme.border).text_color(theme.fg_muted).hover(move |s| s.bg(hover).text_color(fg))
                    }
                })
                .child(svg().path(icons::FILTER).size(px(14.0)).text_color(if open { accent_text } else { theme.fg_muted }))
                .child(tr!("palette.filter.title"))
                .when(has_filters, |d| d.child(div().size(px(5.0)).rounded(px(3.0)).bg(theme.warning).flex_none()))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.filter_open = !this.filter_open;
                    cx.notify();
                }))
        };
        let footer_kbd = |k: &'static str| kbd(&theme, k, theme.fg_muted, 5.0).mr(px(4.0));
        let hint = |k: &'static str, t: &str| div().flex().items_center().child(footer_kbd(k)).child(t.to_string());

        div()
            .id("palette-backdrop")
            .key_context("Overlay CommandPalette")
            .absolute()
            .size_full()
            .bg(theme.scrim)
            .flex()
            .justify_center()
            .items_start()
            .pt(vp.height * 0.12)
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Close)))
            .on_action(cx.listener(|_, _: &act::Dismiss, _, cx| cx.emit(PaletteEvent::Close)))
            .on_action(cx.listener(|this, _: &act::SelectNext, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &act::SelectPrev, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &act::Confirm, window, cx| this.confirm(Mode::Default, window, cx)))
            .on_action(cx.listener(|this, _: &act::ConfirmSplitRight, window, cx| this.confirm(Mode::SplitRight, window, cx)))
            .on_action(cx.listener(|this, _: &act::ConfirmSplitDown, window, cx| this.confirm(Mode::SplitDown, window, cx)))
            .child(
                div()
                    .id("palette")
                    .occlude()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .flex()
                    .w(relative(0.9))
                    .max_w(px(if self.filter_open { 980.0 } else { 760.0 }))
                    .max_h(vp.height * 0.7)
                    .bg(theme.bg_soft)
                    .border_1()
                    .border_color(theme.border_strong)
                    .rounded(px(RADIUS_LG))
                    .shadow(vec![shadow(2.0, 6.0, theme.shadow), shadow(16.0, 48.0, theme.var("--shadow-strong"))])
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .h(px(48.0))
                                    .flex_none()
                                    .px(px(14.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .border_b_1()
                                    .border_color(theme.border)
                                    .child(svg().path(icons::SEARCH).size(px(16.0)).flex_none().text_color(theme.fg_subtle))
                                    .child(div().flex_1().min_w_0().text_size(px(15.0)).line_height(px(20.0)).text_color(theme.fg).child(self.input.clone()))
                                    .child(filter_btn)
                                    .child(icon_btn(&theme, "palette-close", "×", 22.0).on_click(cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Close)))),
                            )
                            .child(
                                // The scrollbar is a sibling of the scroll container, absolutely positioned (see the scrollbar.rs header)
                                div()
                                    .relative()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_h_0()
                                    .child(
                                        div()
                                            .id("palette-body")
                                            .flex_1()
                                            .min_h_0()
                                            .overflow_y_scroll()
                                            .track_scroll(&self.scroll)
                                            .pt(px(2.0))
                                            .pb(px(6.0))
                                            .children(body),
                                    )
                                    .child(self.scrollbar.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(14.0))
                                    .px(px(14.0))
                                    .py(px(8.0))
                                    .border_t_1()
                                    .border_color(theme.border)
                                    .text_size(px(11.0))
                                    .text_color(theme.fg_subtle)
                                    .child(hint("↑↓", &tr!("palette.hint.select")))
                                    .child(hint("↵", &tr!("palette.hint.open")))
                                    .child(hint("⌘↵", &tr!("palette.hint.split")))
                                    .child(hint("⌘⇧↵", &tr!("palette.hint.new_container")))
                                    .child(hint("Esc", &tr!("common.cancel")).ml_auto()),
                            ),
                    )
                    .when(self.filter_open, |d| d.child(self.render_filter_panel(&theme, cx))),
            )
    }
}
