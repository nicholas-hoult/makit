//! PTY startup: cwd correction / cwd gate / directory fallback, environment variables, shell integration (ZDOTDIR -> OSC 7), and the OSC 7 byte-stream scan.
//! Counterpart of the Tauri version's `pty_spawn` in `src-tauri/src/pty.rs`; the pure logic lives in core's `pty_prep`, this file only wires it together.
//!
//! Parity checklist invariants 17 / 20:
//! - Login shell (`$SHELL -l`, default /bin/zsh); TERM=xterm-256color, LANG=LC_ALL=en_US.UTF-8;
//!   `MAKIT_PTY_ID=<tab id>` (closing a tab uses it to sweep escaped processes, #3); zsh uses the ZDOTDIR integration, which emits OSC 7 from both chpwd and precmd.
//! - `MAKIT_SESSION_ID` is parsed with `resume_session_id` (the Tauri version matched on "starts with claude -r",
//!   which never matches `clear && claude -r <id>`, the same class of bug as #223 -- not repeated here).
//! - A resume tab starts in the session's original directory (#190); a resume tab whose directory is gone must refuse to start (`cwd-missing:`, #173);
//!   other tabs fall back level by level (ancestor -> home -> `/`) and print one yellow line.
//!
//! Why this is tested separately: wrong environment variables or cwd decisions show up as "resume can't find the session", "closing a tab doesn't kill everything",
//! or "links point at the wrong directory after cd", all of which only appear with a real shell running.

use crate::ts;
use std::collections::HashMap;
#[cfg(unix)]
use std::fs::File;
use std::io::{self};
#[cfg(unix)]
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::tty::{self, ChildEvent, EventedPty, EventedReadWrite};
use makit_core::pty_prep;
use polling::{Event, PollMode, Poller};

use super::osc::Osc7Scanner;

/// Decisions made before spawning
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnPlan {
    /// The directory the shell actually starts in (`~` expanded, fallback applied)
    pub cwd: String,
    /// The resume tab was corrected to the session's original directory (#190): the caller rewrites the persisted tab record accordingly
    pub corrected: Option<String>,
    /// The directory did not exist and a fallback was used: the original directory (for the yellow line)
    pub fell_back_from: Option<String>,
}

/// cwd correction -> cwd gate -> fallback. `Err` is `cwd-missing:<dir>` (handed to the recovery dialog, no red text).
/// `allow_fallback`: `Some(false)` = fallback not allowed (resume tab), `None` = legacy behavior (fall back), `Some(true)` = the user just confirmed (retry)
pub fn plan_spawn(init_command: Option<&str>, requested_cwd: &str, allow_fallback: Option<bool>) -> Result<SpawnPlan, String> {
    let mut cwd = if requested_cwd.trim().is_empty() { "~".to_string() } else { requested_cwd.to_string() };
    let corrected = pty_prep::resume_cwd_correction(init_command, &cwd);
    if let Some(c) = &corrected {
        cwd = c.clone();
    }
    if pty_prep::must_refuse_cwd(&cwd, allow_fallback) {
        return Err(format!("cwd-missing:{cwd}"));
    }
    let expanded = pty_prep::expand_tilde(&cwd);
    let resolved = pty_prep::resolve_existing_cwd(&cwd);
    let fell_back_from = (resolved != expanded).then_some(expanded);
    Ok(SpawnPlan { cwd: resolved, corrected, fell_back_from })
}

/// Child-process environment variables (override the inherited environment)
pub fn build_env(pty_id: Option<&str>, init_command: Option<&str>, shell: &str, home: Option<&Path>) -> HashMap<String, String> {
    let mut env = HashMap::new();
    env.insert("TERM".into(), "xterm-256color".into());
    // A child process started from the GUI may have no locale, and CJK text would come out garbled
    env.insert("LANG".into(), "en_US.UTF-8".into());
    env.insert("LC_ALL".into(), "en_US.UTF-8".into());
    if let Some(id) = pty_id {
        env.insert("MAKIT_PTY_ID".into(), id.into());
    }
    if let Some(sid) = init_command.and_then(pty_prep::resume_session_id) {
        env.insert("MAKIT_SESSION_ID".into(), sid.into());
    }
    if pty_prep::is_zsh(shell) {
        if let Some(home) = home {
            let dir = pty_prep::prepare_zsh_integration(home);
            env.insert("ZDOTDIR".into(), dir.to_string_lossy().into_owned());
            // The `claude` function in the shell integration reads this (#340); the file exists only when the helper is packaged
            let settings = makit_core::statusline_store::settings_path(home);
            if settings.is_file() {
                env.insert("MAKIT_STATUSLINE_SETTINGS".into(), settings.to_string_lossy().into_owned());
            }
        }
    }
    env
}

