//! Icon paths used by the overlays (`native/assets/icons/*.svg`, extracted verbatim from the Tauri version's inline SVGs; each file's header comment names its source).
//! The files themselves are registered in `crate::assets::FILES`, the app's single AssetSource.
//! Usage: `svg().path(icons::SEARCH).size(px(16.)).text_color(color)` (the svg acts as a mask; the color comes from text_color).

pub const SEARCH: &str = "icons/search.svg";
pub const FILTER: &str = "icons/filter.svg";
pub const CHEVRON_RIGHT: &str = "icons/chevron-right.svg";

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AssetSource;

    #[test]
    fn every_overlay_icon_is_registered() {
        for p in [SEARCH, FILTER, CHEVRON_RIGHT] {
            assert!(crate::assets::Assets.load(p).unwrap().is_some(), "{p}");
        }
    }
}
