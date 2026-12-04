//! The last good output of the user's own status line command (#340).
//!
//! When the user's command times out, fails or prints nothing, the helper prints this instead, so the status line does not
//! go blank or stall. One file per project directory (different projects can have different status line commands).
//! Written only when the content changed, through a temporary file and a rename, so a reader never sees half a file.

use std::fs;
use std::path::{Path, PathBuf};

/// A short stable key for a project directory (FNV-1a, 64 bit). `None` (no project dir in the input) has its own key.
pub fn key_for(project_dir: Option<&str>) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in project_dir.unwrap_or("").bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

pub fn path_for(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("last-{key}"))
}

/// The cached output, `None` when there is none or it is empty.
pub fn read_last(path: &Path) -> Option<Vec<u8>> {
    let b = fs::read(path).ok()?;
    if b.is_empty() {
        None
    } else {
        Some(b)
    }
}

/// Store `bytes` unless the file already holds exactly that. Returns whether it wrote. Errors are swallowed on purpose:
/// failing to cache must never break the status line.
pub fn write_if_changed(path: &Path, bytes: &[u8]) -> bool {
    if read_last(path).as_deref() == Some(bytes) {
        return false;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    if fs::write(&tmp, bytes).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tmpdir;

    #[test]
    fn keys_are_stable_and_differ_per_project() {
        assert_eq!(key_for(Some("/a/b")), key_for(Some("/a/b")));
        assert_ne!(key_for(Some("/a/b")), key_for(Some("/a/c")));
        assert_ne!(key_for(None), key_for(Some("/a/b")));
        assert_eq!(key_for(Some("/a/b")).len(), 16);
    }

    #[test]
    fn nothing_cached_reads_as_none() {
        let d = tmpdir("cache-none");
        assert_eq!(read_last(&path_for(&d, "k")), None);
    }

    #[test]
    fn writes_once_then_skips_identical_content() {
        let d = tmpdir("cache-write");
        let p = path_for(&d.join("nested"), "k");
        assert!(write_if_changed(&p, b"hello"), "first write creates the directory and the file");
        assert_eq!(read_last(&p).as_deref(), Some(&b"hello"[..]));
        assert!(!write_if_changed(&p, b"hello"), "same content is not rewritten");
        assert!(write_if_changed(&p, b"hello2"));
        assert_eq!(read_last(&p).as_deref(), Some(&b"hello2"[..]));
    }

    #[test]
    fn no_temporary_files_are_left_behind() {
        let d = tmpdir("cache-tmp");
        let p = path_for(&d, "k");
        write_if_changed(&p, b"x");
        write_if_changed(&p, b"y");
        let left: Vec<_> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, vec!["last-k".to_string()]);
    }

    #[test]
    fn an_empty_cache_file_counts_as_none() {
        let d = tmpdir("cache-empty");
        let p = path_for(&d, "k");
        fs::write(&p, b"").unwrap();
        assert_eq!(read_last(&p), None);
    }
}
