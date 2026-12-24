//! Logging (#254): written to `~/.claude/makit/logs/makit.<date>.log`, rotated daily, kept for 7 days.
//!
//! Why: once packaged as a .app, stderr goes nowhere, so when something breaks (hook won't install, state file unreadable, PTY won't start, crash)
//! neither the user nor we have any clue. After public release users will paste logs into issues, so **the home folder is always replaced with `~` before writing**,
//! and only our own events are logged, never conversation content or terminal output.
//!
//! Structure: the pure logic (`redact`, `diagnostics`, `format_panic`, `log_dir_in`) is tested; `init` installs the tracing subscriber + panic hook.
//! Library code always uses `log::{info,warn,error}!`; tracing-subscriber's `tracing-log` feature routes them to the same subscriber (third-party `log` output such as GPUI's comes along too).

use crate::ts;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use chrono::{Local, NaiveDate};

/// Log folder `<home>/.claude/makit/logs` (same data folder as perf.log; moves with it under #249)
pub fn log_dir_in(home: &Path) -> PathBuf {
    home.join(".claude").join("makit").join("logs")
}

pub fn log_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| log_dir_in(&h))
}

/// Replaces the home folder in text with `~`, and any other `/Users/<name>` with `/Users/<user>` (other users' paths shouldn't leak either).
/// The home folder only matches on a **path boundary**: `/Users/me` must not eat part of `/Users/me2/x`
pub fn redact(text: &str, home: &str) -> String {
    use regex::Regex;
    let home = home.trim_end_matches('/');
    let mut out = text.to_string();
    if !home.is_empty() {
        // The home folder must be followed by a path boundary (slash / end / a non-filename char), otherwise /Users/me would eat the front of /Users/me2
        let re = Regex::new(&format!(r"{}(/|$|[^A-Za-z0-9._-])", regex::escape(home))).expect("an escaped home folder is always a valid regex");
        out = re.replace_all(&out, "~$1").into_owned();
    }
    // Any remaining /Users/<name> is another user's path; drop the name too
    let others = Regex::new(r#"/Users/[^/\s"'`:;,)\]]+"#).expect("fixed regex");
    others.replace_all(&out, "/Users/<user>").into_owned()
}

/// Writer that runs `redact` before writing to `inner`; tracing's fmt layer does one `write_all` per event line, so per-line redaction is enough
pub struct RedactWriter<W: Write> {
    pub inner: W,
    pub home: String,
}

impl<W: Write> Write for RedactWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let line = redact(&String::from_utf8_lossy(buf), &self.home);
        self.inner.write_all(line.as_bytes())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Wraps any `MakeWriter` so every writer it makes redacts
pub struct RedactMakeWriter<M> {
    pub inner: M,
    pub home: String,
}

impl<'a, M: tracing_subscriber::fmt::MakeWriter<'a>> tracing_subscriber::fmt::MakeWriter<'a> for RedactMakeWriter<M> {
    type Writer = RedactWriter<M::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        RedactWriter { inner: self.inner.make_writer(), home: self.home.clone() }
    }
}

/// Default filter: our own events at info and above, third parties such as GPUI only warn and above; override with e.g. `MAKIT_LOG=debug`
const DEFAULT_FILTER: &str = "info,gpui=warn";
/// How many days of log files to keep
const KEEP_DAYS: usize = 7;

fn daily_file_name(date: NaiveDate) -> String {
    format!("makit.{}.log", date.format("%Y-%m-%d"))
}

/// Old logs to delete: only `makit.<date>.log` files, keeping the newest `keep` by date (filename order is date order)
fn expired_files(names: &[String], keep: usize) -> Vec<String> {
    let mut logs: Vec<&String> = names.iter().filter(|n| n.starts_with("makit.") && n.ends_with(".log")).collect();
    logs.sort();
    let cut = logs.len().saturating_sub(keep);
    logs[..cut].iter().map(|s| s.to_string()).collect()
}

type DayFile = Option<(NaiveDate, File)>;

/// Writer that rotates files by **local** date: after local midnight it switches to a new file and deletes files past the retention period.
/// Not tracing-appender's `DAILY`, which rotates by UTC, so in UTC+8 logs from 0–8 am would land in the previous day's file
pub struct LocalDailyFiles {
    dir: PathBuf,
    keep: usize,
    current: Mutex<DayFile>,
}

impl LocalDailyFiles {
    pub fn new(dir: PathBuf, keep: usize) -> Self {
        Self { dir, keep, current: Mutex::new(None) }
    }

    fn writer_for(&self, today: NaiveDate) -> DailyWriter<'_> {
        let mut guard = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().map(|(d, _)| *d) != Some(today) {
            *guard = OpenOptions::new().create(true).append(true).open(self.dir.join(daily_file_name(today))).ok().map(|f| (today, f));
            self.prune();
        }
        DailyWriter(guard)
    }

    fn prune(&self) {
        let names: Vec<String> = std::fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        for old in expired_files(&names, self.keep) {
            let _ = std::fs::remove_file(self.dir.join(old));
        }
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LocalDailyFiles {
    type Writer = DailyWriter<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        self.writer_for(Local::now().date_naive())
    }
}

