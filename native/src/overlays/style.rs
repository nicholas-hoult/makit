//! Size tokens and small widgets shared by overlays (buttons, keycaps, checkboxes...). All values follow `src/App.css`;
//! comments name the matching CSS selector so the two stay in sync when changed. All colors come from `cx.theme()`.

use gpui::{div, point, prelude::*, BoxShadow, Div, Hsla, Pixels, SharedString};
// #277: every size token / widget helper here is a design size, so the whole file follows the scale.
use crate::ui_scale::px;

use crate::theme::Theme;

/// `--radius-sm`: badges, keycaps
pub const RADIUS_SM: f32 = 4.0;
/// `--radius`: buttons, inputs, list items (#349: same family as pane cards and tab pills; used to be 4)
pub const RADIUS: f32 = 6.0;
/// `--radius-md`: overlays, menus, section cards in settings (used to be 6)
pub const RADIUS_MD: f32 = 10.0;
/// `--radius-lg`: command palette, modals (used to be 8)
pub const RADIUS_LG: f32 = 14.0;

/// Primary family of the UI monospace font: the same as the terminal's (JetBrains Mono, bundled with the app).
/// **Don't use Menlo**: measured (2026-10-02, `MAKIT_NATIVE_SELFTEST=fonts`) with Menlo as the base font, GPUI binds the Chinese run to the wrong
/// font (glyph ids are PingFang's but the font id isn't PingFang) -> draws different characters; adding a CJK fallback doesn't help. JetBrains Mono doesn't have this problem and the terminal has always used it
const MONO_FAMILY: &str = "JetBrains Mono";

/// Monospace font in the UI (paths, keycaps, commands): exactly the same as the terminal (JetBrains Mono + CJK fallbacks).
///
/// Don't write `font_family("Menlo")`: Chinese gets drawn as **different characters** (not tofu boxes, looks like garbled text) --
/// 「重建原目录」 (recreate original directory) showed as 「捶録乔逸禁」 (user screenshot 2026-10-02, the #239 picker); it also happened once in the conversation view panel (#231)
pub fn mono_font() -> gpui::Font {
    static CJK: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let cjk = CJK.get_or_init(|| {
        crate::terminal::fonts::cjk_fallbacks(&crate::terminal::fonts::system_preferred_languages()).into_iter().map(String::from).collect()
    });
    let mut f = gpui::font(MONO_FAMILY);
    f.fallbacks = Some(gpui::FontFallbacks::from_fonts(cjk.clone()));
    f
}

/// `box-shadow: 0 <y>px <blur>px <color>`
pub fn shadow(y: f32, blur: f32, color: Hsla) -> BoxShadow {
    BoxShadow { color, offset: point(px(0.0), px(y)), blur_radius: px(blur), spread_radius: px(0.0) }
}

/// Shadow with an x offset (detail panel sliding in from the right: `-8px 0 24px`)
pub fn shadow_xy(x: f32, y: f32, blur: f32, color: Hsla) -> BoxShadow {
    BoxShadow { color, offset: point(px(x), px(y)), blur_radius: px(blur), spread_radius: px(0.0) }
}

/// CSS `color-mix(in srgb, <c> <pct>%, transparent)`: same color, opacity scaled by the ratio
pub fn mix_alpha(c: Hsla, pct: f32) -> Hsla {
    Hsla { a: c.a * pct, ..c }
}

/// Keycap (`.palette-footer kbd` / `.settings-shortcuts kbd`)
pub fn kbd(theme: &Theme, text: impl Into<SharedString>, fg: Hsla, pad_x: f32) -> Div {
    div()
        .font(mono_font())
        .text_size(px(10.0))
        .line_height(px(14.0))
        .bg(theme.bg)
        .text_color(fg)
        .px(px(pad_x))
        .py(px(1.0))
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(theme.border)
        .child(text.into())
}

/// `.btn`: 5px 12px padding, 12px text, --bg background, --border border; semi-transparent when disabled
pub fn btn(theme: &Theme, id: impl Into<SharedString>, label: impl Into<SharedString>, disabled: bool) -> gpui::Stateful<Div> {
    let el = div()
        .id(gpui::ElementId::Name(id.into()))
        .px(px(12.0))
        .py(px(5.0))
        .text_size(px(12.0))
        .line_height(px(15.0))
        .bg(theme.bg)
        .text_color(theme.fg)
        .border_1()
        .border_color(theme.border)
        .rounded(px(RADIUS))
        .flex_none()
        .child(label.into());
    if disabled {
        el.opacity(0.5)
    } else {
        let hover = theme.bg_hover;
        el.cursor_pointer().hover(move |s| s.bg(hover))
    }
}

/// `.settings-action-btn` / `.settings-file-btn`: --bg-hover background, --bg-active on hover
pub fn action_btn(theme: &Theme, id: impl Into<SharedString>, label: impl Into<SharedString>) -> gpui::Stateful<Div> {
    let active = theme.bg_active;
    div()
        .id(gpui::ElementId::Name(id.into()))
        .px(px(10.0))
        .py(px(5.0))
        .text_size(px(12.0))
        .line_height(px(15.0))
        .bg(theme.bg_hover)
        .text_color(theme.fg)
        .border_1()
        .border_color(theme.border)
        .rounded(px(RADIUS))
        .cursor_pointer()
        .flex_none()
        .hover(move |s| s.bg(active))
        .child(label.into())
}

/// Square icon button (`.palette-close` / `.palette-filter-header button`: 22×22, --fg-subtle, --fg + --bg-hover on hover)
pub fn icon_btn(theme: &Theme, id: impl Into<SharedString>, glyph: &'static str, size: f32) -> gpui::Stateful<Div> {
    let (fg, hover_bg) = (theme.fg, theme.bg_hover);
    div()
        .id(gpui::ElementId::Name(id.into()))
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS))
        .text_color(theme.fg_subtle)
        .text_size(px(16.0))
        .line_height(px(16.0))
        .cursor_pointer()
        .hover(move |s| s.text_color(fg).bg(hover_bg))
        .child(glyph)
}

/// Checkbox / radio button. Native controls are drawn by the system with `accent-color` from the theme; here we draw it ourselves, checked = accent background.
/// `size` 13 (filter bar) or 16 (settings page `.settings-toggle-row`)
pub fn check_box(theme: &Theme, checked: bool, radio: bool, size: f32) -> Div {
    let r: Pixels = if radio { px(size / 2.0) } else { px(3.0) };
    let el = div().size(px(size)).flex_none().rounded(r).flex().items_center().justify_center();
    if checked {
        let mark = if radio {
            div().size(px(size * 0.4)).rounded(px(size)).bg(theme.accent_fg)
        } else {
            div().text_size(px(size * 0.75)).line_height(px(size)).text_color(theme.accent_fg).child("✓")
        };
        el.bg(theme.accent).child(mark)
    } else {
        el.bg(theme.bg).border_1().border_color(theme.border_strong)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why test: without the CJK fallbacks, Chinese in the monospace font is drawn as other characters (looks like garbled text)
    #[test]
    fn mono_font_has_cjk_fallbacks() {
        let f = mono_font();
        assert_eq!(f.family.as_ref(), "JetBrains Mono", "和终端同一个主字体");
        let fb = f.fallbacks.expect("必须带回退字体");
        let names = fb.fallback_list();
        assert!(names.iter().any(|n| n.starts_with("PingFang") || n == "Hiragino Sans"), "回退里要有中日文字体：{names:?}");
    }
}
