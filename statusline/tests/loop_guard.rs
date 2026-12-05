//! End-to-end loop protection of the real `makit-statusline` binary (#340).
//!
//! Why this is an integration test: the guard is only worth anything if the whole chain (settings lookup, forward, depth
//! variable, fallback) holds with the real executable. The failure these tests guard against is a status line command that
//! leads back to the helper, which would start the helper again and again and fill the terminal with output.
//!
//! Every case must finish quickly, print at most a couple of lines, and print makit's own line (not nothing).

#![cfg(unix)]

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const AFTER: &str = include_str!("fixtures/sample-2-after-first-response.json");

/// The path of the helper, after running it once. A freshly built executable can take seconds on its first start on macOS (the
/// system scans it; 2.2 s measured here, tens of ms afterwards), which is far beyond the 300 ms the helper gives a status line
/// command, so tests that start the helper (directly or through a wrapper) would fail on a first run for no reason of their own.
fn bin() -> &'static str {
    static WARM: std::sync::Once = std::sync::Once::new();
    let path = env!("CARGO_BIN_EXE_makit-statusline");
    WARM.call_once(|| {
        let _ = Command::new(path).env_clear().stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    });
    path
}

fn tmp(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("makit-sl-it-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn set_user_command(home: &Path, cmd: &str) {
    let p = home.join(".claude").join("settings.json");
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, serde_json::json!({"statusLine": {"type": "command", "command": cmd}}).to_string()).unwrap();
}

/// Wrapper scripts append a line here every time they run, so a test can count how often the user's command was started.
fn counter(home: &Path) -> PathBuf {
    home.join("counter")
}

fn invocations(home: &Path) -> usize {
    fs::read_to_string(counter(home)).map(|t| t.lines().count()).unwrap_or(0)
}

/// Run a freshly written script once before the real run. On macOS the first execution of a new file can take seconds (the
/// system scans it; measured 2 s here, 35 ms afterwards), which is far beyond the helper's 300 ms deadline: the helper then
/// rightly cuts the script off, and the wrapper tests would count 0 starts and fail for a reason that has nothing to do with
/// the loop guard.
fn warm_up(script: &Path) {
    let _ = Command::new(script)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("SL_BIN", "/usr/bin/true")
        .env("SL_COUNTER", "/dev/null")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

struct Ran {
    stdout: String,
    elapsed: Duration,
    ok: bool,
}

fn run_bin(home: &Path, stdin: &str, depth: Option<&str>) -> Ran {
    let mut c = Command::new(bin());
    c.env_clear().env("HOME", home).env("PATH", "/usr/bin:/bin").env("SL_BIN", bin()).env("SL_COUNTER", counter(home));
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    if let Some(d) = depth {
        c.env("MAKIT_STATUSLINE_DEPTH", d);
    }
    let t0 = Instant::now();
    let mut child = c.spawn().expect("spawn makit-statusline");
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    Ran { stdout: String::from_utf8_lossy(&out.stdout).into_owned(), elapsed: t0.elapsed(), ok: out.status.success() }
}

fn assert_makits_own_line(r: &Ran) {
    assert!(r.ok, "must exit 0");
    assert!(r.stdout.starts_with("Opus 5.5"), "expected makit's own line, got {:?}", r.stdout);
    assert!(r.stdout.lines().count() <= 2, "no flood: {:?}", r.stdout);
    assert!(r.stdout.len() < 1000, "no flood: {} bytes", r.stdout.len());
    assert!(r.elapsed < Duration::from_secs(2), "took {:?}", r.elapsed);
}

#[test]
fn a_global_status_line_set_to_the_helper_itself_does_not_loop() {
    let home = tmp("global-self");
    set_user_command(&home, bin());
    assert_makits_own_line(&run_bin(&home, AFTER, None));
}

#[test]
fn the_helper_with_arguments_in_the_settings_does_not_loop_either() {
    let home = tmp("global-self-args");
    set_user_command(&home, &format!("'{}' --whatever", bin()));
    assert_makits_own_line(&run_bin(&home, AFTER, None));
}

#[test]
fn a_wrapper_script_that_calls_the_helper_does_not_loop() {
    // The wrapper reaches the helper through an environment variable, so its text never names the helper and the static
    // recognition cannot see it. The depth guard has to stop the second level, and the first level then falls back.
    let home = tmp("wrapper");
    let wrapper = home.join("wrapper.sh");
    fs::write(&wrapper, "#!/bin/sh\necho x >> \"$SL_COUNTER\"\nexec \"$SL_BIN\" \"$@\"\n").unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    warm_up(&wrapper);
    set_user_command(&home, wrapper.to_str().unwrap());
    assert_makits_own_line(&run_bin(&home, AFTER, None));
    // The deadline would also contain a runaway chain, so "finished quickly with one line" cannot tell the depth guard is
    // working. Counting does: the wrapper runs once (started by the first level); the helper it starts is level 2 and
    // returns at once, so it never starts the wrapper again.
    assert_eq!(invocations(&home), 1, "the second level must stop without forwarding");
}

#[test]
fn a_wrapper_that_calls_the_helper_twice_in_a_row_does_not_loop() {
    let home = tmp("wrapper-twice");
    let wrapper = home.join("wrapper.sh");
    fs::write(&wrapper, "#!/bin/sh\necho x >> \"$SL_COUNTER\"\n\"$SL_BIN\"\n\"$SL_BIN\"\nprintf ''\n").unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    warm_up(&wrapper);
    set_user_command(&home, wrapper.to_str().unwrap());
    assert_makits_own_line(&run_bin(&home, AFTER, None));
    assert_eq!(invocations(&home), 1, "neither nested helper may start the wrapper again");
}

#[test]
fn a_symlink_to_the_helper_does_not_loop() {
    let home = tmp("symlink");
    let link = home.join("my-status-line");
    std::os::unix::fs::symlink(bin(), &link).unwrap();
    set_user_command(&home, link.to_str().unwrap());
    assert_makits_own_line(&run_bin(&home, AFTER, None));
}

#[test]
fn an_inherited_depth_makes_the_helper_return_at_once_with_no_output() {
    let home = tmp("depth");
    set_user_command(&home, "printf SHOULD-NOT-RUN");
    let r = run_bin(&home, AFTER, Some("1"));
    assert!(r.ok);
    assert_eq!(r.stdout, "");
    assert!(r.elapsed < Duration::from_secs(1), "took {:?}", r.elapsed);
}

#[test]
fn a_normal_user_command_still_works_through_the_real_binary() {
    let home = tmp("normal");
    set_user_command(&home, "cat >/dev/null; printf 'MY LINE'");
    let r = run_bin(&home, AFTER, None);
    assert!(r.ok);
    assert_eq!(r.stdout, "MY LINE");
}

#[test]
fn garbage_input_never_fails_the_process() {
    let home = tmp("garbage");
    let r = run_bin(&home, "\u{0}\u{1} not json at all", None);
    assert!(r.ok, "Claude Code shows nothing unless the exit code is 0");
}
