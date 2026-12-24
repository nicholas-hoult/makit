//! Pure logic for the recover-cwd dialog (where the #217 improvements live).
//!
//! #217: the 「指到新位置」 (point to new location) input used to be **prefilled with the original folder that no longer exists**, so clicking 「指过去并打开」 (point there and open) always failed,
//! and the error used the internal function's wording (`目标目录不存在: …`, "target folder does not exist"). Now:
//! 1. The input is not prefilled (empty + placeholder), with a 「选择目录…」 (choose folder…) button next to it that opens the system picker;
//! 2. Validate while typing: if it's not an existing folder the button is greyed out and the reason shown below, no error after clicking;
//! 4. Errors are reworded for users (`friendly_error`).
//! (Point 3, "don't pop up every time on startup recovery", belongs to the trigger side, packages A / C; here we only ensure one dialog at a time.)

use crate::ts;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelinkCheck {
    /// Not filled in yet: button greyed out, no hint shown
    Empty,
    /// Filled in but unusable: button greyed out, reason shown
    Invalid(String),
    /// Usable: the absolute path after expanding `~`
    Ok(String),
}

/// Validates the 「指到新位置」 (point to new location) input. `home` is used to expand `~` (injected in tests)
pub fn check_relink_target(input: &str, home: Option<&Path>) -> RelinkCheck {
    let t = input.trim();
    if t.is_empty() {
        return RelinkCheck::Empty;
    }
    let home = home.map(|h| h.to_path_buf()).or_else(dirs::home_dir);
    let expanded = if t == "~" {
        home.map(|h| h.display().to_string())
    } else if let Some(rest) = t.strip_prefix("~/").or_else(|| t.strip_prefix("~\\")) {
        home.map(|h| h.join(rest).display().to_string())
    } else {
        Some(t.to_string())
    };
    let Some(mut p) = expanded else { return RelinkCheck::Invalid(ts!("recover.check.no_home").into()) };
    if !Path::new(&p).is_absolute() {
        return RelinkCheck::Invalid(ts!("recover.check.not_absolute").into());
    }
    // Trailing separators go (same spelling as the cwd in the session record), but never the root itself (`/`, `C:\`)
    while (p.ends_with('/') || p.ends_with(std::path::MAIN_SEPARATOR)) && Path::new(&p).parent().is_some() {
        p.pop();
    }
    let path = Path::new(&p);
    if path.is_dir() {
        RelinkCheck::Ok(p)
    } else if path.exists() {
        RelinkCheck::Invalid(ts!("recover.check.is_file").into())
    } else {
        RelinkCheck::Invalid(ts!("recover.check.missing").into())
    }
}

/// Backend (makit_core::recovery) error → user-facing wording
pub fn friendly_error(e: &str) -> String {
    if makit_core::recovery::is_target_missing_error(e) {
        ts!("recover.check.missing").into()
    } else {
        e.to_string()
    }
}

/// Dialog copy comes in two flavors: sessions keyed by cwd (claude) and not keyed by folder (codex, empty storage_folder).
/// Before the session is loaded, use the claude wording (by far the common case)
pub fn keyed_by_cwd(storage_folder: Option<&str>) -> bool {
    storage_folder.map(|s| !s.is_empty()).unwrap_or(true)
}

/// One item in the dropdown
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Point to an existing folder (`why` says where this candidate came from)
    Relink { path: String, why: &'static str },
    /// Recreate an empty folder at the original path
    Recreate,
    /// Open the system folder picker
    Pick,
}

/// Which options the dropdown offers when the launch folder is missing (#239, modeled on Claude Code's list picker):
/// the session's most recent folder → the nearest surviving ancestor of the original → home, then 「重建原目录」 (recreate original folder) 「选择其他目录…」 (choose another folder…).
/// Candidates are deduplicated; `is_dir` is injected in tests
pub fn choices(orig: &str, last_cwd: Option<&str>, home: Option<&str>, is_dir: &dyn Fn(&str) -> bool) -> Vec<Choice> {
    let mut out: Vec<Choice> = Vec::new();
    let add = |path: &str, why: &'static str, out: &mut Vec<Choice>| {
        let dup = out.iter().any(|c| matches!(c, Choice::Relink { path: p, .. } if p == path));
        if !path.is_empty() && path != orig && !dup && is_dir(path) {
            out.push(Choice::Relink { path: path.to_string(), why });
        }
    };
    if let Some(l) = last_cwd {
        add(l, "recover.suggest.last_cwd", &mut out);
    }
    // The nearest surviving ancestor of the original folder (not the filesystem root: not a meaningful working folder)
    let mut cur = Path::new(orig).parent();
    while let Some(p) = cur {
        let s = p.to_string_lossy();
        if s == "/" || s.is_empty() {
            break;
        }
        if is_dir(&s) {
            add(&s, "recover.suggest.parent", &mut out);
            break;
        }
        cur = p.parent();
    }
    if let Some(h) = home {
        add(h, "recover.suggest.home", &mut out);
    }
    out.push(Choice::Recreate);
    out.push(Choice::Pick);
    out
}

/// Arrow keys move the selection, wrapping at both ends
pub fn step(sel: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    (sel as i64 + delta as i64).rem_euclid(len as i64) as usize
}