#[cfg(unix)]
pub fn user_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".into())
}

/// Windows: PowerShell (always present); a configurable shell is a later step (platform matrix P13)
#[cfg(not(unix))]
pub fn user_shell() -> String {
    "powershell.exe".into()
}

/// Arguments the shell is started with: a login shell on unix so `.zprofile` gives the full PATH
pub fn shell_args() -> Vec<String> {
    if cfg!(unix) { vec!["-l".to_string()] } else { Vec::new() }
}

/// The yellow line written into the terminal on fallback (bypasses the PTY, so the shell never runs it as a command)
pub fn fallback_notice(from: &str, to: &str) -> String {
    format!("\x1b[33m{}\x1b[0m\r\n", ts!("terminal.cwd_missing", from = from, to = to))
}

/// Notice written into the pane when the start directory is missing and this tab may not fall back (resume tab); same as the Tauri App.tsx openRecoverDialog.
/// The recovery dialog may be dismissed, or another pane's dialog may already be open (only one at a time) -- this line must be written,
/// otherwise the pane would be a dead screen with no clue. Not red: this is not a fault, the session record is intact, only the key to "where to start" is lost
pub fn cwd_missing_notice(cwd: &str) -> String {
    format!("\r\n\x1b[33m{}\x1b[0m\r\n\x1b[2m{}\x1b[0m", ts!("terminal.cwd_missing_title", cwd = cwd), ts!("terminal.cwd_missing_hint"))
}

#[cfg(unix)]
mod scanning {
    use super::*;

    /// Wraps alacritty's tty: bytes read pass through the OSC 7 scanner first (alacritty's parser does not handle OSC 7),
    /// then are handed to alacritty unchanged. Reads / writes / registration are forwarded to the inner Pty
    pub struct ScanningPty {
        inner: tty::Pty,
        reader: ScanReader,
    }

    pub struct ScanReader {
        file: File,
        scanner: Osc7Scanner,
        cwd: Arc<Mutex<String>>,
    }

    impl Read for ScanReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.file.read(buf)?;
            if crate::terminal::pty_trace::enabled() {
                let f = crate::terminal::pty_trace::clear_flags(&buf[..n]);
                crate::terminal::pty_trace::log(&format!("out {n} {}", f.label()));
            }
            if let Some(last) = self.scanner.feed(&buf[..n]).pop() {
                if let Ok(mut c) = self.cwd.lock() {
                    *c = last;
                }
            }
            Ok(n)
        }
    }

    impl ScanningPty {
        /// `cwd`: the directory reported via OSC 7 is written here (read by the UI thread for link resolution)
        pub fn new(inner: tty::Pty, cwd: Arc<Mutex<String>>) -> io::Result<Self> {
            let file = inner.file().try_clone()?;
            Ok(Self { inner, reader: ScanReader { file, scanner: Osc7Scanner::default(), cwd } })
        }
        pub fn child_pid(&self) -> u32 {
            self.inner.child().id()
        }
    }

    impl EventedReadWrite for ScanningPty {
        type Reader = ScanReader;
        type Writer = File;

        unsafe fn register(&mut self, poll: &Arc<Poller>, interest: Event, mode: PollMode) -> io::Result<()> {
            unsafe { self.inner.register(poll, interest, mode) }
        }
        fn reregister(&mut self, poll: &Arc<Poller>, interest: Event, mode: PollMode) -> io::Result<()> {
            self.inner.reregister(poll, interest, mode)
        }
        fn deregister(&mut self, poll: &Arc<Poller>) -> io::Result<()> {
            self.inner.deregister(poll)
        }
        fn reader(&mut self) -> &mut ScanReader {
            &mut self.reader
        }
        fn writer(&mut self) -> &mut File {
            self.inner.writer()
        }
    }

    impl EventedPty for ScanningPty {
        fn next_child_event(&mut self) -> Option<ChildEvent> {
            self.inner.next_child_event()
        }
    }

    impl OnResize for ScanningPty {
        fn on_resize(&mut self, ws: WindowSize) {
            self.inner.on_resize(ws)
        }
    }


}
#[cfg(unix)]
pub use scanning::{ScanReader, ScanningPty};

