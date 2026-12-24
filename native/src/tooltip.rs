//! The one tooltip for the whole app (the Tauri version used the WebView's native `title` attribute, which has only one look).
//!
//! Previously the sidebar, titlebar / workspace and notification drawer each had their own, all looking different (font size 11 / 12, border vs
//! border-strong, some with no font set) -- hovering in different places, the tooltips looked like they came from different apps. Now there is only this one.
//! Usage: `.tooltip(tip("text"))`, where the text can be `&str` / `String` / `SharedString`.

use gpui::{div, prelude::*, px, AnyView, App, Context, IntoElement, Render, SharedString, Window};

use crate::theme::ActiveTheme;

pub struct Tip(pub SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        div()
            .px(px(8.))
            .py(px(4.))
            .bg(t.bg_soft)
            .border_1()
            .border_color(t.border_strong)
            .rounded(px(4.))
            .text_size(px(11.))
            .line_height(px(15.))
            .text_color(t.fg)
            .font_family(".SystemUIFont")
            .child(self.0.clone())
    }
}

/// Constructor for use with `.tooltip(...)`
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}
