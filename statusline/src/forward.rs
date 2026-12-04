//! Running the user's own status line command (#340).
//!
//! Hard limits, because this runs after every assistant message and Claude Code waits for it:
//! - a **deadline** (300 ms in production): when it passes, the whole process group is killed and the caller falls back to
//!   the cached output, so a slow script cannot freeze the status line;
//! - an **output cap** (16 KB in production): a command that floods stdout is killed instead of being copied through;
//! - **process group**: the command runs in its own group, so a timeout also kills whatever it started in the background
//!   (Claude Code cancels a run that is still going when the next one starts);
//! - the depth variable ([`crate::guard::DEPTH_ENV`]) is set for the child, so a command that leads back to the helper
//!   stops at once.
//!
//! A non-zero exit counts as a failure even when it printed something.

use crate::guard::DEPTH_ENV;
use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq)]
pub enum Forward {
    /// The command exited 0 and its stdout fit the cap.
    Output(Vec<u8>),
    /// Spawn failed, non-zero exit, timeout, or too much output.
    Failed,
}

fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    unsafe {
        // negative pid = the whole process group (the child is its leader, see `process_group(0)` below)
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
}

fn wait_until(child: &mut Child, deadline: Instant) -> Option<ExitStatus> {
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Some(st),
            Ok(None) => {
                if Instant::now() >= deadline {
                    return None;
                }
                thread::sleep(Duration::from_millis(1));
            }
            Err(_) => return None,
        }
    }
}

/// Run `cmd` with `sh -c`, feeding it `stdin_data`.
pub fn run_forward(cmd: &str, stdin_data: &[u8], depth: u32, timeout: Duration, max_out: usize) -> Forward {
    let deadline = Instant::now() + timeout;
    let mut c = Command::new("sh");
    c.arg("-c").arg(cmd).env(DEPTH_ENV, depth.to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(_) => return Forward::Failed,
    };
    // Feed stdin from a thread: the command may never read it, and a pipe holds only 64 KB.
    if let Some(mut si) = child.stdin.take() {
        let data = stdin_data.to_vec();
        thread::spawn(move || {
            let _ = si.write_all(&data);
        });
    }
    let mut so = match child.stdout.take() {
        Some(s) => s,
        None => {
            kill_group(&mut child);
            let _ = child.wait();
            return Forward::Failed;
        }
    };
    let (tx, rx) = mpsc::channel::<Option<Vec<u8>>>();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match so.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.len() > max_out {
                        let _ = tx.send(None);
                        return;
                    }
                }
            }
        }
        let _ = tx.send(Some(buf));
    });
    let left = deadline.saturating_duration_since(Instant::now());
    match rx.recv_timeout(left) {
        Ok(Some(buf)) => match wait_until(&mut child, deadline) {
            Some(st) if st.success() => Forward::Output(buf),
            Some(_) => Forward::Failed,
            None => {
                kill_group(&mut child);
                let _ = child.wait();
                Forward::Failed
            }
        },
        // too much output, timeout, or the reader thread went away
        _ => {
            kill_group(&mut child);
            let _ = child.wait();
            Forward::Failed
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const T: Duration = Duration::from_millis(1500);
    const CAP: usize = 16 * 1024;

    #[test]
    fn a_normal_command_returns_its_output() {
        assert_eq!(run_forward("printf hi", b"", 1, T, CAP), Forward::Output(b"hi".to_vec()));
    }

    #[test]
    fn the_input_reaches_the_command() {
        assert_eq!(run_forward("cat", b"abc", 1, T, CAP), Forward::Output(b"abc".to_vec()));
    }

    #[test]
    fn a_non_zero_exit_is_a_failure_even_with_output() {
        assert_eq!(run_forward("printf x; exit 3", b"", 1, T, CAP), Forward::Failed);
    }

    #[test]
    fn a_missing_program_is_a_failure() {
        assert_eq!(run_forward("/nonexistent/program-xyz", b"", 1, T, CAP), Forward::Failed);
    }

    #[test]
    fn stderr_is_not_mixed_into_the_output() {
        assert_eq!(run_forward("printf out; printf err >&2", b"", 1, T, CAP), Forward::Output(b"out".to_vec()));
    }

    #[test]
    fn the_child_sees_the_depth() {
        assert_eq!(run_forward("printf \"$MAKIT_STATUSLINE_DEPTH\"", b"", 1, T, CAP), Forward::Output(b"1".to_vec()));
    }

    #[test]
    fn a_slow_command_is_cut_off_at_the_deadline() {
        let t0 = Instant::now();
        assert_eq!(run_forward("sleep 5", b"", 1, Duration::from_millis(150), CAP), Forward::Failed);
        assert!(t0.elapsed() < Duration::from_millis(1500), "took {:?}", t0.elapsed());
    }

    #[test]
    fn a_background_process_holding_stdout_does_not_hold_us_past_the_deadline() {
        let t0 = Instant::now();
        // the backgrounded sleep inherits stdout, so the pipe never closes on its own
        assert_eq!(run_forward("sleep 5 & printf hi", b"", 1, Duration::from_millis(150), CAP), Forward::Failed);
        assert!(t0.elapsed() < Duration::from_millis(1500), "took {:?}", t0.elapsed());
    }

    #[test]
    fn a_command_that_floods_stdout_is_stopped() {
        let t0 = Instant::now();
        assert_eq!(run_forward("yes | head -c 2000000", b"", 1, T, CAP), Forward::Failed);
        assert!(t0.elapsed() < Duration::from_millis(1500), "took {:?}", t0.elapsed());
    }

    #[test]
    fn a_command_that_never_reads_a_large_input_is_fine() {
        let big = vec![b'x'; 1_000_000];
        assert_eq!(run_forward("printf ok", &big, 1, T, CAP), Forward::Output(b"ok".to_vec()));
    }

    #[test]
    fn a_timeout_kills_what_the_command_started() {
        // the child writes its own pid's group-mates' marker only if it survives past the kill
        let dir = crate::testutil::tmpdir("fwd-kill");
        let marker = dir.join("alive");
        let cmd = format!("(sleep 0.4; touch '{}') & sleep 5", marker.display());
        assert_eq!(run_forward(&cmd, b"", 1, Duration::from_millis(100), CAP), Forward::Failed);
        std::thread::sleep(Duration::from_millis(800));
        assert!(!marker.exists(), "the background job must have been killed with the group");
    }
}
