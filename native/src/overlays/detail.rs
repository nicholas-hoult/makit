//! Session detail panel (after App.tsx:1667-1688, 2194-2252 + App.css `.detail-*` / `.msg-*`).
//! Slides in from the right, 50vw (max 720; user said 2026-09-29 the old 70vw/960 was too wide); closed by backdrop / 「关闭」 (Close) / **Esc** (#224: Tauri had no Esc).
//! The content is the #231 reading view: the `Item` list from `makit_core::transcript` (one view for claude / codex),
//! via GPUI's `list` (variable-height virtual list) laying out only visible items; while open the file is read incrementally every 300ms, new content shows at once.

use crate::ts;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{div, list, prelude::*, Context, Entity, EventEmitter, FocusHandle, FontWeight, ListAlignment, ListState, Window};
// #277: window.viewport_size() below is only ever used as a bare ratio, never wrapped in px -- every design
// size in this file follows the whole-interface scale, no exceptions.
use crate::ui_scale::px;
use makit_core::transcript::Item;
use makit_core::SessionMeta;

use super::detail_logic::subtitle;
use super::style::*;
use crate::actions::overlays as act;
use crate::theme::ActiveTheme;
use crate::transcript_view::feed::{poll, Poll};
use crate::transcript_view::logic::{list_ops, ListOp};
use crate::transcript_view::render::{render_item, Toggle};

pub enum DetailEvent {
    Close,
}

/// Old -> new uses `Bottom` alignment: while pinned to the bottom, appended content is followed by the view; once scrolled up it stays anchored, not pushed around.
/// New -> old uses `Top`: new content appears at the top
fn make_list(reversed: bool) -> ListState {
    ListState::new(0, if reversed { ListAlignment::Top } else { ListAlignment::Bottom }, px(600.0))
}

/// Poll interval for live follow (TRD §13.2: shows up within 300ms)
const POLL_MS: u64 = 300;

enum Load {
    Loading,
    Error(String),
    Ready,
}

pub struct DetailView {
    session: SessionMeta,
    load: Load,
    /// Items in read order (taken in reverse when showing new -> old)
    items: Rc<RefCell<Vec<Item>>>,
    /// Expanded collapsible items (Item id); kept across relayout / live appends
    expanded: Rc<RefCell<HashSet<String>>>,
    /// Default is old -> new, following the bottom (like a terminal); a button switches to new -> old, not persisted
    reversed: bool,
    list: ListState,
    scrollbar: Entity<crate::scrollbar::Scrollbar>,
    focus: FocusHandle,
    opened: std::time::Instant,
    /// Milliseconds the background thread spent on the first read of the file
    load_ms: f64,
    /// Message to scroll to and highlight when jumping here from a ⌘K content match (#212); consumed and cleared after the first load
    jump_to_item: Option<String>,
    highlighted_item: Option<String>,
}

impl EventEmitter<DetailEvent> for DetailView {}

