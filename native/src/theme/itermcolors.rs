//! Parse iTerm2 `.itermcolors` (XML plist) → source colors (ported from `src/itermcolors.ts`).
//!
//! File layout: the root `<dict>` holds `<key>Background Color</key><dict>…Red/Green/Blue Component…</dict>`,
//! sibling key / value nodes paired in order. Values in a color dict are `<real>` / `<integer>` with no nested dicts,
//! so no XML library: a `<key>name</key>` immediately followed by `<dict>` is one color.
//!
//! Why test it separately: imported color schemes are persisted; a bug shows up as "the imported theme is all black / colors shifted", and
//! only the user's own file can reproduce it.

use crate::ts;
use super::derive::ThemeSource;

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedItermColors {
    pub bg: String,
    pub fg: String,
    pub selection: Option<String>,
    /// 16 colors in ANSI 0..15 order; missing ones are filled with fg
    pub ansi: Vec<String>,
}

fn to_hex2(n: f64) -> String {
    format!("{:02x}", (n.clamp(0.0, 1.0) * 255.0 + 0.5).floor() as u8)
}

/// Take the text between `<tag>…</tag>`, returning (content, remainder after the closing tag)
fn take_element<'a>(s: &'a str, tag: &str) -> Option<(&'a str, &'a str)> {
    let s = s.trim_start();
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let rest = s.strip_prefix(&open)?;
    let end = rest.find(&close)?;
    Some((&rest[..end], &rest[end + close.len()..]))
}