pub struct DailyWriter<'a>(MutexGuard<'a, DayFile>);

impl Write for DailyWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self.0.as_mut() {
            Some((_, f)) => f.write_all(buf).map(|_| buf.len()),
            None => Ok(buf.len()),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self.0.as_mut() {
            Some((_, f)) => f.flush(),
            None => Ok(()),
        }
    }
}

fn macos_version() -> String {
    std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "?".into())
}

/// One-line description of the current OS, shared by diagnostics and the startup log
pub fn os_description() -> String {
    format!("{} {}", std::env::consts::OS, macos_version())
}

/// Sets up logging: file (daily rotation, 7 days kept, redacted) + stderr (still visible during development), routes `log::` output, logs panics, writes a startup line.
/// Failing to create the log folder / a subscriber already installed is not fatal: there is just no file log and the app runs as usual
pub fn init() {
    use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

    let home = dirs::home_dir().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
    let filter = EnvFilter::try_from_env("MAKIT_LOG").unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    let timer = fmt::time::ChronoLocal::rfc_3339();
    let file_layer = log_dir().and_then(|dir| {
        std::fs::create_dir_all(&dir).ok()?;
        let files = LocalDailyFiles::new(dir, KEEP_DAYS);
        Some(fmt::layer().with_ansi(false).with_timer(timer.clone()).with_writer(RedactMakeWriter { inner: files, home: home.clone() }))
    });
    let stderr_layer = fmt::layer().with_ansi(false).with_timer(timer).with_writer(std::io::stderr);
    let _ = tracing_subscriber::registry().with(filter).with(file_layer).with(stderr_layer).try_init();

    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(panic payload is not a string)".into());
        let location = info.location().map(|l| (l.file(), l.line()));
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        log::error!("{}", format_panic(&message, location, &backtrace));
        previous(info);
    }));

    log::info!(
        "makit {} started: {} ({}), log folder {}",
        env!("CARGO_PKG_VERSION"),
        os_description(),
        std::env::consts::ARCH,
        log_dir().map(|d| d.display().to_string()).unwrap_or_else(|| "(could not be created)".into())
    );
}

/// The last `n` lines of the newest log file (for diagnostics); empty when there is no log
pub fn recent_lines(n: usize) -> Vec<String> {
    let Some(dir) = log_dir() else { return vec![] };
    let mut files: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "log")).collect();
    files.sort();
    let Some(last) = files.pop() else { return vec![] };
    let text = std::fs::read_to_string(last).unwrap_or_default();
    let lines: Vec<String> = text.lines().map(String::from).collect();
    lines[lines.len().saturating_sub(n)..].to_vec()
}

/// The full text 「复制诊断信息」 (Copy diagnostics) puts on the clipboard
pub fn diagnostics_text() -> String {
    let home = dirs::home_dir().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = log_dir().map(|d| d.display().to_string()).unwrap_or_default();
    diagnostics(env!("CARGO_PKG_VERSION"), &os_description(), std::env::consts::ARCH, &dir, &recent_lines(50), &home)
}

/// Content of 「复制检查结果」 (Copy check results) (#283): the environment check report, home folder redacted (same rule as diagnostics)
pub fn doctor_text(checks: &[makit_core::doctor::Check]) -> String {
    let home = dirs::home_dir().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
    redact(&makit_core::doctor::report_text(checks), &home)
}

/// A panic as one log entry: message + location + backtrace (backtrace indented on the following lines for readability)
pub fn format_panic(message: &str, location: Option<(&str, u32)>, backtrace: &str) -> String {
    let at = match location {
        Some((file, line)) => format!("{file}:{line}"),
        None => "unknown location".to_string(),
    };
    let mut s = format!("panic：{message}（{at}）");
    for l in backtrace.lines() {
        s.push_str("\n    ");
        s.push_str(l);
    }
    s
}

