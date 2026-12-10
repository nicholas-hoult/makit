//! Translations for the strings makit-core hands to the UI (error messages, recovery details, relative times,
//! transcript notices). The locale is process-wide and set by the UI (`apply`); core only reads it.
//!
//! `ts!("key", name = value)` looks a key up in `core/locales/{zh,en}.json` (Chinese is the fallback). Go through
//! `ts!` rather than `t!` so the locale is initialised (Chinese) when nothing has chosen one, e.g. in unit tests.

/// The interface languages, in the order the settings menu lists them. Each has `locales/<code>.json` in both crates
/// (a test checks the files against this list). Adding a language = add the code here + the two files.
pub const LOCALES: &[&str] = &["zh", "en", "ja", "ko", "es", "fr", "pt", "de", "ar"];

/// The interface language for a system language tag such as `es-419` or `zh-Hant-TW`: the tag's primary subtag must
/// be one of `LOCALES` (so `est-EE` is not Spanish). `None` = not supported.
pub fn locale_for_tag(tag: &str) -> Option<&'static str> {
    let tag = tag.to_ascii_lowercase();
    let primary = tag.split(|c| c == '-' || c == '_').next().unwrap_or("");
    LOCALES.iter().copied().find(|code| *code == primary)
}

static INIT: std::sync::Once = std::sync::Once::new();

/// Make Chinese the locale if nothing has chosen one yet (rust-i18n's own default would be English).
pub fn ensure_init() {
    INIT.call_once(|| rust_i18n::set_locale("zh"));
}

/// Set the process-wide locale (`zh` / `en`) and mark it as chosen, so `ensure_init` never overrides it.
pub fn apply(locale: &str) {
    INIT.call_once(|| {});
    rust_i18n::set_locale(locale);
}

/// Translate a key into a `String`; same arguments as `rust_i18n::t!`.
#[macro_export]
macro_rules! ts {
    ($($args:tt)*) => {{
        $crate::i18n::ensure_init();
        rust_i18n::t!($($args)*).into_owned()
    }};
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    fn load(text: &str) -> BTreeMap<String, String> {
        let v: serde_json::Value = serde_json::from_str(text).expect("locale file is valid JSON");
        v.as_object()
            .expect("locale file is a flat object")
            .iter()
            .filter(|(k, _)| k.as_str() != "_version")
            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_else(|| panic!("{k} must be a string")).to_string()))
            .collect()
    }

    fn placeholders(text: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut rest = text;
        while let Some(i) = rest.find("%{") {
            let after = &rest[i + 2..];
            let Some(end) = after.find('}') else { break };
            out.insert(after[..end].to_string());
            rest = &after[end + 1..];
        }
        out
    }

    /// Every language file read from disk, key -> text, in `LOCALES` order.
    fn all_locales() -> Vec<(&'static str, BTreeMap<String, String>)> {
        super::LOCALES
            .iter()
            .map(|code| {
                let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales").join(format!("{code}.json"));
                let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                (*code, load(&text))
            })
            .collect()
    }

    /// The language list and the files must agree: a file nobody lists is dead weight, a listed language without a file
    /// silently falls back to Chinese on screen.
    #[test]
    fn locale_files_match_the_language_list() {
        let mut on_disk: Vec<String> = std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales"))
            .unwrap()
            .flatten()
            .filter_map(|e| e.path().file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect();
        on_disk.sort();
        let mut listed: Vec<String> = super::LOCALES.iter().map(|s| s.to_string()).collect();
        listed.sort();
        assert_eq!(on_disk, listed);
    }

    /// A missing key silently falls back to Chinese on screen, a `%{x}` that exists in one language only shows up as a
    /// literal `%{x}`: compare every language with the Chinese file mechanically.
    #[test]
    fn every_locale_has_the_same_keys_and_placeholders_as_zh() {
        let all = all_locales();
        let zh = &all[0].1;
        for (code, map) in &all {
            let missing: Vec<_> = zh.keys().filter(|k| !map.contains_key(*k)).collect();
            let extra: Vec<_> = map.keys().filter(|k| !zh.contains_key(*k)).collect();
            assert!(missing.is_empty(), "{code}.json is missing keys: {missing:?}");
            assert!(extra.is_empty(), "{code}.json has keys zh.json lacks: {extra:?}");
            for (k, z) in zh {
                let t = &map[k];
                assert!(!t.trim().is_empty(), "{code}: {k}: empty translation");
                assert_eq!(placeholders(z), placeholders(t), "{code}: {k}: %{{}} placeholders differ from zh");
            }
        }
    }

    #[test]
    fn language_tags_map_to_the_listed_languages() {
        use super::locale_for_tag as f;
        assert_eq!(f("zh-Hans-CN"), Some("zh"));
        assert_eq!(f("zh_TW"), Some("zh"));
        assert_eq!(f("EN-us"), Some("en"));
        assert_eq!(f("es-419"), Some("es"));
        assert_eq!(f("pt-PT"), Some("pt"));
        assert_eq!(f("de"), Some("de"));
        assert_eq!(f("ja-JP"), Some("ja"));
        assert_eq!(f("ko-KR"), Some("ko"));
        assert_eq!(f("ar-EG"), Some("ar"));
        assert_eq!(f("ar"), Some("ar"));
        assert_eq!(f("fr-CA"), Some("fr"));
        assert_eq!(f("est-EE"), None, "only the primary subtag counts: est is not es");
        assert_eq!(f("it-IT"), None);
        assert_eq!(f(""), None);
    }

    /// No Chinese string literal may be left in production code (code under `#[cfg(...test...)]` is exempt).
    #[test]
    fn no_chinese_string_literals_in_production_code() {
        fn has_cjk(s: &str) -> bool {
            s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
        }
        let mut found = Vec::new();
        let mut stack = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                let name = path.to_string_lossy().to_string();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if !name.ends_with(".rs") || name.ends_with("tests.rs") {
                    continue;
                }
                let src = std::fs::read_to_string(&path).unwrap();
                let mut production = String::new();
                for line in src.lines() {
                    if line.contains("#[cfg(") && line.contains("test") {
                        break;
                    }
                    production.push_str(line);
                    production.push('\n');
                }
                for (n, line) in production.lines().enumerate() {
                    let code = line.split("//").next().unwrap_or("");
                    if has_cjk(code) {
                        found.push(format!("{}:{}: {}", name.rsplit("src/").next().unwrap(), n + 1, code.trim()));
                    }
                }
            }
        }
        assert!(found.is_empty(), "Chinese literals left in production code:\n{}", found.join("\n"));
    }

    /// Every `ts!("key")` in the source must exist.
    #[test]
    fn every_key_used_in_source_exists() {
        let zh = load(include_str!("../locales/zh.json"));
        let mut missing = Vec::new();
        let mut stack = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("i18n.rs") {
                    let src = std::fs::read_to_string(&path).unwrap();
                    for (i, _) in src.match_indices("ts!(\"") {
                        let after = &src[i + 5..];
                        if let Some(end) = after.find('"') {
                            let key = &after[..end];
                            if key.contains('.') && !zh.contains_key(key) {
                                missing.push(format!("{}: {key}", path.display()));
                            }
                        }
                    }
                }
            }
        }
        assert!(missing.is_empty(), "ts!() keys without a translation: {missing:#?}");
    }
}
