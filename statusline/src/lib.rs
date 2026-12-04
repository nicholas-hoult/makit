//! makit's status line helper (#340).
//!
//! Claude Code runs one command as the status line after every assistant message (and when a session starts), passing a
//! JSON document on stdin and showing what the command prints. makit starts its sessions with `--settings` pointing at
//! this helper, so every session reports to makit. The helper:
//!
//! 1. stops at once when it was started by itself ([`guard`]);
//! 2. keeps a few fields of the JSON and sends them to makit over `hook.sock` without waiting ([`snapshot`]);
//! 3. runs the user's own status line command, so nothing the user had disappears ([`settings`], [`forward`]);
//! 4. prints that command's output, or the last good output when it failed or timed out ([`cache`]), or makit's own line
//!    when there is no usable command ([`generate`]).
//!
//! It is a separate binary with almost no dependencies because it is started after every assistant message and the whole
//! time budget is process start-up.

pub mod cache;
pub mod forward;
pub mod generate;
pub mod guard;
pub mod settings;
pub mod snapshot;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long the user's own command may run before the cached output is used instead.
pub const FORWARD_TIMEOUT: Duration = Duration::from_millis(300);
/// More output than this from the user's command is treated as a flood and the command is killed.
pub const MAX_FORWARD_OUTPUT: usize = 16 * 1024;
/// How much of stdin is read.
pub const MAX_STDIN: u64 = 64 * 1024;
/// How long to wait for the send to makit, in the worst case. Normally the send finishes while the user's command runs.
pub const SEND_WAIT: Duration = Duration::from_millis(20);

/// Everything the run depends on, so tests can supply their own.
#[derive(Debug, Clone)]
pub struct Env {
    pub depth_env: Option<String>,
    pub home: PathBuf,
    pub self_exe: PathBuf,
    pub path_env: Option<OsString>,
    /// `hook.sock`; `None` skips reporting.
    pub sock: Option<PathBuf>,
    pub cache_dir: PathBuf,
    pub timeout: Duration,
    pub max_out: usize,
    pub now_secs: i64,
}

