//! UI language (#71): which language the interface uses, and the checks that keep the two locale files in step.
//!
//! Strings live in `locales/<code>.json`, one per language in `makit_core::i18n::LOCALES` (flat dotted keys,
//! `%{name}` placeholders), and are looked up with `t!("settings.language.title")` (rust-i18n). The preference is
//! `system` (default) or a language code.
//!
//! Why the tests are separate: a missing English key silently falls back to Chinese on screen, and a
//! `%{name}` that only exists in one language shows up as a literal `%{name}` or an empty hole. Neither is
//! visible in a code review, so the locale files are compared mechanically.

use std::collections::BTreeSet;

/// Translate a key into a `String`; takes the same arguments as `t!` (`ts!("sidebar.count", n = 3)`,
/// `ts!(key_variable)`, `ts!("x", locale = "en")`). Always go through `ts!` / `tr!` instead of `t!` directly:
/// they make sure the locale is initialised (Chinese) even where `app::run` never ran, e.g. in unit tests.
#[macro_export]
macro_rules! ts {
    ($($args:tt)*) => {{
        $crate::i18n::ensure_init();
        rust_i18n::t!($($args)*).into_owned()
    }};
}

/// Same as `ts!` but a `SharedString`, ready for `.child(..)` and element labels.
#[macro_export]
macro_rules! tr {
    ($($args:tt)*) => {
        gpui::SharedString::from($crate::ts!($($args)*))
    };
}

/// Make Chinese the locale if nothing has chosen one yet (rust-i18n's own default would be English).
/// `apply` marks the locale as chosen, so this never overrides the user's preference. The "chosen" flag lives in
/// makit-core (it reads the same process-wide locale), so both crates agree.
pub fn ensure_init() {
    makit_core::i18n::ensure_init();
}

/// Preference values stored in `NativeState.language`: `system`, or one of `makit_core::i18n::LOCALES`.
pub const PREF_SYSTEM: &str = "system";
/// What a state file from before the language setting existed meant (the interface was English only).
pub const PREF_EN: &str = "en";

/// Resolve the stored preference to a locale code. A listed language wins; anything else (including `system` and
/// unknown values from a newer version) follows the system: the first preferred language we have a translation for
/// decides, and a system with none of them gets English.
pub fn resolve(pref: &str, system_languages: &[String]) -> &'static str {
    if let Some(code) = makit_core::i18n::LOCALES.iter().copied().find(|c| *c == pref) {
        return code;
    }
    system_languages.iter().find_map(|tag| makit_core::i18n::locale_for_tag(tag)).unwrap_or("en")
}

/// The name of a language written in that language (`日本語`, `Français`), so it stays readable after a wrong switch.
/// Every language file carries the same `settings.language.<code>` lines.
pub fn language_name(code: &str) -> String {
    let key = format!("settings.language.{code}");
    crate::ts!(key.as_str())
}

/// Switch the process-wide locale to the given preference. Self-tests (`MAKIT_NATIVE_SELFTEST`) assert on
/// Chinese text, so they always run in Chinese whatever the preference or system language is.
pub fn apply(pref: &str) {
    let locale = if std::env::var_os("MAKIT_NATIVE_SELFTEST").is_some() {
        "zh"
    } else {
        resolve(pref, &crate::terminal::fonts::system_preferred_languages())
    };
    makit_core::i18n::apply(locale);
}