/// Content of 「复制诊断信息」 (Copy diagnostics): version, OS, log folder, plus the last few log lines. No conversation or terminal output
pub fn diagnostics(version: &str, os: &str, arch: &str, log_dir: &str, recent: &[String], home: &str) -> String {
    let mut s = ts!("diagnostics.header", version = version, os = os, arch = arch, log_dir = log_dir);
    for l in recent {
        s.push_str(l);
        s.push('\n');
    }
    // Redact the whole thing again: whichever part above brought in a path, the output never contains the home folder
    redact(&s, home)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why test this: if redaction misses, a user pasting logs into a public issue leaks their system username (`/Users/<name>`).
    /// With the wrong boundary it either misses (`/Users/me/` not replaced) or over-matches (`/Users/me2` becomes `~2`)
    #[test]
    fn doctor_report_has_no_home_path() {
        let c = makit_core::doctor::Check {
            id: "x",
            level: makit_core::doctor::Level::Warn,
            title: "t".into(),
            detail: "在 /Users/me/.npm-global/bin/claude".into(),
            fix: String::new(),
        };
        let text = makit_core::doctor::report_text(&[c]);
        assert!(!redact(&text, "/Users/me").contains("/Users/me"));
        assert!(redact(&text, "/Users/me").contains("~/.npm-global/bin/claude"));
    }

    #[test]
    fn home_dir_becomes_tilde() {
        assert_eq!(redact("读 /Users/me/.claude/x.json 失败", "/Users/me"), "读 ~/.claude/x.json 失败");
        assert_eq!(redact("cwd=/Users/me", "/Users/me"), "cwd=~", "结尾也算边界");
        assert_eq!(redact("a=/Users/me/p b=/Users/me/q", "/Users/me"), "a=~/p b=~/q", "每处都换");
    }

    #[test]
    fn similar_prefix_is_not_cut_in_half() {
        assert_eq!(redact("/Users/me2/x", "/Users/me"), "/Users/<user>/x", "me2 不是家目录，但仍是别人的用户名路径");
    }

    #[test]
    fn other_users_paths_are_masked_too() {
        assert_eq!(redact("scp /Users/alice/a /Users/bob/b", "/Users/me"), "scp /Users/<user>/a /Users/<user>/b");
    }

    #[test]
    fn empty_home_and_trailing_slash_are_handled() {
        assert_eq!(redact("/tmp/x", ""), "/tmp/x", "家目录未知：不动");
        assert_eq!(redact("/Users/me/a", "/Users/me/"), "~/a", "家目录带结尾斜杠也行");
    }

    #[test]
    fn writer_redacts_every_write_and_reports_the_original_length() {
        let mut w = RedactWriter { inner: Vec::new(), home: "/Users/me".into() };
        let line = b"open /Users/me/.claude/makit failed\n";
        assert_eq!(w.write(line).unwrap(), line.len(), "返回原始长度，调用方才不会重试");
        assert_eq!(String::from_utf8(w.inner).unwrap(), "open ~/.claude/makit failed\n");
    }

    #[test]
    fn log_dir_is_under_the_makit_data_dir() {
        assert_eq!(log_dir_in(Path::new("/h")), PathBuf::from("/h/.claude/makit/logs"));
    }

    #[test]
    fn panic_line_has_message_location_and_backtrace() {
        let s = format_panic("boom", Some(("src/a.rs", 12)), "0: foo\n1: bar");
        assert!(s.contains("panic") && s.contains("boom") && s.contains("src/a.rs:12"), "{s}");
        assert!(s.contains("0: foo") && s.contains("1: bar"));
        assert!(format_panic("x", None, "").contains("unknown location"));
    }

    #[test]
    fn diagnostics_has_environment_and_no_home_path() {
        let recent = vec!["INFO 启动".to_string(), "WARN 读 /Users/me/.claude/x 失败".to_string()];
        let s = diagnostics("0.1.0", "macos 26.0", "x86_64", "/Users/me/.claude/makit/logs", &recent, "/Users/me");
        assert!(s.contains("makit 0.1.0") && s.contains("macos 26.0") && s.contains("x86_64"), "{s}");
        assert!(s.contains("~/.claude/makit/logs"), "日志目录脱敏：{s}");
        assert!(s.contains("INFO 启动") && s.contains("读 ~/.claude/x 失败"), "最近日志也脱敏：{s}");
        assert!(!s.contains("/Users/me"), "任何地方都不能出现家目录：{s}");
    }

    /// Why test this: rotating by UTC would put UTC+8 logs from 0–8 am each day into "yesterday's" file
    #[test]
    fn daily_file_name_uses_the_given_local_date() {
        let d = NaiveDate::from_ymd_opt(2026, 10, 4).unwrap();
        assert_eq!(daily_file_name(d), "makit.2026-10-04.log");
    }

    #[test]
    fn expired_files_keeps_the_newest_days_and_ignores_other_files() {
        let names: Vec<String> = ["makit.2026-10-02.log", "perf.log", "makit.2026-10-04.log", "makit.2026-10-01.log", "makit.2026-10-03.log"].iter().map(|s| s.to_string()).collect();
        assert_eq!(expired_files(&names, 2), vec!["makit.2026-10-01.log", "makit.2026-10-02.log"]);
        assert!(expired_files(&names, 10).is_empty());
    }

    #[test]
    fn writer_switches_file_when_the_local_day_changes() {
        let dir = std::env::temp_dir().join(format!("makit-log-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files = LocalDailyFiles::new(dir.clone(), 7);
        let day1 = NaiveDate::from_ymd_opt(2026, 10, 3).unwrap();
        let day2 = NaiveDate::from_ymd_opt(2026, 10, 4).unwrap();
        files.writer_for(day1).write_all(b"first\n").unwrap();
        files.writer_for(day2).write_all(b"second\n").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("makit.2026-10-03.log")).unwrap(), "first\n");
        assert_eq!(std::fs::read_to_string(dir.join("makit.2026-10-04.log")).unwrap(), "second\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