impl Env {
    pub fn from_process() -> Env {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let have_home = !home.as_os_str().is_empty();
        Env {
            depth_env: std::env::var(guard::DEPTH_ENV).ok(),
            sock: have_home.then(|| home.join(".claude").join("makit").join("hook.sock")),
            cache_dir: home.join(".cache").join("makit").join("statusline"),
            home,
            self_exe: std::env::current_exe().unwrap_or_default(),
            path_env: std::env::var_os("PATH"),
            timeout: FORWARD_TIMEOUT,
            max_out: MAX_FORWARD_OUTPUT,
            now_secs: now_ms() as i64 / 1000,
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[cfg(unix)]
fn send_line_blocking(sock: &Path, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    let mut s = UnixStream::connect(sock)?;
    s.set_write_timeout(Some(SEND_WAIT))?;
    s.write_all(line.as_bytes())?;
    s.write_all(b"\n")
}

#[cfg(not(unix))]
fn send_line_blocking(_sock: &Path, _line: &str) -> std::io::Result<()> {
    Ok(())
}

/// Start the send on a thread so a stuck socket can never hold the status line up; the result is collected at the end,
/// waiting at most [`SEND_WAIT`]. No retry, no reply expected: when makit is not listening the message is simply dropped.
fn send_in_background(sock: &Path, line: String) -> std::sync::mpsc::Receiver<std::io::Result<()>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let sock = sock.to_path_buf();
    std::thread::spawn(move || {
        let _ = tx.send(send_line_blocking(&sock, &line));
    });
    rx
}

fn project_dir_of(input: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(input).ok()?;
    v.pointer("/workspace/project_dir").and_then(|p| p.as_str()).map(str::to_string)
}

fn is_blank(b: &[u8]) -> bool {
    b.iter().all(|c| c.is_ascii_whitespace())
}

/// One status line run: what to print for this stdin. Never fails; the worst case is an empty output.
pub fn run(input: &[u8], env: &Env) -> Vec<u8> {
    let depth = guard::next_depth(env.depth_env.as_deref());
    if guard::must_stop(depth) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(input);
    let snap = snapshot::parse_statusline(&text);

    let pending = match (&snap, &env.sock) {
        (Some(s), Some(sock)) => Some(send_in_background(sock, s.to_line(now_ms()))),
        _ => None,
    };

    let project_dir = project_dir_of(&text);
    let cache_path = cache::path_for(&env.cache_dir, &cache::key_for(project_dir.as_deref()));
    let mut out: Option<Vec<u8>> = None;
    if let Some(cmd) = settings::find_original(project_dir.as_deref().map(Path::new), &env.home) {
        if !guard::is_self_command(&cmd, &env.self_exe, Some(env.home.as_path()), env.path_env.as_deref()) {
            match forward::run_forward(&cmd, input, depth, env.timeout, env.max_out) {
                forward::Forward::Output(o) if !is_blank(&o) => {
                    cache::write_if_changed(&cache_path, &o);
                    out = Some(o);
                }
                // timeout, error, flood or blank: the last good output keeps the status line alive
                _ => out = cache::read_last(&cache_path),
            }
        }
    }
    let out = out.unwrap_or_else(|| match &snap {
        Some(s) => {
            let mut line = generate::default_line(s, env.now_secs).into_bytes();
            line.push(b'\n');
            line
        }
        None => Vec::new(),
    });

    if let Some(rx) = pending {
        let _ = rx.recv_timeout(SEND_WAIT);
    }
    out
}

/// Scratch directories for tests.
#[cfg(test)]
pub(crate) mod testutil {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub fn tmpdir(tag: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("makit-sl-{}-{}-{}", tag, std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testutil::tmpdir;
    use std::fs;
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::time::Instant;

    const AFTER: &str = include_str!("../tests/fixtures/sample-2-after-first-response.json");

    fn env_in(home: &Path) -> Env {
        Env {
            depth_env: None,
            home: home.to_path_buf(),
            self_exe: PathBuf::from("/nonexistent/Contents/MacOS/makit-statusline"),
            path_env: None,
            sock: None,
            cache_dir: home.join("cache"),
            timeout: Duration::from_millis(400),
            max_out: MAX_FORWARD_OUTPUT,
            now_secs: 1_796_400_000,
        }
    }

    fn set_user_command(home: &Path, cmd: &str) {
        let p = home.join(".claude").join("settings.json");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, serde_json::json!({"statusLine": {"type": "command", "command": cmd}}).to_string()).unwrap();
    }

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn text(v: &[u8]) -> String {
        String::from_utf8_lossy(v).into_owned()
    }

    #[test]
    fn no_user_command_prints_makits_own_line() {
        let home = tmpdir("run-own");
        let out = text(&run(AFTER.as_bytes(), &env_in(&home)));
        assert!(out.starts_with("Opus 5.5 · ctx 6%"), "{out}");
        assert_eq!(out.lines().count(), 1);
    }

    #[test]
    fn the_users_command_output_is_passed_through_and_cached() {
        let home = tmpdir("run-fwd");
        set_user_command(&home, "printf USER-LINE");
        let env = env_in(&home);
        assert_eq!(text(&run(AFTER.as_bytes(), &env)), "USER-LINE");
        let cached = cache::read_last(&cache::path_for(&env.cache_dir, &cache::key_for(Some("/Users/me/proj")))).map(|b| text(&b));
        assert_eq!(cached.as_deref(), Some("USER-LINE"));
    }

    #[test]
    fn a_failing_command_falls_back_to_the_last_good_output() {
        let home = tmpdir("run-fallback");
        let env = env_in(&home);
        set_user_command(&home, "printf GOOD");
        assert_eq!(text(&run(AFTER.as_bytes(), &env)), "GOOD");
        set_user_command(&home, "exit 1");
        assert_eq!(text(&run(AFTER.as_bytes(), &env)), "GOOD", "error: reuse the cache");
        set_user_command(&home, ":");
        assert_eq!(text(&run(AFTER.as_bytes(), &env)), "GOOD", "blank output: reuse the cache");
    }

    #[test]
    fn a_slow_command_is_cut_off_and_falls_back_without_stalling() {
        let home = tmpdir("run-slow");
        let mut env = env_in(&home);
        env.timeout = Duration::from_millis(150);
        set_user_command(&home, "sleep 5");
        let t0 = Instant::now();
        let out = text(&run(AFTER.as_bytes(), &env));
        assert!(t0.elapsed() < Duration::from_millis(1500), "took {:?}", t0.elapsed());
        assert!(out.starts_with("Opus 5.5"), "no cache yet, so makit's own line: {out}");
    }

    #[test]
    fn a_slow_command_uses_the_cache_when_there_is_one() {
        let home = tmpdir("run-slow-cache");
        let mut env = env_in(&home);
        set_user_command(&home, "printf GOOD");
        assert_eq!(text(&run(AFTER.as_bytes(), &env)), "GOOD");
        env.timeout = Duration::from_millis(150);
        set_user_command(&home, "sleep 5");
        assert_eq!(text(&run(AFTER.as_bytes(), &env)), "GOOD");
    }

    #[test]
    fn depth_above_one_returns_immediately_and_reports_nothing() {
        let home = tmpdir("run-depth");
        let d = tmpdir("run-depth-sock");
        let sock = d.join("hook.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut env = env_in(&home);
        env.sock = Some(sock);
        env.depth_env = Some("1".into());
        let marker = home.join("ran");
        set_user_command(&home, &format!("touch '{}'", marker.display()));
        assert!(run(AFTER.as_bytes(), &env).is_empty());
        assert!(!marker.exists(), "must not forward");
        assert!(listener.accept().is_err(), "must not report");
    }

    #[test]
    fn a_command_that_is_the_helper_is_never_run_and_makits_line_is_printed() {
        let home = tmpdir("run-self");
        let marker = home.join("ran");
        // a wrapper that names the helper, and would leave a marker if it were executed
        let wrapper = script(&home, "wrap.sh", &format!("touch '{}'\nexec /opt/makit.app/Contents/MacOS/makit-statusline", marker.display()));
        set_user_command(&home, wrapper.to_str().unwrap());
        let out = text(&run(AFTER.as_bytes(), &env_in(&home)));
        assert!(!marker.exists(), "a recognised wrapper must not be executed");
        assert!(out.starts_with("Opus 5.5"), "{out}");
    }

    #[test]
    fn the_snapshot_is_sent_to_makit_as_one_line() {
        let home = tmpdir("run-send");
        let d = tmpdir("run-send-sock");
        let sock = d.join("hook.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        let mut env = env_in(&home);
        env.sock = Some(sock);
        let reader = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            let mut s = String::new();
            c.read_to_string(&mut s).unwrap();
            s
        });
        let _ = run(AFTER.as_bytes(), &env);
        let got = reader.join().unwrap();
        assert!(got.ends_with('\n') && got.matches('\n').count() == 1, "{got:?}");
        let s = snapshot::Snapshot::from_line(&got).expect("makit can read what we sent");
        assert_eq!(s.five_hour.unwrap().used_pct, 35.0);
    }

    #[test]
    fn nobody_listening_costs_nothing_and_changes_nothing() {
        let home = tmpdir("run-nosock");
        let mut env = env_in(&home);
        env.sock = Some(home.join("missing.sock"));
        let t0 = Instant::now();
        let out = text(&run(AFTER.as_bytes(), &env));
        assert!(out.starts_with("Opus 5.5"), "{out}");
        assert!(t0.elapsed() < Duration::from_millis(500), "took {:?}", t0.elapsed());
    }

    #[test]
    fn unparsable_input_is_forwarded_but_not_reported() {
        let home = tmpdir("run-junk");
        set_user_command(&home, "printf OK");
        assert_eq!(text(&run(b"not json", &env_in(&home))), "OK");
        let home2 = tmpdir("run-junk2");
        assert!(run(b"not json", &env_in(&home2)).is_empty(), "nothing to forward and nothing to say");
    }
}