/// Windows (ConPTY): alacritty's pty already owns the pipes and does not expose a raw handle to clone, so there is no
/// OSC 7 scanning layer here; the working-directory tracking that depends on it (link resolution) degrades until a
/// PowerShell integration reports the directory another way (platform matrix P13). Everything is passed through.
#[cfg(windows)]
pub struct ScanningPty {
    inner: tty::Pty,
}

#[cfg(windows)]
impl ScanningPty {
    pub fn new(inner: tty::Pty, _cwd: Arc<Mutex<String>>) -> io::Result<Self> {
        Ok(Self { inner })
    }

    pub fn child_pid(&self) -> u32 {
        self.inner.child_watcher().pid().map(|p| p.get()).unwrap_or(0)
    }
}

#[cfg(windows)]
impl EventedReadWrite for ScanningPty {
    type Reader = <tty::Pty as EventedReadWrite>::Reader;
    type Writer = <tty::Pty as EventedReadWrite>::Writer;

    unsafe fn register(&mut self, poll: &Arc<Poller>, interest: Event, mode: PollMode) -> io::Result<()> {
        unsafe { self.inner.register(poll, interest, mode) }
    }
    fn reregister(&mut self, poll: &Arc<Poller>, interest: Event, mode: PollMode) -> io::Result<()> {
        self.inner.reregister(poll, interest, mode)
    }
    fn deregister(&mut self, poll: &Arc<Poller>) -> io::Result<()> {
        self.inner.deregister(poll)
    }
    fn reader(&mut self) -> &mut Self::Reader {
        self.inner.reader()
    }
    fn writer(&mut self) -> &mut Self::Writer {
        self.inner.writer()
    }
}

#[cfg(windows)]
impl EventedPty for ScanningPty {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.inner.next_child_event()
    }
}

#[cfg(windows)]
impl OnResize for ScanningPty {
    fn on_resize(&mut self, ws: WindowSize) {
        self.inner.on_resize(ws)
    }
}

pub fn home_dir() -> Option<PathBuf> {
    // `HOME` first so the fake-HOME dev / selftest setups keep working; the platform home otherwise (`%USERPROFILE%` on Windows)
    std::env::var_os("HOME").map(PathBuf::from).or_else(dirs::home_dir)
}

/// How long the shell has to be quiet before the start-up command is typed into it, and the longest we wait for that.
pub const INIT_QUIET_MS: u64 = 200;
pub const INIT_MAX_WAIT_MS: u64 = 3000;

