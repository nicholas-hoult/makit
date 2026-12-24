//! Generic thin scrollbar for overlays (command palette, settings, notification drawer, session details); look and timing follow the Tauri version's global one
//! (the `::-webkit-scrollbar` rules in App.css + scrollActivity.ts):
//! - 9px hit area, a 5px-looking rounded bar (3px margin top and bottom), at least 34px long, color mixed from fg (30% while scrolling, 50% on hover)
//! - **Visible only while scrolling**, fades out 900ms after scrolling stops; stays lit while dragging
//! - Draws nothing when the content does not overflow
//!
//! Geometry (`thumb_geometry` / `scroll_for_thumb`) reuses the sidebar's (`sidebar::tree`, already tested).
//! The sidebar and terminal have their own implementations (different scroll sources: virtual list / terminal grid); this one serves two kinds of source:
//! `ScrollHandle` (a plain overflow-scroll div) and gpui's `ListState` (the variable-height list in the details panel).
//!
//! Usage: keep an `Entity<Scrollbar>` in the view (`Scrollbar::handle(&scroll)` / `Scrollbar::list(&state)`),
//! and render it as an **absolutely positioned sibling of the scroll container**:
//! `div().relative().child(scroll_container).child(self.scrollbar.clone())`. The scrollbar is itself absolute, pinned right, full height,
//! takes no layout width and does not block the content below (only the thumb takes the mouse).
//!
//! Why no scroll events are needed: the wheel triggers a window redraw, the scrollbar reads the scroll position on every render, and a change from last time means "just scrolled".

use std::time::Duration;

use gpui::{
    div, point, prelude::*, px, Context, DragMoveEvent, Entity, EntityId, IntoElement, ListState, MouseButton, Render, ScrollHandle, Task, Window,
};

use crate::overlays::style::mix_alpha;
use crate::sidebar::tree::{scroll_for_thumb, thumb_geometry, SCROLLBAR_W};
use crate::theme::ActiveTheme;

/// How long after scrolling stops to fade out (idleMs in scrollActivity.ts)
pub const FADE_MS: u64 = 900;
/// Only a scroll position change larger than this counts as "scrolling" (float jitter does not)
const SCROLLED_EPS: f32 = 0.5;

/// Where the scroll position is read from and written to
pub enum ScrollSource {
    Handle(ScrollHandle),
    List(ListState),
}

/// Total content height, viewport height, current scroll amount (all positive, logical pixels)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub total: f32,
    pub viewport: f32,
    pub top: f32,
}

impl ScrollSource {
    pub fn metrics(&self) -> Metrics {
        match self {
            ScrollSource::Handle(h) => {
                let viewport = f32::from(h.bounds().size.height);
                Metrics { total: viewport + f32::from(h.max_offset().height), viewport, top: -f32::from(h.offset().y) }
            }
            ScrollSource::List(l) => {
                let viewport = f32::from(l.viewport_bounds().size.height);
                Metrics { total: viewport + f32::from(l.max_offset_for_scrollbar().height), viewport, top: -f32::from(l.scroll_px_offset_for_scrollbar().y) }
            }
        }
    }

    fn set_top(&self, y: f32) {
        match self {
            ScrollSource::Handle(h) => {
                let o = h.offset();
                h.set_offset(point(o.x, px(-y)));
            }
            ScrollSource::List(l) => l.set_offset_from_scrollbar(point(px(0.0), px(-y))),
        }
    }

    fn drag_started(&self) {
        if let ScrollSource::List(l) = self {
            l.scrollbar_drag_started();
        }
    }

    fn drag_ended(&self) {
        if let ScrollSource::List(l) = self {
            l.scrollbar_drag_ended();
        }
    }
}

/// Mouse position while dragging → thumb top (relative to the track). `grab` is the vertical offset of the mouse inside the thumb at press time
pub fn thumb_top_for_pointer(pointer_y: f32, track_top: f32, grab: f32) -> f32 {
    pointer_y - track_top - grab
}

/// Whether the scroll amount read this render, compared with last time, counts as "just scrolled"
pub fn scrolled(prev_top: f32, top: f32) -> bool {
    (top - prev_top).abs() > SCROLLED_EPS
}

