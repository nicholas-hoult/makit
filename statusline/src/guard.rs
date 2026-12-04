//! Loop protection for the status line helper (#340).
//!
//! The helper runs the user's own status line command. If that command turns out to be the helper itself (configured
//! directly, through a symlink, or through a wrapper script), a naive forward would start another helper, which starts
//! another, and the terminal fills up with output. Two independent layers stop that:
//!
//! 1. **Depth**: every forwarded child gets `MAKIT_STATUSLINE_DEPTH`. A helper that finds it already set (depth > 1)
//!    returns at once, printing nothing. This one needs no guessing, so it is the real safety net.
//! 2. **Recognition**: before forwarding, look at the configured command and skip it when it is us. This is best effort
//!    (a wrapper script is recognised by its text), and it makes the common cases cheap and the output right: when the
//!    command is us we print makit's own line instead of an empty one.
//!
//! The tests cover the cases that must neither hang nor flood: the command is us directly, through a symlink, through
//! a wrapper script, and the depth guard.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub const DEPTH_ENV: &str = "MAKIT_STATUSLINE_DEPTH";
/// The helper's file name. A command whose real file has this name is us, wherever it is installed (a dev build and
/// the released app are both "us").
pub const BIN_NAME: &str = "makit-statusline";

/// Depth of this run: the inherited value plus one. A missing or unparsable value counts as 0.
pub fn next_depth(inherited: Option<&str>) -> u32 {
    inherited.and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0).saturating_add(1)
}

/// Depth greater than 1 means we were started by ourselves (directly or through a wrapper): stop at once.
pub fn must_stop(depth: u32) -> bool {
    let _ = depth;
    false // MUTATION: depth guard disabled
}

fn unquote(word: &str) -> &str {
    let w = word.trim();
    for q in ['"', '\''] {
        if let Some(inner) = w.strip_prefix(q) {
            return inner.trim_end_matches(q);
        }
    }
    w
}

fn expand(word: &str, home: Option<&Path>) -> Option<PathBuf> {
    for prefix in ["~/", "$HOME/", "${HOME}/"] {
        if let Some(rest) = word.strip_prefix(prefix) {
            return Some(home?.join(rest));
        }
    }
    Some(PathBuf::from(word))
}

/// The program a command line starts with: first word, quotes removed, `~` / `$HOME` expanded. A bare name is looked up
/// in `path_env`.
pub fn first_program(cmd: &str, home: Option<&Path>, path_env: Option<&OsStr>) -> Option<PathBuf> {
    let t = cmd.trim_start();
    let first = if let Some(rest) = t.strip_prefix('"') {
        rest.split('"').next()?
    } else if let Some(rest) = t.strip_prefix('\'') {
        rest.split('\'').next()?
    } else {
        t.split_whitespace().next()?
    };
    if first.is_empty() {
        return None;
    }
    let p = expand(first, home)?;
    if p.components().count() > 1 || first.contains('/') {
        return Some(p);
    }
    // bare name: first match on PATH
    std::env::split_paths(path_env?).map(|d| d.join(first)).find(|c| c.is_file())
}

/// Whether the file's first 8 KB mention the helper (by name or by its exact path). Wrapper scripts show up this way.
pub fn script_wraps_self(file: &Path, self_exe: &Path) -> bool {
    use std::io::Read;
    let mut buf = vec![0u8; 8192];
    let n = match std::fs::File::open(file).and_then(|mut f| f.read(&mut buf)) {
        Ok(n) => n,
        Err(_) => return false,
    };
    let text = String::from_utf8_lossy(&buf[..n]);
    if text.contains(BIN_NAME) {
        return true;
    }
    let me = self_exe.to_string_lossy();
    !me.is_empty() && text.contains(me.as_ref())
}