fn srgb_to_linear(c: f64) -> f64 {
    if c < 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(c: f64) -> f64 {
    if c < 0.0031308 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// Display P3 → sRGB: linearize → 3×3 matrix → clamp to 0..1 → re-encode.
/// Matrix and steps follow iTerm2-Color-Schemes' `tools/gen.py`, so imported colors match the hex the scheme collection produces itself
fn p3_to_srgb(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    const M: [[f64; 3]; 3] = [
        [1.22494018, -0.22469880, -0.00012973],
        [-0.04205631, 1.04203282, -0.00000601],
        [-0.01963755, -0.07862814, 1.09826365],
    ];
    let l = [srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b)];
    let out = |row: [f64; 3]| linear_to_srgb((row[0] * l[0] + row[1] * l[1] + row[2] * l[2]).clamp(0.0, 1.0));
    (out(M[0]), out(M[1]), out(M[2]))
}

/// Contents of one color dict → `#rrggbb`. A `Color Space` of P3 is converted; sRGB / Calibrated / unspecified values are used as is
fn read_color_dict(body: &str) -> String {
    let (mut r, mut g, mut b) = (0.0, 0.0, 0.0);
    let mut p3 = false;
    let mut rest = body;
    while let Some(pos) = rest.find("<key>") {
        let Some((key, after)) = take_element(&rest[pos..], "key") else { break };
        if key.trim() == "Color Space" {
            p3 = take_element(after, "string").is_some_and(|(v, _)| v.trim() == "P3");
        }
        let value = take_element(after, "real").or_else(|| take_element(after, "integer"));
        let num = value.and_then(|(v, _)| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
        match key.trim() {
            "Red Component" => r = num,
            "Green Component" => g = num,
            "Blue Component" => b = num,
            _ => {}
        }
        rest = after;
    }
    if p3 {
        (r, g, b) = p3_to_srgb(r, g, b);
    }
    format!("#{}{}{}", to_hex2(r), to_hex2(g), to_hex2(b))
}

pub fn parse_itermcolors(xml: &str) -> Result<ParsedItermColors, String> {
    let start = xml.find("<plist").ok_or(ts!("theme.import.no_plist"))?;
    let body = &xml[start..];
    let dict_start = body.find("<dict>").ok_or(ts!("theme.import.no_plist"))?;
    let mut rest = &body[dict_start + "<dict>".len()..];
    let mut colors: Vec<(String, String)> = Vec::new();
    while let Some(pos) = rest.find("<key>") {
        let Some((key, after)) = take_element(&rest[pos..], "key") else {
            return Err(ts!("theme.import.xml_failed").into());
        };
        match take_element(after, "dict") {
            Some((dict, after_dict)) => {
                colors.push((key.trim().to_string(), read_color_dict(dict)));
                rest = after_dict;
            }
            None => rest = after,
        }
    }
    let get = |k: &str| colors.iter().find(|(n, _)| n == k).map(|(_, c)| c.clone());
    let (Some(bg), Some(fg)) = (get("Background Color"), get("Foreground Color")) else {
        return Err(ts!("theme.import.no_colors").into());
    };
    let ansi = (0..16).map(|i| get(&format!("Ansi {i} Color")).unwrap_or_else(|| fg.clone())).collect();
    Ok(ParsedItermColors { selection: get("Selection Color"), bg, fg, ansi })
}

/// Import one file: the id is `imported:<file name without extension>` (the caller replaces same-named themes by id)
pub fn import_itermcolors(file_name: &str, xml: &str) -> Result<ThemeSource, String> {
    let parsed = parse_itermcolors(xml)?;
    let base = file_name.trim();
    let base = if base.to_ascii_lowercase().ends_with(".itermcolors") { &base[..base.len() - ".itermcolors".len()] } else { base };
    let name = if base.trim().is_empty() { ts!("theme.import.default_name").to_string() } else { base.trim().to_string() };
    Ok(ThemeSource {
        id: format!("imported:{name}"),
        name,
        bg: parsed.bg,
        fg: parsed.fg,
        ansi: parsed.ansi,
        selection: parsed.selection,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color(key: &str, r: f64, g: f64, b: f64) -> String {
        format!(
            "<key>{key}</key>\n\t<dict>\n\t\t<key>Alpha Component</key>\n\t\t<real>1</real>\n\t\t<key>Blue Component</key>\n\t\t<real>{b}</real>\n\t\t<key>Color Space</key>\n\t\t<string>sRGB</string>\n\t\t<key>Green Component</key>\n\t\t<real>{g}</real>\n\t\t<key>Red Component</key>\n\t\t<integer>{r}</integer>\n\t</dict>\n"
        )
    }

    /// A color entry with a given color space (values are fractions in 0..1)
    fn color_in(key: &str, space: &str, r: f64, g: f64, b: f64) -> String {
        color(key, 0.0, g, b).replace("<string>sRGB</string>", &format!("<string>{space}</string>")).replace("<integer>0</integer>", &format!("<real>{r}</real>"))
    }

    fn plist(entries: &str) -> String {
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist>\n<plist version=\"1.0\">\n<dict>\n{entries}</dict>\n</plist>\n")
    }

    /// Why test this: iTerm2 colors carry a `Color Space`; using P3 values directly as sRGB looks washed out / off-hue.
    /// Sample from iTerm2-Color-Schemes' Cobalt Next (Ansi 1, P3); the expected value is the hex produced by the collection's own tool
    #[test]
    fn p3_colors_are_converted_to_srgb() {
        let mut e = color("Background Color", 0.0, 0.0, 0.0);
        e += &color("Foreground Color", 1.0, 1.0, 1.0);
        e += &color_in("Ansi 1 Color", "P3", 0.929411768913269, 0.37254902720451355, 0.4901960790157318);
        let p = parse_itermcolors(&plist(&e)).unwrap();
        assert_eq!(p.ansi[1], "#ff527b", "P3 → sRGB（照主题包 tools/gen.py 的算法）");
    }

    /// sRGB / Calibrated / no color space: values are used as is (the scheme collection does the same)
    #[test]
    fn srgb_calibrated_and_unspecified_stay_as_is() {
        for space in ["sRGB", "Calibrated"] {
            let mut e = color("Background Color", 0.0, 0.0, 0.0);
            e += &color("Foreground Color", 1.0, 1.0, 1.0);
            e += &color_in("Ansi 1 Color", space, 0.929411768913269, 0.37254902720451355, 0.4901960790157318);
            assert_eq!(parse_itermcolors(&plist(&e)).unwrap().ansi[1], "#ed5f7d", "{space}");
        }
        let e = "<key>Background Color</key><dict><key>Red Component</key><real>1</real><key>Green Component</key><real>0</real><key>Blue Component</key><real>0</real></dict><key>Foreground Color</key><dict><key>Red Component</key><real>1</real><key>Green Component</key><real>1</real><key>Blue Component</key><real>1</real></dict>";
        assert_eq!(parse_itermcolors(&plist(e)).unwrap().bg, "#ff0000", "没写色彩空间按 sRGB");
    }

    #[test]
    fn parses_bg_fg_selection_and_ansi() {
        let mut e = color("Background Color", 0.0, 0.5, 1.0);
        e += &color("Foreground Color", 1.0, 1.0, 1.0);
        e += &color("Selection Color", 0.2, 0.2, 0.2);
        e += &color("Ansi 1 Color", 1.0, 0.0, 0.0);
        let p = parse_itermcolors(&plist(&e)).unwrap();
        // 0.5*255 = 127.5 → rounds to 128 = 0x80 (same as TS Math.round)
        assert_eq!(p.bg, "#0080ff");
        assert_eq!(p.fg, "#ffffff");
        assert_eq!(p.selection.as_deref(), Some("#333333"));
        assert_eq!(p.ansi.len(), 16);
        assert_eq!(p.ansi[1], "#ff0000");
        assert_eq!(p.ansi[0], "#ffffff", "缺的 ANSI 色用 fg 补");
    }

    #[test]
    fn missing_bg_or_fg_is_an_error() {
        let e = color("Background Color", 0.0, 0.0, 0.0);
        assert!(parse_itermcolors(&plist(&e)).unwrap_err().contains("Foreground"));
        assert!(parse_itermcolors("随便什么").is_err());
    }

    #[test]
    fn import_names_theme_after_file() {
        let mut e = color("Background Color", 0.0, 0.0, 0.0);
        e += &color("Foreground Color", 1.0, 1.0, 1.0);
        let t = import_itermcolors("Gruvbox Material.itermcolors", &plist(&e)).unwrap();
        assert_eq!((t.id.as_str(), t.name.as_str()), ("imported:Gruvbox Material", "Gruvbox Material"));
        assert_eq!(import_itermcolors(".itermcolors", &plist(&e)).unwrap().name, "导入的配色");
    }
}