impl DetailView {
    pub fn new(session: SessionMeta, jump_to_item: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        let id = session.session_id.clone();
        cx.spawn(async move |this, cx| {
            let first = cx
                .background_executor()
                .spawn(async move {
                    let t0 = std::time::Instant::now();
                    let mut reader = makit_core::sessions::open_transcript(&id).ok_or_else(|| ts!("detail.not_found", id = id))?;
                    let p = poll(&mut reader).map_err(|e| e.to_string())?;
                    Ok::<_, String>((Arc::new(Mutex::new(reader)), p, t0.elapsed().as_secs_f64() * 1000.0))
                })
                .await;
            let reader = match first {
                Ok((reader, p, load_ms)) => {
                    let _ = this.update(cx, |d, cx| {
                        d.load = Load::Ready;
                        d.load_ms = load_ms;
                        d.apply(p, true, cx);
                    });
                    reader
                }
                Err(e) => {
                    let _ = this.update(cx, |d, cx| {
                        d.load = Load::Error(e);
                        cx.notify();
                    });
                    return;
                }
            };
            loop {
                cx.background_executor().timer(Duration::from_millis(POLL_MS)).await;
                if this.update(cx, |_, _| ()).is_err() {
                    break; // panel closed
                }
                let r = reader.clone();
                let next = cx.background_executor().spawn(async move { poll(&mut r.lock().unwrap()) }).await;
                if let Ok(p) = next {
                    if !(p.changes.appended.is_empty() && p.changes.updated.is_empty() && !p.changes.reset) {
                        let _ = this.update(cx, |d, cx| d.apply(p, false, cx));
                    }
                }
            }
        })
        .detach();
        let list = make_list(false);
        // The list has 14px of padding above it (see render); the track must line up with the list viewport
        let scrollbar = cx.new(|_| crate::scrollbar::Scrollbar::new(crate::scrollbar::ScrollSource::List(list.clone())).with_inset_top(14.0));
        Self {
            session,
            load: Load::Loading,
            items: Rc::default(),
            expanded: Rc::default(),
            reversed: false,
            list,
            scrollbar,
            focus,
            opened: std::time::Instant::now(),
            load_ms: 0.0,
            jump_to_item,
            highlighted_item: None,
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// For self-test: (number of items read, number of expanded items)
    pub fn debug_state(&self) -> (usize, usize) {
        (self.items.borrow().len(), self.expanded.borrow().len())
    }

    /// For self-test: expand / collapse the first tool call (through the same `toggle` as a click); returns whether one was found
    pub fn debug_toggle_first_tool(&mut self, cx: &mut Context<Self>) -> bool {
        let id = self.items.borrow().iter().find(|i| matches!(i.kind, makit_core::transcript::ItemKind::ToolCall { .. })).map(|i| i.id.clone());
        match id {
            Some(id) => {
                self.toggle(&id, cx);
                true
            }
            None => false,
        }
    }

    /// Merge one poll result into the Item list and the `ListState`
    fn apply(&mut self, p: Poll, initial: bool, cx: &mut Context<Self>) {
        let prev_len = self.items.borrow().len();
        if !initial {
            self.scrollbar.update(cx, |s, _| s.content_changed());
        }
        let t_apply = std::time::Instant::now();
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
            self.list.reset(p.total);
            if let Some(id) = self.jump_to_item.take() {
                let ix = {
                    let items = self.items.borrow();
                    items.iter().position(|i| i.id == id).map(|r| if self.reversed { items.len() - 1 - r } else { r })
                };
                if let Some(ix) = ix {
                    self.highlighted_item = Some(id);
                    self.list.scroll_to_reveal_item(ix);
                    // #212/#D-2146: at this point `self.list` has never actually measured any row (during `Load::Loading` we render
                    // text, not this list), so this call uses one estimated height for every row, and a hit far down may overshoot or fall short.
                    // Repeating the same call a few times after real rendering has measured the rows corrects the position. Not elegant, but it
                    // avoids digging into when GPUI's `ListState` finishes measuring internally
                    let list = self.list.clone();
                    cx.spawn(async move |this, cx| {
                        for delay_ms in [50, 200, 500] {
                            cx.background_executor().timer(std::time::Duration::from_millis(delay_ms)).await;
                            list.scroll_to_reveal_item(ix);
                            if this.update(cx, |_, cx| cx.notify()).is_err() {
                                break; // panel already closed
                            }
                        }
                    })
                    .detach();
                }
            }
        } else {
            for op in list_ops(&p.changes, prev_len, p.total, self.reversed) {
                match op {
                    ListOp::Reset(n) => self.list.reset(n),
                    ListOp::Splice { old, count } => self.list.splice(old, count),
                }
            }
        }
        // Instrumentation (perf.log): time to open; after that, log any merge that takes over 8ms
        let apply_ms = t_apply.elapsed().as_secs_f64() * 1000.0;
        if initial {
            crate::perf::record(serde_json::json!({
                "kind": "detail-open", "app": "gpui", "ms": (self.opened.elapsed().as_secs_f64() * 1000.0).round(),
                "load_ms": self.load_ms.round(), "apply_ms": (apply_ms * 10.0).round() / 10.0, "items": p.total,
            }));
        } else if apply_ms > 8.0 {
            crate::perf::record(serde_json::json!({"kind": "detail-apply", "app": "gpui", "ms": (apply_ms * 10.0).round() / 10.0, "items": p.total}));
        }
        cx.notify();
    }

    /// Click on a collapsible row: flip its expanded state and re-measure only this item
    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        self.scrollbar.update(cx, |s, _| s.content_changed());
        {
            let mut e = self.expanded.borrow_mut();
            if !e.remove(id) {
                e.insert(id.to_string());
            }
        }
        let items = self.items.borrow();
        if let Some(r) = items.iter().position(|i| i.id == id) {
            let ix = if self.reversed { items.len() - 1 - r } else { r };
            self.list.splice(ix..ix + 1, 1);
        }
        cx.notify();
    }
}

