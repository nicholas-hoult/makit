//! Drag payloads + the "ghost" that follows the mouse while dragging (`.drag-ghost`).
//!
//! GPUI matches drag and drop by **payload type** (`on_drag(T)` ↔ `on_drop::<T>` / `on_drag_move::<T>`), the equivalent of the TS version's MIME types:
//! - `TabDrag`: a workspace tab (= `CONTAINER_TAB_MIME`)
//! - `SessionDrag`: a sidebar session row (= `PANE_SPEC_MIME`). **The sidebar package uses it when starting a drag**:
//!   `.on_drag(SessionDrag { spec, title }, |d, _, _, cx| workspace::dnd::ghost(&d.title, cx))`
//! - Files dragged in from Finder are GPUI's built-in `ExternalPaths`
//!
//! Only these three are accepted by the workspace (so the allowlist holds by construction, see `DragKind` in drop.rs).

use gpui::{div, prelude::*, px, App, BoxShadow, Context, Entity, FontWeight, SharedString, Window, point};

use super::model::TabSpec;
use crate::theme::ActiveTheme;

/// Dragging a workspace tab
#[derive(Clone, Debug)]
pub struct TabDrag {
    pub container_id: String,
    pub tab_id: String,
    pub title: String,
}

/// Dragging a session from the sidebar into the workspace
#[derive(Clone, Debug)]
pub struct SessionDrag {
    pub spec: TabSpec,
    pub title: String,
}

/// The drag ghost: a small accent-colored pill (App.css `.drag-ghost`)
pub struct DragGhost {
    title: SharedString,
}

pub fn ghost(title: &str, cx: &mut App) -> Entity<DragGhost> {
    cx.new(|_| DragGhost { title: SharedString::from(title.to_string()) })
}

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        div()
            .px(px(10.0))
            .py(px(4.0))
            .bg(t.accent)
            .text_color(t.accent_fg)
            .rounded(px(4.0))
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .max_w(px(280.0))
            .truncate()
            .shadow(vec![BoxShadow { color: t.shadow, offset: point(px(0.0), px(4.0)), blur_radius: px(12.0), spread_radius: px(0.0) }])
            .child(self.title.clone())
    }
}