/// Whether this position change should make the scrollbar appear. When content just changed (live append, collapse / expand) the position moves with it, which is not the user scrolling;
/// showing it would flash the scrollbar on every new batch of content (#231 "viewing the conversation still flickers")
pub fn wakes(scrolled: bool, content_just_changed: bool) -> bool {
    scrolled && !content_just_changed
}

/// For how long after a content change position changes do not show the scrollbar (enough for layout to catch up; user scrolling during this time still shows it on the next position change)
const QUIET_MS: u64 = 250;

/// Marker for dragging the thumb, carrying the scrollbar's own entity id (with several scrollbars on screen, each responds only to its own)
#[derive(Clone, Copy)]
struct ScrollbarDrag(EntityId);

/// What follows the mouse while dragging: draws nothing
struct Ghost;

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub struct Scrollbar {
    source: ScrollSource,
    last_top: f32,
    active: bool,
    fade: Option<Task<()>>,
    /// Vertical offset of the mouse inside the thumb while dragging
    grab: f32,
    dragging: bool,
    /// Distance from the track to the container top: when there is padding above the scroll area (details panel pt 14) the track must align with the scroll area's viewport,
    /// otherwise the thumb position is off by one padding
    inset_top: f32,
    /// Content just changed (caller's `content_changed()`): until this instant, position changes do not count as "scrolling"
    quiet_until: Option<std::time::Instant>,
}

impl Scrollbar {
    pub fn new(source: ScrollSource) -> Self {
        Self { source, last_top: 0.0, active: false, fade: None, grab: 0.0, dragging: false, inset_top: 0.0, quiet_until: None }
    }

    /// Content just changed (live append / collapse / expand): for a short while, position changes do not show the scrollbar
    pub fn content_changed(&mut self) {
        self.quiet_until = Some(std::time::Instant::now() + Duration::from_millis(QUIET_MS));
    }

    pub fn with_inset_top(mut self, px: f32) -> Self {
        self.inset_top = px;
        self
    }

    pub fn handle(h: &ScrollHandle, cx: &mut gpui::App) -> Entity<Self> {
        cx.new(|_| Self::new(ScrollSource::Handle(h.clone())))
    }

    pub fn list(l: &ListState, cx: &mut gpui::App) -> Entity<Self> {
        cx.new(|_| Self::new(ScrollSource::List(l.clone())))
    }

    /// When the mouse is dragged to `pointer_y` (window coordinates), scroll the content to the matching position. `track_top` is the track top in window coordinates
    fn drag_to(&mut self, pointer_y: f32, track_top: f32) {
        let m = self.source.metrics();
        let thumb_top = thumb_top_for_pointer(pointer_y, track_top, self.grab);
        self.source.set_top(scroll_for_thumb(m.total, m.viewport, thumb_top));
        self.last_top = self.source.metrics().top;
    }

    /// For self-check: bypasses mouse events (gpui has no public injection API) and runs the "press thumb at grab → drag to pointer_y" conversion directly
    pub fn debug_drag(&mut self, grab: f32, pointer_y: f32, track_top: f32, cx: &mut Context<Self>) {
        self.grab = grab;
        self.dragging = true;
        self.source.drag_started();
        self.drag_to(pointer_y, track_top);
        cx.notify();
    }

    /// For self-check: (visible, dragging)
    pub fn debug_state(&self) -> (bool, bool) {
        (self.active, self.dragging)
    }

    /// Swap the scroll source (the details panel rebuilds its list when the sort order changes)
    pub fn set_source(&mut self, source: ScrollSource) {
        self.source = source;
        self.last_top = self.source.metrics().top;
    }

    pub fn debug_metrics(&self) -> Metrics {
        self.source.metrics()
    }

    /// Just scrolled: show, and restart the "fade out after 900ms" timer (the old timer is dropped with its Task)
    fn ping(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        self.fade = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(FADE_MS)).await;
            let _ = this.update(cx, |this, cx| {
                this.active = false;
                cx.notify();
            });
        }));
    }
}