/// `%{name}` placeholders in a translation, as a set.
pub fn placeholders(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(start) = rest.find("%{") {
        let after = &rest[start + 2..];
        match after.find('}') {
            Some(end) => {
                out.insert(after[..end].to_string());
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn langs(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn explicit_choice_wins_over_system() {
        assert_eq!(resolve("zh", &langs(&["en-US"])), "zh");
        assert_eq!(resolve("en", &langs(&["zh-Hans-CN"])), "en");
        assert_eq!(resolve("ja", &langs(&["en-US"])), "ja");
        assert_eq!(resolve("de", &langs(&["zh-Hans-CN"])), "de");
    }

    #[test]
    fn system_follows_the_first_language_we_have_a_translation_for() {
        assert_eq!(resolve("system", &langs(&["zh-Hans-CN", "en-US"])), "zh");
        assert_eq!(resolve("system", &langs(&["en-GB", "zh-Hans-CN"])), "en");
        assert_eq!(resolve("system", &langs(&["zh-Hant-TW"])), "zh", "traditional Chinese uses the Chinese text for now");
        assert_eq!(resolve("system", &langs(&["it-IT", "ja-JP", "zh-Hant-TW"])), "ja", "unsupported languages are skipped, not decisive");
        assert_eq!(resolve("system", &langs(&["es-419", "en-US"])), "es");
        assert_eq!(resolve("system", &langs(&["fr-CA"])), "fr");
        assert_eq!(resolve("system", &langs(&["pt-BR"])), "pt");
        assert_eq!(resolve("system", &langs(&["de-AT"])), "de");
        assert_eq!(resolve("system", &langs(&["ko-KR"])), "ko");
        assert_eq!(resolve("system", &langs(&["ar-SA"])), "ar");
        assert_eq!(resolve("ar", &langs(&["zh-Hans-CN"])), "ar");
    }

    #[test]
    fn system_without_a_supported_language_gets_english() {
        assert_eq!(resolve("system", &langs(&["it-IT", "nl-NL"])), "en");
        assert_eq!(resolve("system", &langs(&["est-EE"])), "en", "est (Estonian) is not es (Spanish)");
        assert_eq!(resolve("system", &[]), "en");
    }

    #[test]
    fn unknown_preference_behaves_like_system() {
        assert_eq!(resolve("xx", &langs(&["zh-Hans-CN"])), "zh");
        assert_eq!(resolve("", &langs(&["en-US"])), "en");
        assert_eq!(resolve("xx", &langs(&["fr-FR"])), "fr", "a language we do not ship written by a newer version");
    }

    /// The menu shows every language under its own name, and that name is the same line in every language file
    /// (otherwise the menu would change shape when the interface language changes).
    #[test]
    fn language_names_are_native_and_identical_in_every_file() {
        let all = all_locales();
        for code in makit_core::i18n::LOCALES {
            let key = format!("settings.language.{code}");
            let names: Vec<_> = all.iter().map(|(c, m)| (*c, m.get(&key).unwrap_or_else(|| panic!("{c}.json lacks {key}")).clone())).collect();
            assert!(!names[0].1.trim().is_empty(), "{key} is empty");
            for (c, n) in &names {
                assert_eq!(*n, names[0].1, "{key} differs between zh.json and {c}.json");
            }
        }
        let mut seen: Vec<String> = makit_core::i18n::LOCALES.iter().map(|c| all[0].1[&format!("settings.language.{c}")].clone()).collect();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), makit_core::i18n::LOCALES.len(), "two languages share a name");
    }

    #[test]
    fn placeholders_are_extracted() {
        assert_eq!(placeholders("Hello, %{name}"), ["name".to_string()].into());
        assert_eq!(placeholders("%{a} and %{b} and %{a}"), ["a".to_string(), "b".to_string()].into());
        assert!(placeholders("no holes, 100%").is_empty());
        assert!(placeholders("broken %{open").is_empty());
    }

    /// Read a locale file as key → text (skipping `_version`).
    fn load(text: &str) -> BTreeMap<String, String> {
        let v: serde_json::Value = serde_json::from_str(text).expect("locale file is valid JSON");
        v.as_object()
            .expect("locale file is a flat object")
            .iter()
            .filter(|(k, _)| k.as_str() != "_version")
            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_else(|| panic!("{k} must be a string")).to_string()))
            .collect()
    }

    /// Every language file read from disk, key -> text, in `LOCALES` order (zh first: it is the reference).
    fn all_locales() -> Vec<(&'static str, BTreeMap<String, String>)> {
        makit_core::i18n::LOCALES
            .iter()
            .map(|code| {
                let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales").join(format!("{code}.json"));
                let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                (*code, load(&text))
            })
            .collect()
    }

    #[test]
    fn locale_files_match_the_language_list() {
        let mut on_disk: Vec<String> = std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales"))
            .unwrap()
            .flatten()
            .filter_map(|e| e.path().file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect();
        on_disk.sort();
        let mut listed: Vec<String> = makit_core::i18n::LOCALES.iter().map(|s| s.to_string()).collect();
        listed.sort();
        assert_eq!(on_disk, listed);
    }

    #[test]
    fn every_locale_has_the_same_keys_as_zh() {
        let all = all_locales();
        let zh = &all[0].1;
        for (code, map) in &all {
            let missing: Vec<_> = zh.keys().filter(|k| !map.contains_key(*k)).collect();
            let extra: Vec<_> = map.keys().filter(|k| !zh.contains_key(*k)).collect();
            assert!(missing.is_empty(), "{code}.json is missing keys: {missing:?}");
            assert!(extra.is_empty(), "{code}.json has keys zh.json lacks: {extra:?}");
        }
    }

    #[test]
    fn translations_are_not_empty_and_placeholders_match() {
        let all = all_locales();
        let zh = &all[0].1;
        for (code, map) in &all {
            for (k, z) in zh {
                let t = &map[k];
                assert!(!t.trim().is_empty(), "{code}: {k}: empty translation");
                assert_eq!(placeholders(z), placeholders(t), "{code}: {k}: %{{}} placeholders differ from zh");
                assert_eq!(z.matches('\n').count(), t.matches('\n').count(), "{code}: {k}: number of line breaks differs from zh");
            }
        }
    }

    /// The source with every `#[cfg(test)]`-gated item blanked out, line numbers kept, so what is left is what ships.
    /// It used to keep only the text before a file's **first** `#[cfg(test)]`: one test-only helper near the top of
    /// `terminal/mod.rs` hid the 1,100 lines after it, and two untranslated labels shipped from there.
    /// Line-based on rustfmt's layout (braces inside strings would fool a brace counter): a gated item ends at the
    /// first line that starts with `}` at the item's own indentation; an item ending in `;` is one line.
    fn strip_test_items(src: &str) -> String {
        let lines: Vec<&str> = src.lines().collect();
        let mut keep = vec![true; lines.len()];
        let mut i = 0;
        while i < lines.len() {
            let t = lines[i].trim_start();
            let gated = t.starts_with("#[cfg(test)]") || t.starts_with("#[cfg(all(test");
            if !gated {
                i += 1;
                continue;
            }
            // The item: the rest of this line after the attribute, else the next line that is not another attribute
            let after = t.split_once(']').map(|(_, r)| r.trim()).unwrap_or("");
            let mut j = i;
            if after.is_empty() {
                j += 1;
                while j < lines.len() && lines[j].trim_start().starts_with("#[") {
                    j += 1;
                }
            }
            let Some(item) = lines.get(j) else { break };
            let indent = item.len() - item.trim_start().len();
            let one_line = item.trim_end().ends_with(';') || item.trim_end().ends_with(',') || (item.contains('{') && item.matches('{').count() == item.matches('}').count());
            let end = if one_line {
                j
            } else {
                (j + 1..lines.len())
                    .find(|&k| {
                        let l = lines[k];
                        l.len() - l.trim_start().len() == indent && l.trim_start().starts_with('}')
                    })
                    .unwrap_or(lines.len() - 1)
            };
            for k in keep.iter_mut().take(end + 1).skip(i) {
                *k = false;
            }
            i = end + 1;
        }
        lines.iter().zip(&keep).map(|(l, k)| if *k { *l } else { "" }).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn code_after_an_early_test_helper_is_still_scanned() {
        let src = concat!(
            "#[cfg(test)]\n",
            "fn helper() -> u32 {\n",
            "    1\n",
            "}\n",
            "fn shipped() -> &'static str {\n",
            "    \"LABEL\"\n",
            "}\n",
        );
        let out = strip_test_items(src);
        assert!(out.contains("LABEL"), "the shipped function after the gated helper must stay in the scan");
        assert!(!out.contains("helper"), "the gated helper is blanked");
        assert_eq!(out.lines().count(), src.lines().count(), "line numbers in the report stay right");
    }

    #[test]
    fn a_test_module_with_braces_inside_strings_is_skipped_whole() {
        let src = concat!(
            "fn a() {}\n",
            "#[cfg(test)]\n",
            "mod tests {\n",
            "    #[test]\n",
            "    fn t() {\n",
            "        assert_eq!(f(\"cmd-}\"), \"INSIDE\", \"{} msg\");\n",
            "    }\n",
            "}\n",
            "fn b() -> &'static str { \"AFTER\" }\n",
        );
        let out = strip_test_items(src);
        assert!(!out.contains("INSIDE"), "everything in the gated module is blanked, whatever braces its strings hold");
        assert!(out.contains("AFTER"), "code after the module is scanned again");
    }

    #[test]
    fn a_gated_one_line_item_blanks_only_itself() {
        let src = "#[cfg(test)]\nuse std::fmt::Write;\nfn kept() {}\n";
        let out = strip_test_items(src);
        assert!(!out.contains("Write") && out.contains("kept"));
    }

    /// No Chinese string literal may be left in production code (self-tests and `#[cfg(test)]` code are exempt,
    /// they assert on Chinese text): a leftover literal would show up untranslated in the English UI.
    /// Whitelist: stored / compared data values, not display text.
    #[test]
    fn no_chinese_string_literals_in_production_code() {
        const ALLOWED: &[(&str, &str)] = &[
            ("overlays/palette_logic.rs", "\"全部\""),       // persisted filter value for "all types"
        ];
        fn has_cjk(s: &str) -> bool {
            s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
        }
        let mut found = Vec::new();
        let mut stack = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                let name = path.to_string_lossy().replace('\\', "/");
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if !name.ends_with(".rs") || name.contains("selftest") || name.ends_with("flood_test.rs") {
                    continue;
                }
                let src = std::fs::read_to_string(&path).unwrap();
                let production = strip_test_items(&src);
                for (n, line) in production.lines().enumerate() {
                    let code = line.split("//").next().unwrap_or("");
                    if !has_cjk(code) {
                        continue;
                    }
                    let allowed = ALLOWED.iter().any(|(f, lit)| name.ends_with(f) && code.contains(lit));
                    if !allowed {
                        found.push(format!("{}:{}: {}", name.rsplit("src/").next().unwrap(), n + 1, code.trim()));
                    }
                }
            }
        }
        assert!(found.is_empty(), "Chinese literals left in production code:\n{}", found.join("\n"));
    }

    /// Every `t!("key")` in the source must exist, otherwise the screen shows the raw key.
    #[test]
    fn every_key_used_in_source_exists() {
        let zh = all_locales().remove(0).1;
        let mut missing = Vec::new();
        let mut stack = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("i18n.rs") {
                    let src = std::fs::read_to_string(&path).unwrap();
                    for (i, _) in src.match_indices("!(\"") {
                        let before = &src[..i];
                        let name_len = before.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').count();
                        let name = &before[before.len() - name_len..];
                        if name != "t" && name != "tr" && name != "ts" {
                            continue;
                        }
                        let after = &src[i + 3..];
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
        assert!(missing.is_empty(), "t!() keys without a translation: {missing:#?}");
    }
}
