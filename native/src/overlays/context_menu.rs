//! The one context menu for the whole app (ported from `src/ContextMenu.tsx` + `src/menuPosition.ts`).
//!
//! The shell does the four things every menu needs: flipping at screen edges (`clamp_menu_position`), closing on outside click,
//! closing on Esc, and a uniform look (`.context-menu` sizes). The caller only supplies a closure that builds the items —
//! see the header of `overlays/mod.rs` for usage.
//!
//! Items are **recomputed on every render** (the menu stores the closure, not a snapshot): background events keep running
//! during the seconds the menu is open, and a click should see the current state (App.tsx:1302-1306).

use std::rc::Rc;

use gpui::{px, App, SharedString, Window};

/// Gap kept between the menu and the window edge (MARGIN in `menuPosition.ts`)
pub const MENU_MARGIN: f32 = 8.0;

// ---- Sizes (the `.context-menu` family, App.css:2536-2570) ----
/// Outer padding
pub const MENU_PAD: f32 = 4.0;
/// Minimum width
pub const MENU_MIN_W: f32 = 150.0;
/// Item height: vertical padding 6 + line height 14
pub const ITEM_H: f32 = 26.0;
/// Item horizontal padding
pub const ITEM_PAD_X: f32 = 12.0;
/// Separator: 1px + 4px margin above and below
pub const SEP_H: f32 = 9.0;
/// Font size
pub const FONT: f32 = 12.0;
/// Height of a header row (11px text, 6 above, 2 below)
pub const HEADER_H: f32 = 22.0;
/// Width of the ✓ slot
pub const CHECK_W: f32 = 16.0;
/// Width of the ✕ slot (removable items)
pub const REMOVE_W: f32 = 22.0;
/// Width of the color swatch preview (including the gap to the label)
pub const PREVIEW_W: f32 = 52.0;
/// Max height of a menu with a search box (scrolls when there are many items instead of filling the window)
pub const SEARCH_MENU_MAX_H: f32 = 400.0;

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// A menu item. Disabled rather than hidden: if the item count jumps with context, the user has to find which row
/// the item is on every time; greying out says both "this feature exists" and "it can't be used this time".
#[derive(Clone)]
pub enum MenuItem {
    Separator,
    /// Non-clickable header (the 「深色 / 浅色 / 导入」 (dark / light / imported) groups in a dropdown)
    Header(SharedString),
    /// When `checked` is true a ✓ is drawn in front (the current choice in a dropdown); if any item is checked, all items reserve the check slot
    Action { label: SharedString, disabled: bool, checked: bool, handler: Handler, remove: Option<Handler>, preview: Option<Vec<gpui::Hsla>> },
}

impl MenuItem {
    pub fn action(label: impl Into<SharedString>, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        MenuItem::Action { label: label.into(), disabled: false, checked: false, handler: Rc::new(handler), remove: None, preview: None }
    }

    pub fn header(label: impl Into<SharedString>) -> Self {
        MenuItem::Header(label.into())
    }

    pub fn separator() -> Self {
        MenuItem::Separator
    }

    /// `MenuItem::action(..).disabled(condition)`
    pub fn disabled(mut self, yes: bool) -> Self {
        if let MenuItem::Action { disabled, .. } = &mut self {
            *disabled = yes;
        }
        self
    }

    /// `MenuItem::action(..).checked(is_current_value)`
    pub fn checked(mut self, yes: bool) -> Self {
        if let MenuItem::Action { checked, .. } = &mut self {
            *checked = yes;
        }
        self
    }

    /// Adds a ✕ on the right of this row (shown only on hover); clicking it runs `handler` but **does not close the menu** —
    /// so removing several items in a row doesn't need reopening (imported themes). Items are recomputed each render, so the list updates itself
    pub fn removable(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        if let MenuItem::Action { remove, .. } = &mut self {
            *remove = Some(Rc::new(handler));
        }
        self
    }

    /// Small swatch preview before the label: the first color is the background, the rest are dots (theme background + red green yellow blue magenta cyan)
    pub fn preview(mut self, colors: Vec<gpui::Hsla>) -> Self {
        if let MenuItem::Action { preview, .. } = &mut self {
            *preview = Some(colors);
        }
        self
    }
}

/// Whether any item is removable (if so every item reserves the ✕ slot, so the menu width doesn't jump with the mouse)
pub fn has_removable(items: &[MenuItem]) -> bool {
    items.iter().any(|i| matches!(i, MenuItem::Action { remove: Some(_), .. }))
}

