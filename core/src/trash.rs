//! Deleted sessions (#372): `~/.makit/trash/<session_id>/`. A delete moves the session's conversation file (and the folder Claude Code
//! keeps beside it for sub-agents / tool results) there instead of erasing it, with a `meta.json` saying where it came from, so a mistaken
//! delete can be undone. Entries older than [`KEEP_SECS`] are removed for good the next time something is deleted.
//!
//! The session id arrives from outside programs (MCP), so it is checked before it is ever joined into a path.

use std::fs;
use std::path::{Path, PathBuf};

/// How long a deleted session stays recoverable: 30 days.
pub const KEEP_SECS: u64 = 30 * 24 * 3600;

/// Session ids are UUIDs or Codex's `rollout-...` names; anything that could climb out of a directory is not one.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn trash_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".makit").join("trash"))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Move the session's files into the trash and drop old entries. The session must not be running (the caller checks).
pub fn trash_session(session_id: &str) -> Result<(), String> {
    if !valid_id(session_id) {
        return Err("bad session id".into());
    }
    let base = trash_dir().ok_or("no home directory")?;
    let (file, tool) = crate::sessions::locate_session_file(session_id).ok_or("session not found")?;
    let tool = match tool {
        crate::transcript::Tool::Claude => "claude",
        _ => "codex",
    };
    let now = now_secs();
    trash_file_in(&base, session_id, &file, tool, now)?;
    purge_expired_in(&base, now, KEEP_SECS);
    Ok(())
}

/// Bring a deleted session back to where it was. Returns the restored file.
pub fn restore_session(session_id: &str) -> Result<PathBuf, String> {
    if !valid_id(session_id) {
        return Err("bad session id".into());
    }
    restore_in(&trash_dir().ok_or("no home directory")?, session_id)
}

fn meta_path(entry: &Path) -> PathBuf {
    entry.join("meta.json")
}

fn trash_file_in(base: &Path, session_id: &str, file: &Path, tool: &str, now: u64) -> Result<(), String> {
    let entry = base.join(session_id);
    if entry.exists() {
        return Err("this session is already in the trash".into());
    }
    let name = file.file_name().and_then(|n| n.to_str()).ok_or("bad session file")?.to_string();
    // Claude Code keeps sub-agent transcripts and tool results in a folder named like the session, next to its file
    let side = file.parent().map(|p| p.join(session_id)).filter(|p| p.is_dir());
    fs::create_dir_all(&entry).map_err(|e| format!("cannot create the trash entry: {e}"))?;
    let meta = serde_json::json!({
        "session_id": session_id,
        "tool": tool,
        "original_path": file.to_string_lossy(),
        "file": name,
        "side_dir": side.as_ref().map(|p| p.to_string_lossy().to_string()),
        "trashed_at": now,
    });
    let undo = |e: String| {
        let _ = fs::remove_dir_all(&entry);
        e
    };
    fs::write(meta_path(&entry), meta.to_string()).map_err(|e| undo(format!("cannot write the trash note: {e}")))?;
    fs::rename(file, entry.join(&name)).map_err(|e| undo(format!("cannot move the session file: {e}")))?;
    if let Some(side) = side {
        if let Err(e) = fs::rename(&side, entry.join("side")) {
            // Put the main file back so a half-deleted session never exists
            let _ = fs::rename(entry.join(&name), file);
            return Err(undo(format!("cannot move the session folder: {e}")));
        }
    }
    Ok(())
}

fn restore_in(base: &Path, session_id: &str) -> Result<PathBuf, String> {
    let entry = base.join(session_id);
    let meta: serde_json::Value = fs::read_to_string(meta_path(&entry)).ok().and_then(|s| serde_json::from_str(&s).ok()).ok_or("not in the trash")?;
    let original = PathBuf::from(meta["original_path"].as_str().ok_or("bad trash note")?);
    let name = meta["file"].as_str().ok_or("bad trash note")?;
    if original.exists() {
        return Err("a session file is already there".into());
    }
    if let Some(parent) = original.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::rename(entry.join(name), &original).map_err(|e| format!("cannot move the session file back: {e}"))?;
    if let Some(side) = meta["side_dir"].as_str() {
        let _ = fs::rename(entry.join("side"), side);
    }
    let _ = fs::remove_dir_all(&entry);
    Ok(original)
}