/// The folder a recovered session remembers: the one chosen in the picker first, otherwise the last cwd in the jsonl.
/// Why test this: with only the jsonl, after choosing 「上级目录」 (parent folder) the session has to say something before it's remembered, and reopening from the sidebar shows the picker again
pub fn remembered_dir<'a>(chosen: Option<&'a str>, last_cwd: &'a str) -> &'a str {
    chosen.filter(|s| !s.is_empty()).unwrap_or(last_cwd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_directory_wins_over_last_cwd() {
        assert_eq!(remembered_dir(Some("/a/上级"), "/a/项目"), "/a/上级");
    }

    #[test]
    fn falls_back_to_last_cwd_without_a_choice() {
        assert_eq!(remembered_dir(None, "/a/项目"), "/a/项目");
        assert_eq!(remembered_dir(Some(""), "/a/项目"), "/a/项目", "空的选择不算");
        assert_eq!(remembered_dir(None, ""), "", "什么都没有：返回空，调用方不走静默路径");
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("makit-recover-test-{}-{name}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d
    }

    #[test]
    fn empty_input_just_disables() {
        assert_eq!(check_relink_target("", None), RelinkCheck::Empty);
        assert_eq!(check_relink_target("   ", None), RelinkCheck::Empty);
    }

    #[test]
    fn missing_dir_is_explained_before_clicking() {
        let gone = tmp("gone").join("不存在");
        let RelinkCheck::Invalid(msg) = check_relink_target(gone.to_str().unwrap(), None) else { panic!() };
        assert!(msg.contains("不存在") && msg.contains("已有的目录"), "{msg}");
        assert!(!msg.contains("目标目录不存在:"), "不暴露内部措辞");
    }

    #[test]
    fn relative_path_and_file_are_rejected() {
        assert!(matches!(check_relink_target("code/proj", None), RelinkCheck::Invalid(m) if m.contains("绝对路径")));
        let d = tmp("file");
        let f = d.join("a.txt");
        std::fs::write(&f, "x").unwrap();
        assert!(matches!(check_relink_target(f.to_str().unwrap(), None), RelinkCheck::Invalid(m) if m.contains("文件")));
    }

    #[test]
    fn existing_dir_ok_with_tilde_and_trim() {
        let d = tmp("ok");
        assert_eq!(check_relink_target(&format!("  {}  ", d.display()), None), RelinkCheck::Ok(d.display().to_string()));
        let home = d.parent().unwrap();
        let name = d.file_name().unwrap().to_str().unwrap();
        assert_eq!(check_relink_target(&format!("~/{name}"), Some(home)), RelinkCheck::Ok(d.display().to_string()), "~ 展开成 home");
        assert_eq!(check_relink_target("~", Some(home)), RelinkCheck::Ok(home.display().to_string()));
        // Trailing / is stripped (matching how cwd is written in session records)
        assert_eq!(check_relink_target(&format!("{}/", d.display()), None), RelinkCheck::Ok(d.display().to_string()));
    }

    #[test]
    fn friendly_errors() {
        assert!(friendly_error("目标目录不存在: /a/b").contains("请选一个已有的目录"));
        assert!(!friendly_error("目标目录不存在: /a/b").contains("目标目录不存在:"));
        assert_eq!(friendly_error("父目录也不存在：/x。…"), "父目录也不存在：/x。…", "本来就是给人看的原样保留");
    }

    #[test]
    fn codex_is_not_keyed_by_cwd() {
        assert!(keyed_by_cwd(None));
        assert!(keyed_by_cwd(Some("-Users-me-p")));
        assert!(!keyed_by_cwd(Some("")));
    }

    fn dirs(list: &[&'static str]) -> impl Fn(&str) -> bool {
        let set: Vec<String> = list.iter().map(|s| s.to_string()).collect();
        move |p: &str| set.iter().any(|s| s == p)
    }

    fn relink(path: &str, why: &'static str) -> Choice {
        Choice::Relink { path: path.into(), why }
    }

    #[test]
    fn choices_prefer_last_cwd_then_nearest_ancestor_then_home() {
        let is_dir = dirs(&["/w/a", "/w", "/Users/me", "/w/a/b"]);
        let got = choices("/w/a/b/c/d", Some("/w/a"), Some("/Users/me"), &is_dir);
        assert_eq!(
            got,
            vec![
                relink("/w/a", "recover.suggest.last_cwd"),
                relink("/w/a/b", "recover.suggest.parent"),
                relink("/Users/me", "recover.suggest.home"),
                Choice::Recreate,
                Choice::Pick,
            ]
        );
    }

    #[test]
    fn choices_skip_missing_and_duplicate_candidates() {
        // last_cwd is gone too and equals the original, the ancestor is home: no duplicate entries
        let is_dir = dirs(&["/Users/me"]);
        let got = choices("/Users/me/proj/x", Some("/Users/me/proj/x"), Some("/Users/me"), &is_dir);
        assert_eq!(got, vec![relink("/Users/me", "recover.suggest.parent"), Choice::Recreate, Choice::Pick]);
        // No candidates at all: recreate and pick are still there
        assert_eq!(choices("/gone", None, None, &dirs(&[])), vec![Choice::Recreate, Choice::Pick]);
    }

    #[test]
    fn ancestor_search_never_offers_the_filesystem_root() {
        let got = choices("/gone/x", None, None, &dirs(&["/"]));
        assert_eq!(got, vec![Choice::Recreate, Choice::Pick]);
    }

    #[test]
    fn arrow_keys_wrap_around() {
        assert_eq!(step(0, 4, 1), 1);
        assert_eq!(step(3, 4, 1), 0, "到底回顶");
        assert_eq!(step(0, 4, -1), 3, "到顶回底");
        assert_eq!(step(0, 0, 1), 0, "空列表不越界");
    }
}