/// Items left after typing in the search box: case-insensitive substring match (empty query = all).
/// A group header is kept only if some item under it matches; separators are always dropped when filtering (lines left by emptied groups mean nothing)
pub fn filter_menu_items(items: &[MenuItem], query: &str) -> Vec<MenuItem> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return items.to_vec();
    }
    let mut out: Vec<MenuItem> = Vec::new();
    // Hold the current group's header until an item in it matches, then put it in the result
    let mut pending_header: Option<MenuItem> = None;
    for item in items {
        match item {
            MenuItem::Separator => {}
            MenuItem::Header(_) => pending_header = Some(item.clone()),
            MenuItem::Action { label, .. } if label.to_lowercase().contains(&q) => {
                out.extend(pending_header.take());
                out.push(item.clone());
            }
            MenuItem::Action { .. } => {}
        }
    }
    out
}

/// ↑↓ moves one step among selectable items: `count` items, wrapping around at either end; returns 0 when there are none
pub fn step_selection(count: usize, sel: usize, delta: isize) -> usize {
    if count == 0 {
        return 0;
    }
    (sel as isize + delta).rem_euclid(count as isize) as usize
}

/// Indexes of selectable items (non-disabled Actions) in the full item list; ↑↓ / Enter go by these
pub fn selectable(items: &[MenuItem]) -> Vec<usize> {
    items.iter().enumerate().filter(|(_, i)| matches!(i, MenuItem::Action { disabled: false, .. })).map(|(n, _)| n).collect()
}

/// Height of the top row of a menu with a search box (input + bottom border)
pub const SEARCH_H: f32 = 34.0;

/// Closure that builds the menu items (called once per frame)
pub type MenuBuilder = Rc<dyn Fn(&App) -> Vec<MenuItem>>;

/// Turns the mouse position into a menu top-left corner that stays inside the window.
///
/// Order matters: **push back first, then clamp to the top / left edge**. When the menu is taller than the viewport the first step
/// gives a negative value and the second puts it back at MARGIN — the bottom still overflows and max-height + scrolling take over:
/// scrolling beats a cut-off top, since the first item is usually the most used one.
pub fn clamp_menu_position(x: f32, y: f32, width: f32, height: f32, vw: f32, vh: f32) -> (f32, f32) {
    let (mut nx, mut ny) = (x, y);
    if nx + width > vw - MENU_MARGIN {
        nx = vw - width - MENU_MARGIN;
    }
    if ny + height > vh - MENU_MARGIN {
        ny = vh - height - MENU_MARGIN;
    }
    if nx < MENU_MARGIN {
        nx = MENU_MARGIN;
    }
    if ny < MENU_MARGIN {
        ny = MENU_MARGIN;
    }
    (nx, ny)
}

/// Outer menu height (including outer padding and the 1px border), used to compute placement
pub fn menu_height(items: &[MenuItem]) -> f32 {
    let inner: f32 = items
        .iter()
        .map(|i| match i {
            MenuItem::Separator => SEP_H,
            MenuItem::Header(_) => HEADER_H,
            MenuItem::Action { .. } => ITEM_H,
        })
        .sum();
    inner + MENU_PAD * 2.0 + 2.0
}

/// Whether any item is checked (if so every item reserves the check slot)
pub fn has_checks(items: &[MenuItem]) -> bool {
    items.iter().any(|i| matches!(i, MenuItem::Action { checked: true, .. }))
}

/// Outer menu width: widest item text (including check slot) + horizontal padding, at least min-width
pub fn menu_width(max_label_w: f32) -> f32 {
    (max_label_w + ITEM_PAD_X * 2.0).max(MENU_MIN_W) + MENU_PAD * 2.0 + 2.0
}