/// Is the shell ready to have the start-up command (`clear && claude -r <id>`) typed into it?
///
/// Writing it the moment the process exists is too early: zsh and the prompt themes flush the tty input while they set up the line
/// editor, which swallows the first characters of what was typed (the tab showed `lear && claude -r ...`: command not found). The
/// shell is ready once it has printed something (its prompt, or the banner before it) and then gone quiet; a shell that never says
/// anything still gets the command after `INIT_MAX_WAIT_MS`.
pub fn init_command_ready(since_spawn: std::time::Duration, since_last_output: Option<std::time::Duration>) -> bool {
    use std::time::Duration;
    if since_spawn >= Duration::from_millis(INIT_MAX_WAIT_MS) {
        return true;
    }
    matches!(since_last_output, Some(q) if q >= Duration::from_millis(INIT_QUIET_MS))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Why: the first characters of a resume command were eaten when it was typed before the shell had set up its line editor.
    /// Wrong here = `lear && claude -r ...: command not found` in the restored tab after every restart.
    #[test]
    fn init_command_waits_for_output_then_quiet() {
        assert!(!init_command_ready(ms(0), None), "nothing printed yet: the shell is still starting");
        assert!(!init_command_ready(ms(500), None), "silent for 0.5 s is not ready either");
        assert!(!init_command_ready(ms(300), Some(ms(20))), "still printing");
        assert!(!init_command_ready(ms(300), Some(ms(199))));
        assert!(init_command_ready(ms(300), Some(ms(200))), "prompt drawn and quiet");
    }

    #[test]
    fn init_command_goes_out_anyway_after_the_cap() {
        assert!(init_command_ready(ms(INIT_MAX_WAIT_MS), None), "a shell that prints nothing still gets the command");
        assert!(init_command_ready(ms(INIT_MAX_WAIT_MS + 1), Some(ms(5))), "so does one that never stops printing");
    }

    const UUID: &str = "0b8a4b0e-1c2d-4e5f-8a9b-0c1d2e3f4a5b";

    #[test]
    fn env_has_marker_locale_and_session_id() {
        // The resume command may only be built by workspace::model (tests there guard it); use it directly here
        let resume = crate::workspace::model::resume_init_command(UUID, None, None);
        let env = build_env(Some("t_abc"), Some(&resume), "/bin/bash", None);
        assert_eq!(env["TERM"], "xterm-256color");
        assert_eq!(env["LANG"], "en_US.UTF-8");
        assert_eq!(env["LC_ALL"], "en_US.UTF-8");
        assert_eq!(env["MAKIT_PTY_ID"], "t_abc");
        // Same class of bug as #223: a resume command with the `clear && ` prefix must also be injected (the Tauri version's strip_prefix never matched)
        assert_eq!(env["MAKIT_SESSION_ID"], UUID);
        assert!(!env.contains_key("ZDOTDIR"), "bash 不做集成");
    }

    #[test]
    fn session_id_only_for_uuid_shaped_ids() {
        let bad = crate::workspace::model::resume_init_command("../../etc", None, None);
        let env = build_env(None, Some(&bad), "/bin/bash", None);
        assert!(!env.contains_key("MAKIT_SESSION_ID"), "id 会拼进路径，只认 uuid 形状");
        assert!(!env.contains_key("MAKIT_PTY_ID"));
        let env = build_env(None, None, "/bin/bash", None);
        assert!(!env.contains_key("MAKIT_SESSION_ID"));
    }

    #[test]
    fn zsh_gets_zdotdir_integration_emitting_osc7() {
        let home = std::env::temp_dir().join(format!("makit-a-zdot-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let env = build_env(None, None, "/bin/zsh", Some(&home));
        let dir = PathBuf::from(&env["ZDOTDIR"]);
        let rc = std::fs::read_to_string(dir.join(".zshrc")).unwrap();
        assert!(rc.contains("chpwd_functions+=(_makit_emit_cwd)") && rc.contains("precmd_functions+=(_makit_emit_cwd)"));
        assert!(rc.contains("]7;file://"), "发的是 OSC 7");
        assert!(rc.contains(&home.join(".zshrc").display().to_string()), "source 用户自己的 .zshrc");
        assert!(dir.join(".zprofile").exists() && dir.join(".zshenv").exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn cwd_gate_and_fallback() {
        let base = std::env::temp_dir().join(format!("makit-a-cwd-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let gone = base.join("gone").join("deeper");
        let gone_s = gone.to_string_lossy().into_owned();
        // Resume tab (fallback not allowed): refused, with the cwd-missing: prefix
        assert_eq!(plan_spawn(None, &gone_s, Some(false)), Err(format!("cwd-missing:{gone_s}")));
        // Normal tab: fall back level by level to an existing ancestor, and record the original directory (for the yellow line)
        let p = plan_spawn(None, &gone_s, None).unwrap();
        assert_eq!(p.cwd, base.to_string_lossy());
        assert_eq!(p.fell_back_from.as_deref(), Some(gone_s.as_str()));
        // The user confirmed in the recovery dialog (retry): fallback allowed
        assert!(plan_spawn(None, &gone_s, Some(true)).is_ok());
        // Directory exists: unchanged, no yellow line
        let ok = plan_spawn(None, &base.to_string_lossy(), Some(false)).unwrap();
        assert_eq!((ok.cwd.as_str(), ok.fell_back_from.as_deref(), ok.corrected.as_deref()), (&*base.to_string_lossy(), None, None));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cwd_missing_notice_is_yellow_then_dim_no_red() {
        let n = cwd_missing_notice("/gone");
        assert!(n.starts_with("\r\n\x1b[33m原启动目录已不存在: /gone"), "{n}");
        assert!(n.contains("会话记录没丢"), "第二段要说清楚不是故障");
        assert!(!n.contains("\x1b[31m"), "不是红字：不能让用户以为坏了");
    }

    #[test]
    fn notice_is_yellow_and_bypasses_shell() {
        let n = fallback_notice("/a", "/b");
        assert!(n.starts_with("\x1b[33m") && n.contains("原目录不存在: /a → 已切换到: /b"));
    }
}