impl Render for DetailView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let s = &self.session;
        let n = self.items.borrow().len();
        let vp = window.viewport_size();
        let accent_text = theme.var("--accent-text");

        let body: gpui::AnyElement = match &self.load {
            Load::Loading => div().p(px(24.0)).flex().justify_center().text_color(theme.fg_muted).child(ts!("sidebar.empty.loading")).into_any_element(),
            Load::Error(e) => div().px(px(12.0)).py(px(8.0)).text_color(theme.danger).child(e.clone()).into_any_element(),
            Load::Ready if n == 0 => div().p(px(24.0)).flex().justify_center().text_color(theme.fg_muted).child(ts!("detail.no_content")).into_any_element(),
            Load::Ready => {
                let (items, expanded, th, reversed) = (self.items.clone(), self.expanded.clone(), theme.clone(), self.reversed);
                let font = crate::terminal::text_font(window);
                let this = cx.entity().downgrade();
                let toggle: Toggle = Rc::new(move |id, _, cx| {
                    let _ = this.update(cx, |d, cx| d.toggle(id, cx));
                });
                // #212: when jumping here from a ⌘K content match, give the matched item a soft background
                let highlighted = self.highlighted_item.clone();
                let accent_soft = theme.accent.alpha(0.18);
                list(self.list.clone(), move |ix, _, _| {
                    let items = items.borrow();
                    // Right after a reset / splice, before rendering catches up, the index may be briefly out of range: draw an empty placeholder
                    let Some(item) = items.get(if reversed { items.len().wrapping_sub(1).wrapping_sub(ix) } else { ix }) else {
                        return div().into_any_element();
                    };
                    let open = expanded.borrow().contains(&item.id);
                    let rendered = render_item(item, open, &th, &font, &toggle);
                    if highlighted.as_deref() == Some(item.id.as_str()) {
                        div().bg(accent_soft).child(rendered).into_any_element()
                    } else {
                        rendered
                    }
                })
                .size_full()
                .into_any_element()
            }
        };

        div()
            .id("detail-overlay")
            .key_context("Overlay Detail")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &act::Dismiss, _, cx| cx.emit(DetailEvent::Close)))
            .absolute()
            .size_full()
            .bg(theme.var("--shadow-strong"))
            .flex()
            .justify_end()
            .p(px(8.0))
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(DetailEvent::Close)))
            .child(
                div()
                    .id("detail-panel")
                    .occlude()
                    .w((vp.width * 0.5).min(px(720.0)))
                    .h_full()
                    .bg(theme.bg)
                    .rounded(px(RADIUS_LG))
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .shadow(vec![shadow_xy(-8.0, 0.0, 24.0, theme.shadow)])
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .px(px(18.0))
                            .py(px(14.0))
                            .border_b_1()
                            .border_color(theme.border)
                            .bg(theme.bg_soft)
                            .rounded_t(px(RADIUS_LG))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(format!("[{}]", s.short_id))
                                            .when(!s.display_name.is_empty(), |d| d.child(div().font_weight(FontWeight::MEDIUM).text_color(accent_text).child(s.display_name.clone()))),
                                    )
                                    .child(div().text_size(px(11.0)).text_color(theme.fg_muted).mt(px(4.0)).child(subtitle(s, n)))
                                    .child(div().text_size(px(11.0)).text_color(theme.fg_muted).font(mono_font()).mt(px(2.0)).child(s.cwd.clone())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
                                    .flex_none()
                                    .child(btn(&theme, "detail-order", if self.reversed { ts!("detail.order_desc") } else { ts!("detail.order_asc") }, false).on_click(cx.listener(|this, _, _, cx| {
                                        this.reversed = !this.reversed;
                                        // Alignment is fixed when the list is built, so changing the order rebuilds it and points the scrollbar at the new one
                                        this.list = make_list(this.reversed);
                                        this.list.reset(this.items.borrow().len());
                                        let src = crate::scrollbar::ScrollSource::List(this.list.clone());
                                        this.scrollbar.update(cx, |s, _| s.set_source(src));
                                        cx.notify();
                                    })))
                                    .child(btn(&theme, "detail-close", ts!("workspace.menu.close"), false).on_click(cx.listener(|_, _, _, cx| cx.emit(DetailEvent::Close)))),
                            ),
                    )
                    .child(div().relative().flex_1().min_h_0().px(px(18.0)).pt(px(14.0)).child(body).child(self.scrollbar.clone())),
            )
    }
}