/// Is the configured status line command the helper itself, directly or through a symlink or wrapper script?
pub fn is_self_command(cmd: &str, self_exe: &Path, home: Option<&Path>, path_env: Option<&OsStr>) -> bool {
    // `env X=1 makit-statusline`, `sh -c 'makit-statusline'` and the like
    if cmd.contains(BIN_NAME) {
        return true;
    }
    let me = std::fs::canonicalize(self_exe).ok();
    let is_us = |p: &Path| -> bool {
        let canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        canon.file_name().and_then(|n| n.to_str()) == Some(BIN_NAME) || me.as_deref() == Some(canon.as_path())
    };
    if let Some(prog) = first_program(cmd, home, path_env) {
        if is_us(&prog) || (prog.is_file() && script_wraps_self(&prog, self_exe)) {
            return true;
        }
    }
    // `sh /path/wrapper.sh`: look at the other path-like words too (a handful is enough)
    for word in cmd.split_whitespace().skip(1).take(8) {
        let w = unquote(word);
        if !w.contains('/') {
            continue;
        }
        if let Some(p) = expand(w, home) {
            if is_us(&p) || (p.is_file() && script_wraps_self(&p, self_exe)) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tmpdir;
    use std::fs;

    #[test]
    fn depth_counts_up_from_the_inherited_value() {
        assert_eq!(next_depth(None), 1);
        assert_eq!(next_depth(Some("1")), 2);
        assert_eq!(next_depth(Some(" 3 ")), 4);
        assert_eq!(next_depth(Some("junk")), 1, "an unparsable value counts as 0");
        assert_eq!(next_depth(Some("4294967295")), u32::MAX, "no overflow");
    }

    #[test]
    fn only_the_first_level_runs() {
        assert!(!must_stop(1));
        assert!(must_stop(2));
        assert!(must_stop(9));
    }

    #[test]
    fn the_command_is_us_when_it_is_the_helper_itself() {
        let me = Path::new("/nonexistent/Contents/MacOS/makit-statusline");
        assert!(is_self_command("/nonexistent/Contents/MacOS/makit-statusline", me, None, None));
        assert!(is_self_command("'/Applications/makit.app/Contents/MacOS/makit-statusline' --x", me, None, None));
        assert!(is_self_command("\"/Applications/makit.app/Contents/MacOS/makit-statusline\"", me, None, None));
        assert!(is_self_command("env FOO=1 makit-statusline", me, None, None), "name anywhere in the command");
        assert!(is_self_command("sh -c 'makit-statusline'", me, None, None));
    }

    #[test]
    fn tilde_and_home_are_expanded_before_checking() {
        let home = tmpdir("home");
        let bin = home.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join(BIN_NAME), "x").unwrap();
        let me = Path::new("/elsewhere/app");
        assert!(is_self_command("~/bin/makit-statusline", me, Some(home.as_path()), None));
        assert!(is_self_command("$HOME/bin/makit-statusline", me, Some(home.as_path()), None));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_the_helper_is_us_even_under_another_name() {
        let d = tmpdir("symlink");
        let real = d.join(BIN_NAME);
        fs::write(&real, "bin").unwrap();
        let link = d.join("my-status");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let me = Path::new("/elsewhere/app");
        assert!(is_self_command(link.to_str().unwrap(), me, None, None), "canonical name is the helper's");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_our_own_executable_is_us_even_if_it_was_renamed() {
        let d = tmpdir("symlink-exe");
        let exe = d.join("renamed-binary");
        fs::write(&exe, "bin").unwrap();
        let link = d.join("alias");
        std::os::unix::fs::symlink(&exe, &link).unwrap();
        assert!(is_self_command(link.to_str().unwrap(), &exe, None, None));
    }

    #[test]
    fn a_wrapper_script_that_calls_the_helper_is_us() {
        let d = tmpdir("wrapper");
        let script = d.join("wrap.sh");
        fs::write(&script, "#!/bin/sh\nexec /opt/makit.app/Contents/MacOS/makit-statusline \"$@\"\n").unwrap();
        let me = Path::new("/elsewhere/app");
        assert!(is_self_command(script.to_str().unwrap(), me, None, None), "script run directly");
        assert!(is_self_command(&format!("sh {}", script.display()), me, None, None), "script passed to an interpreter");
        assert!(is_self_command(&format!("bash '{}'", script.display()), me, None, None), "quoted path");
    }

    #[test]
    fn a_wrapper_that_names_our_exact_path_is_us() {
        let d = tmpdir("wrapper-path");
        let exe = d.join("odd-name");
        fs::write(&exe, "bin").unwrap();
        let script = d.join("w.sh");
        fs::write(&script, format!("#!/bin/sh\n{} \"$@\"\n", exe.display())).unwrap();
        assert!(is_self_command(script.to_str().unwrap(), &exe, None, None));
    }

    #[test]
    fn an_unrelated_command_is_not_us() {
        let d = tmpdir("other");
        let script = d.join("mine.sh");
        fs::write(&script, "#!/bin/sh\ncat >/dev/null\nprintf hello\n").unwrap();
        let me = Path::new("/elsewhere/Contents/MacOS/makit-statusline");
        assert!(!is_self_command(script.to_str().unwrap(), me, None, None));
        assert!(!is_self_command(&format!("sh {}", script.display()), me, None, None));
        assert!(!is_self_command("/nonexistent/some-script.sh", me, None, None));
        assert!(!is_self_command("echo hi", me, None, None));
        assert!(!is_self_command("", me, None, None));
    }

    #[test]
    fn a_bare_name_is_looked_up_on_the_path() {
        let d = tmpdir("path");
        fs::write(d.join(BIN_NAME), "x").unwrap();
        // not named makit-statusline in the command text, but found on PATH under a different file: use a wrapper
        let script = d.join("tool");
        fs::write(&script, "#!/bin/sh\nexec makit-statusline\n").unwrap();
        let path = std::env::join_paths([d.as_path()]).unwrap();
        assert!(is_self_command("tool", Path::new("/elsewhere/app"), None, Some(path.as_os_str())));
    }

    #[test]
    fn first_program_handles_quotes_and_empty_input() {
        assert_eq!(first_program("  '/a b/c' x", None, None), Some(PathBuf::from("/a b/c")));
        assert_eq!(first_program("\"/a/b\" x", None, None), Some(PathBuf::from("/a/b")));
        assert_eq!(first_program("", None, None), None);
        assert_eq!(first_program("   ", None, None), None);
    }
}
