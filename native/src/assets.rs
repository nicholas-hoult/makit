//! Static assets compiled into the binary (GPUI `AssetSource`); `svg().path("icons/xxx.svg")` loads from here.
//!
//! The icons are the inline SVGs extracted verbatim from the WebView version's components, kept in `native/assets/icons/`, with the source component as the file name prefix
//! (TRD #226 "visual consistency"). `include_bytes!` rather than reading a directory at runtime: the bundled .app has no source directory.
//!
//! **Adding an asset**: put the file in `native/assets/` and add a line to your own package's section of `FILES` below.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

macro_rules! asset {
    ($path:literal) => {
        ($path, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/", $path)) as &[u8])
    };
}

const FILES: &[(&str, &[u8])] = &[
    // ---- Package C workspace (ContainerView.tsx / App.tsx title bar) ----
    asset!("icons/container-new-terminal.svg"),
    asset!("icons/container-split-v.svg"),
    asset!("icons/container-split-h.svg"),
    asset!("icons/container-maximize.svg"),
    asset!("icons/container-restore.svg"),
    asset!("icons/titlebar-sidebar-toggle.svg"),
    asset!("icons/titlebar-bell.svg"),
    // ---- Package B sidebar (SessionTree.tsx) ----
    // The two header buttons (#238 redesign, no longer copying the TS version's hamburger and text symbols): display options = sliders; expand / collapse all = two chevrons
    // state icons shared by sidebar rows and tabs (#290): one silhouette per state, see sidebar/status_icon.rs
    asset!("icons/status-waiting.svg"),
    asset!("icons/status-busy.svg"),
    asset!("icons/status-idle.svg"),
    asset!("icons/status-stopped.svg"),
    asset!("icons/tab-pin.svg"),
    asset!("icons/sidebar-gear.svg"),
    // pane card corners (#348)
    asset!("icons/pane-corner.svg"),
    asset!("icons/pane-glyph-terminal.svg"),
    asset!("icons/pane-glyph-code.svg"),
    asset!("icons/pane-glyph-branch.svg"),
    asset!("icons/pane-glyph-braces.svg"),
    asset!("icons/pane-glyph-bug.svg"),
    asset!("icons/pane-glyph-cpu.svg"),
    asset!("icons/pane-glyph-binary.svg"),
    asset!("icons/pane-glyph-regex.svg"),
    asset!("icons/pane-glyph-command.svg"),
    asset!("icons/pane-glyph-coffee.svg"),
    asset!("icons/pane-glyph-duck.svg"),
    asset!("icons/pane-glyph-ghost.svg"),
    asset!("icons/pane-glyph-skull.svg"),
    asset!("icons/pane-glyph-bomb.svg"),
    asset!("icons/pane-glyph-flame.svg"),
    asset!("icons/pane-glyph-rocket.svg"),
    asset!("icons/pane-glyph-beer.svg"),
    asset!("icons/pane-glyph-moon.svg"),
    asset!("icons/sidebar-expand-all.svg"),
    asset!("icons/sidebar-collapse-all.svg"),
    // Fold arrow for group / project headers: the TS version rotated the › character 90°; GPUI can't rotate text, so the › glyph is drawn as a rotatable SVG
    asset!("icons/session-tree-chevron.svg"),
    // ---- Package D overlays (CommandPalette.tsx; path constants in overlays::icons) ----
    asset!("icons/search.svg"),
    asset!("icons/filter.svg"),
    // ⌘K group header fold arrow: ▸ drawn as the same-shaped triangle
    asset!("icons/chevron-right.svg"),
    // ---- Tool logos (tool_logo): official favicons, claude from anthropic.com, codex from openai.com ----
    asset!("logos/claude.ico"),
    asset!("logos/codex.ico"),
    // ---- Package E notifications ----
    asset!("icons/notif-bell.svg"),
    asset!("icons/notif-empty-bell-off.svg"),
];

/// Tool logo in the sidebar / tool picker: official favicons bundled with the app (the same files the Tauri version downloaded once and cached).
/// No downloading: that would drag in tokio / reqwest / TLS wholesale, against the GPUI version's goal of "small binary, fast startup";
/// and openai.com's favicon gets blocked with a 403 by a Cloudflare challenge for scripted requests. Tools without a logo return None,
/// and the caller falls back to a text badge (codex's 「CX」, the tool picker's ◆ / ⬡)
pub fn tool_logo(tool: &str) -> Option<gpui::ImageSource> {
    let path = match tool {
        "claude" => "logos/claude.ico",
        "codex" => "logos/codex.ico",
        _ => return None,
    };
    Some(gpui::ImageSource::Resource(gpui::Resource::Embedded(path.into())))
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES.iter().find(|(p, _)| *p == path).map(|(_, b)| Cow::Borrowed(*b)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(FILES.iter().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| SharedString::from(*p)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The embedded logos must actually decode with GPUI's image loader (it detects the format with image::guess_format),
    /// and must not be too small: the sidebar uses up to 16px, 32px on a 2x screen. When wrong, the tool icon in the UI is blank or a blurry blob
    #[test]
    fn embedded_tool_logos_decode_and_are_big_enough() {
        for tool in ["claude", "codex"] {
            let Some(gpui::ImageSource::Resource(gpui::Resource::Embedded(path))) = tool_logo(tool) else { panic!("{tool} 没有内置 logo") };
            let bytes = Assets.load(&path).unwrap().unwrap_or_else(|| panic!("{path} 不在资源表里"));
            let img = image::load_from_memory(&bytes).unwrap_or_else(|e| panic!("{path} 解不出来：{e}"));
            assert!(img.width() >= 32 && img.height() >= 32, "{path} 只有 {}×{}", img.width(), img.height());
        }
        assert!(tool_logo("bash").is_none(), "没有 logo 的工具要让调用方走文字徽章");
    }

    #[test]
    fn every_asset_loads_and_is_svg() {
        for (p, bytes) in FILES {
            assert!(Assets.load(p).unwrap().is_some(), "{p}");
            if p.ends_with(".svg") {
                assert!(std::str::from_utf8(bytes).unwrap().contains("<svg"), "{p} 不是 svg");
            }
        }
        assert!(Assets.load("icons/没有这个.svg").unwrap().is_none());
        assert!(Assets.list("icons/").unwrap().len() >= 2);
        // Package C workspace icons are the original 16×16 inline SVGs from ContainerView / the title bar
        for (p, bytes) in FILES.iter().filter(|(p, _)| p.starts_with("icons/container-") || p.starts_with("icons/titlebar-")) {
            assert!(std::str::from_utf8(bytes).unwrap().contains("viewBox=\"0 0 16 16\""), "{p} 不是原来那个 16×16 的 svg");
        }
    }
}