impl Render for Scrollbar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Drag ended (released / cancelled): release the list's "lock total height while dragging"
        if self.dragging && !cx.has_active_drag() {
            self.dragging = false;
            self.source.drag_ended();
        }
        let m = self.source.metrics();
        if scrolled(self.last_top, m.top) {
            self.last_top = m.top;
            let quiet = self.quiet_until.is_some_and(|t| std::time::Instant::now() < t);
            if wakes(true, quiet) {
                self.ping(cx);
            }
        }
        let Some((top, h)) = thumb_geometry(m.total, m.viewport, m.top) else {
            // No overflow: draw nothing and take no space
            return div().into_any_element();
        };
        let theme = cx.theme().clone();
        let visible = self.active || self.dragging;
        let id = cx.entity_id();
        let this = cx.entity().downgrade();
        div()
            .absolute()
            .top(px(self.inset_top))
            .bottom_0()
            .right_0()
            .w(px(SCROLLBAR_W))
            // Dragging: the whole track listens to mouse move (regardless of whether the mouse left the thumb) and converts using where the thumb was grabbed
            .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<ScrollbarDrag>, window, cx| {
                if ev.drag(cx).0 != id {
                    return;
                }
                this.drag_to(f32::from(ev.event.position.y), f32::from(ev.bounds.top()));
                cx.notify();
                window.refresh();
            }))
            .child(
                div()
                    .id("scrollbar-thumb")
                    .absolute()
                    .right_0()
                    .top(px(top))
                    .w(px(SCROLLBAR_W))
                    .h(px(h))
                    .py(px(3.0))
                    .px(px(2.0))
                    .child(
                        div()
                            .size_full()
                            .rounded_full()
                            .when(visible, |d| d.bg(mix_alpha(theme.fg, 0.3)).hover(|s| s.bg(mix_alpha(theme.fg, 0.5))))
                            .when(self.dragging, |d| d.bg(mix_alpha(theme.fg, 0.5))),
                    )
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_drag(ScrollbarDrag(id), move |_, grab, _, cx| {
                        let _ = this.update(cx, |s, _| {
                            s.grab = f32::from(grab.y);
                            s.dragging = true;
                            s.source.drag_started();
                        });
                        cx.new(|_| Ghost)
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why test: if the drag conversion is wrong, the UI shows "drag the thumb and the content jumps / the thumb moves faster than the mouse" (#228, the terminal scrollbar had this bug).
    /// This checks that geometry and conversion are inverses: any scroll amount → thumb position → mouse position → scroll amount returns to the start
    #[test]
    fn dragging_maps_back_to_the_same_scroll_position() {
        let (total, viewport) = (3000.0, 500.0);
        for top in [0.0, 1.0, 750.0, 1499.0, 2500.0] {
            let (thumb_top, _) = thumb_geometry(total, viewport, top).unwrap();
            let (track_top, grab) = (120.0, 7.0);
            // Mouse pressed at grab inside the thumb, thumb at thumb_top: the mouse y at this point
            let pointer_y = track_top + thumb_top + grab;
            let back = scroll_for_thumb(total, viewport, thumb_top_for_pointer(pointer_y, track_top, grab));
            assert!((back - top).abs() < 0.01, "滚动量 {top} 拖一圈回来是 {back}");
        }
    }

    #[test]
    fn pointer_past_the_ends_clamps_to_the_ends() {
        let (total, viewport) = (3000.0, 500.0);
        assert_eq!(scroll_for_thumb(total, viewport, thumb_top_for_pointer(-500.0, 100.0, 5.0)), 0.0, "拖过顶端不越界");
        assert_eq!(scroll_for_thumb(total, viewport, thumb_top_for_pointer(9999.0, 100.0, 5.0)), 2500.0, "拖过底端停在底");
    }

    #[test]
    fn content_changes_do_not_wake_the_scrollbar() {
        assert!(wakes(true, false), "用户在滚：显形");
        assert!(!wakes(true, true), "刚追加了内容、位置跟着变：不显形");
        assert!(!wakes(false, false), "没动：不显形");
    }

    #[test]
    fn tiny_float_jitter_is_not_scrolling() {
        assert!(!scrolled(100.0, 100.3));
        assert!(!scrolled(100.0, 100.0));
        assert!(scrolled(100.0, 101.0));
        assert!(scrolled(100.0, 99.0), "往回滚也算");
    }

    #[test]
    fn nothing_to_draw_when_content_fits() {
        assert_eq!(thumb_geometry(400.0, 500.0, 0.0), None);
        assert_eq!(thumb_geometry(500.0, 500.0, 0.0), None, "刚好放下也不画");
    }
}
