//! Finding the user's own `statusLine` command (#340).
//!
//! makit's `--settings` entry replaces the user's status line rather than adding to it (checked on a real session), so the
//! helper has to run the user's command itself. This module reads it from the same files Claude Code reads, in Claude
//! Code's order: project-local, project, user. (The `--settings` layer is ours and is skipped; managed settings are not
//! read.)

use serde_json::Value;
use std::path::Path;

fn command_in(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let sl = v.get("statusLine")?;
    if let Some(t) = sl.get("type").and_then(Value::as_str) {
        if t != "command" {
            return None;
        }
    }
    let c = sl.get("command")?.as_str()?.trim();
    if c.is_empty() {
        None
    } else {
        Some(c.to_string())
    }
}

/// The user's status line command, highest-precedence file that sets one.
pub fn find_original(project_dir: Option<&Path>, home: &Path) -> Option<String> {
    if let Some(p) = project_dir {
        for name in ["settings.local.json", "settings.json"] {
            if let Some(c) = command_in(&p.join(".claude").join(name)) {
                return Some(c);
            }
        }
    }
    command_in(&home.join(".claude").join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tmpdir;
    use std::fs;

    fn put(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    fn sl(cmd: &str) -> String {
        format!(r#"{{"statusLine":{{"type":"command","command":"{cmd}","padding":0}}}}"#)
    }

    #[test]
    fn project_local_beats_project_beats_user() {
        let home = tmpdir("set-home");
        let proj = tmpdir("set-proj");
        put(&home, ".claude/settings.json", &sl("user"));
        assert_eq!(find_original(Some(proj.as_path()), &home).as_deref(), Some("user"));
        put(&proj, ".claude/settings.json", &sl("project"));
        assert_eq!(find_original(Some(proj.as_path()), &home).as_deref(), Some("project"));
        put(&proj, ".claude/settings.local.json", &sl("local"));
        assert_eq!(find_original(Some(proj.as_path()), &home).as_deref(), Some("local"));
    }

    #[test]
    fn no_project_dir_reads_the_user_file_only() {
        let home = tmpdir("set-home2");
        put(&home, ".claude/settings.json", &sl("user"));
        assert_eq!(find_original(None, &home).as_deref(), Some("user"));
    }

    #[test]
    fn nothing_configured_is_none() {
        let home = tmpdir("set-home3");
        assert_eq!(find_original(None, &home), None);
        put(&home, ".claude/settings.json", r#"{"model":"x"}"#);
        assert_eq!(find_original(None, &home), None);
    }

    #[test]
    fn a_broken_or_odd_file_is_skipped_not_fatal() {
        let home = tmpdir("set-home4");
        let proj = tmpdir("set-proj4");
        put(&proj, ".claude/settings.local.json", "{ not json");
        put(&proj, ".claude/settings.json", r#"{"statusLine":{"type":"static","command":"x"}}"#);
        put(&home, ".claude/settings.json", &sl("user"));
        assert_eq!(find_original(Some(proj.as_path()), &home).as_deref(), Some("user"), "unparsable and non-command layers fall through");
    }

    #[test]
    fn an_empty_command_does_not_count() {
        let home = tmpdir("set-home5");
        put(&home, ".claude/settings.json", &sl("   "));
        assert_eq!(find_original(None, &home), None);
    }
}