/// Remove entries trashed more than `keep` seconds before `now`. Returns how many went. Entries without a readable note are left alone.
fn purge_expired_in(base: &Path, now: u64, keep: u64) -> usize {
    let Ok(rd) = fs::read_dir(base) else { return 0 };
    let mut n = 0;
    for e in rd.flatten() {
        let entry = e.path();
        let at = fs::read_to_string(meta_path(&entry)).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()).and_then(|m| m["trashed_at"].as_u64());
        if at.is_some_and(|t| now.saturating_sub(t) > keep) && fs::remove_dir_all(&entry).is_ok() {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    // Why these tests exist: delete is the one action here that destroys a user's conversation. What is checked is that nothing
    // is erased (it can be restored byte for byte), that a hostile id cannot reach outside the folders, and that old entries go.

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mk-trash-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn ids_that_could_leave_a_directory_are_not_ids() {
        assert!(valid_id("5f0c2c9e-1a2b-4c3d-8e9f-0123456789ab"));
        assert!(valid_id("rollout-2026-12-26T10-00-00-abc_def"));
        for bad in ["", "..", "../x", "a/b", "a\\b", ".hidden", "a b", "a\0b", &"x".repeat(201)] {
            assert!(!valid_id(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_trashed_session_is_moved_not_erased_and_comes_back_unchanged() {
        let d = scratch("roundtrip");
        let proj = d.join("projects").join("p1");
        fs::create_dir_all(proj.join("s1")).unwrap();
        fs::write(proj.join("s1.jsonl"), "line1\nline2\n").unwrap();
        fs::write(proj.join("s1").join("sub.jsonl"), "sub").unwrap();
        let base = d.join("trash");

        trash_file_in(&base, "s1", &proj.join("s1.jsonl"), "claude", 1000).unwrap();
        assert!(!proj.join("s1.jsonl").exists() && !proj.join("s1").exists(), "gone from where Claude Code looks");
        assert_eq!(fs::read_to_string(base.join("s1").join("s1.jsonl")).unwrap(), "line1\nline2\n");
        assert!(base.join("s1").join("side").join("sub.jsonl").exists());

        let back = restore_in(&base, "s1").unwrap();
        assert_eq!(back, proj.join("s1.jsonl"));
        assert_eq!(fs::read_to_string(&back).unwrap(), "line1\nline2\n");
        assert_eq!(fs::read_to_string(proj.join("s1").join("sub.jsonl")).unwrap(), "sub");
        assert!(!base.join("s1").exists(), "the trash entry is cleared once restored");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn trashing_twice_or_restoring_over_a_new_file_is_refused_and_loses_nothing() {
        let d = scratch("refuse");
        let proj = d.join("projects").join("p1");
        fs::create_dir_all(&proj).unwrap();
        fs::write(proj.join("s1.jsonl"), "old").unwrap();
        let base = d.join("trash");
        trash_file_in(&base, "s1", &proj.join("s1.jsonl"), "claude", 1).unwrap();

        fs::write(proj.join("s1.jsonl"), "new").unwrap();
        assert!(trash_file_in(&base, "s1", &proj.join("s1.jsonl"), "claude", 2).is_err(), "the earlier copy is not overwritten");
        assert_eq!(fs::read_to_string(proj.join("s1.jsonl")).unwrap(), "new", "the refused delete left the file where it was");
        assert!(restore_in(&base, "s1").is_err(), "a session file is already there");
        assert_eq!(fs::read_to_string(base.join("s1").join("s1.jsonl")).unwrap(), "old", "the trashed copy survives the refusal");
        assert!(restore_in(&base, "nope").is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn only_entries_older_than_the_keep_time_are_purged() {
        let d = scratch("purge");
        let proj = d.join("projects").join("p1");
        fs::create_dir_all(&proj).unwrap();
        for (id, at) in [("old", 100u64), ("fresh", 5000)] {
            fs::write(proj.join(format!("{id}.jsonl")), id).unwrap();
            trash_file_in(&d.join("trash"), id, &proj.join(format!("{id}.jsonl")), "claude", at).unwrap();
        }
        fs::create_dir_all(d.join("trash").join("stray")).unwrap(); // no note: not ours to judge
        assert_eq!(purge_expired_in(&d.join("trash"), 6000, 1000), 1);
        assert!(!d.join("trash").join("old").exists());
        assert!(d.join("trash").join("fresh").exists());
        assert!(d.join("trash").join("stray").exists());
        let _ = fs::remove_dir_all(&d);
    }
}