/// Measures the width of a menu label (UI font, 12px)
pub fn measure(label: &str, window: &mut Window) -> f32 {
    let style = window.text_style();
    let run = gpui::TextRun { len: label.len(), font: style.font(), color: style.color, background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(SharedString::from(label.to_string()), px(FONT), &[run], None);
    f32::from(line.width)
}

#[cfg(test)]
mod tests {
    //! Placement correction used to exist only for the sidebar menu, not the pane menu — right-click in the bottom-right corner and half the menu
    //! was off screen, the last item unreachable. Test vectors are copied from the clampMenuPosition part of `scripts/test-context-menu.ts`.
    use super::*;

    const VW: f32 = 1000.0;
    const VH: f32 = 800.0;
    const W: f32 = 160.0;
    const H: f32 = 200.0;

    #[test]
    fn clamp_matches_ts_vectors() {
        assert_eq!(clamp_menu_position(300.0, 400.0, W, H, VW, VH), (300.0, 400.0), "屏幕中间：原样不动");
        assert_eq!(clamp_menu_position(900.0, 100.0, W, H, VW, VH), (VW - W - 8.0, 100.0), "贴右边：往左推");
        assert_eq!(clamp_menu_position(300.0, 700.0, W, H, VW, VH), (300.0, VH - H - 8.0), "贴下边：往上推");
        assert_eq!(clamp_menu_position(980.0, 790.0, W, H, VW, VH), (VW - W - 8.0, VH - H - 8.0), "右下角：两个方向都推");
        assert_eq!(
            clamp_menu_position(VW - W - 8.0, VH - H - 8.0, W, H, VW, VH),
            (VW - W - 8.0, VH - H - 8.0),
            "正好留够 8px 空隙：不动"
        );
        assert_eq!(clamp_menu_position(100.0, 300.0, W, 900.0, VW, VH), (100.0, 8.0), "比视口还高：压在上边界而不是负数");
        assert_eq!(clamp_menu_position(100.0, 300.0, 1200.0, H, VW, VH).0, 8.0, "比视口还宽：压在左边界");
        assert_eq!(clamp_menu_position(-50.0, -50.0, W, H, VW, VH), (8.0, 8.0), "鼠标坐标为负：夹回左上");
    }

    #[test]
    fn size_follows_items() {
        let noop = || MenuItem::action("x", |_, _| {});
        let items = vec![MenuItem::header("组"), noop(), MenuItem::separator(), noop()];
        assert_eq!(menu_height(&items), HEADER_H + ITEM_H * 2.0 + SEP_H + MENU_PAD * 2.0 + 2.0);
        assert!(!has_checks(&items));
        assert!(has_checks(&[noop().checked(true)]));
        assert_eq!(menu_width(10.0), MENU_MIN_W + MENU_PAD * 2.0 + 2.0, "短文字用 min-width");
        assert_eq!(menu_width(200.0), 200.0 + ITEM_PAD_X * 2.0 + MENU_PAD * 2.0 + 2.0);
    }

    #[test]
    fn disabled_builder_keeps_label() {
        let MenuItem::Action { label, disabled, .. } = MenuItem::action("复制", |_, _| {}).disabled(true) else { panic!() };
        assert_eq!(label.as_ref(), "复制");
        assert!(disabled);
        assert!(matches!(MenuItem::separator().disabled(true), MenuItem::Separator));
    }

    fn labels(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|i| match i {
                MenuItem::Action { label, .. } => label.to_string(),
                MenuItem::Header(l) => format!("# {l}"),
                MenuItem::Separator => "---".to_string(),
            })
            .collect()
    }

    /// Why test this: there are dozens of themes; a bug shows in the UI as "searching night doesn't find Tokyo Night" or "an empty group header left after searching"
    fn themes() -> Vec<MenuItem> {
        vec![
            MenuItem::header("深色"),
            MenuItem::action("Tokyo Night", |_, _| {}),
            MenuItem::action("Nord", |_, _| {}),
            MenuItem::header("浅色"),
            MenuItem::action("GitHub Light", |_, _| {}),
            MenuItem::separator(),
            MenuItem::header("导入"),
            MenuItem::action("Night Owl", |_, _| {}),
        ]
    }

    #[test]
    fn empty_query_keeps_everything() {
        assert_eq!(labels(&filter_menu_items(&themes(), "")).len(), 8);
        assert_eq!(labels(&filter_menu_items(&themes(), "   ")).len(), 8, "只有空白也算空");
    }

    #[test]
    fn filter_is_case_insensitive_substring_and_keeps_only_non_empty_groups() {
        let out = labels(&filter_menu_items(&themes(), "NIGHT"));
        assert_eq!(out, ["# 深色", "Tokyo Night", "# 导入", "Night Owl"], "浅色分组没有命中，标题和分隔线都去掉");
    }

    #[test]
    fn filter_with_no_match_is_empty() {
        assert!(filter_menu_items(&themes(), "zzz").is_empty());
    }

    #[test]
    fn filter_matches_chinese_labels() {
        let items = vec![MenuItem::action("重建原目录", |_, _| {}), MenuItem::action("取消", |_, _| {})];
        assert_eq!(labels(&filter_menu_items(&items, "目录")), ["重建原目录"]);
    }

    #[test]
    fn selection_wraps_around_both_ends() {
        assert_eq!(step_selection(3, 0, 1), 1);
        assert_eq!(step_selection(3, 2, 1), 0, "最后一项再往下回到第一项");
        assert_eq!(step_selection(3, 0, -1), 2, "第一项再往上回到最后一项");
        assert_eq!(step_selection(0, 0, 1), 0, "没有可选项不越界");
    }

    #[test]
    fn selectable_skips_headers_separators_and_disabled() {
        let items = vec![MenuItem::header("组"), MenuItem::action("a", |_, _| {}), MenuItem::separator(), MenuItem::action("b", |_, _| {}).disabled(true), MenuItem::action("c", |_, _| {})];
        assert_eq!(selectable(&items), [1, 4]);
    }
}
