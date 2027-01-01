//! Running state: `~/.claude/sessions/*.json` (pid / status / name written by claude while running),
//! and the pty_id -> session binding.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::process::get_env_var_of_pid;

#[derive(Clone, Debug)]
pub struct RunningInfo {
    pub name: String,
    pub status: String,
    pub pty_id: String,
    pub waiting_for: String,
    pub pid: u32,
}

/// The session name the user chose, from one `~/.claude/sessions/<pid>.json` record. Claude Code also names every session nobody
/// named ("<folder>-<2 hex>") and writes that into the same `name` field with `"nameSource": "derived"`; it is not a rename, and taking
/// it as one hid the session's real title behind "myproject-6c" on tabs and sidebar rows (#377). No `nameSource` (older Claude Code,
/// which wrote `name` only on a rename) still counts as the user's.
pub fn user_chosen_name(v: &serde_json::Value) -> String {
    if v.get("nameSource").and_then(|x| x.as_str()) == Some("derived") {
        return String::new();
    }
    v.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string()
}

/// Claude Code writes `status: "waiting"`, `waitingFor: "input needed"` after every turn ends — it is
/// just sitting at its prompt, not an actual permission dialog or question. Every consumer of a session's
/// (status, waiting_for) must run the pair through this first, or "finished and idle" reads as "needs you":
/// the write gate in `link::plan_input` rejected a reply at this point (another local agent had already let a phone
/// reply through, since nothing about it looks blocked), and the sidebar label / notifications would have
/// shown the same wrong "needs you" / "waiting for approval" too (#308).
pub fn settle_prompt_wait<'a>(status: &'a str, waiting_for: &'a str) -> (&'a str, &'a str) {
    if status == "waiting" && waiting_for == "input needed" {
        ("idle", "")
    } else {
        (status, waiting_for)
    }
}

#[cfg(test)]
mod settle_prompt_wait_tests {
    use super::*;

    /// Why test this (#308): the TUI's "sitting at the prompt" marker must read as idle everywhere — the
    /// write gate, the sidebar label, notifications — or UBot's phone replies get rejected while the
    /// sidebar still calls it "needs you"
    #[test]
    fn input_needed_settles_to_idle() {
        assert_eq!(settle_prompt_wait("waiting", "input needed"), ("idle", ""));
    }

    #[test]
    fn a_real_approval_or_question_prompt_is_left_alone() {
        assert_eq!(settle_prompt_wait("waiting", "approval"), ("waiting", "approval"));
        assert_eq!(settle_prompt_wait("waiting", "user"), ("waiting", "user"));
        assert_eq!(settle_prompt_wait("waiting", ""), ("waiting", ""), "空字符串不是 input needed，按原样当等待处理（未知理由，宁可多等）");
    }

    #[test]
    fn non_waiting_states_pass_through_unchanged() {
        for (status, waiting_for) in [("busy", "input needed"), ("idle", "input needed"), ("", "input needed")] {
            assert_eq!(settle_prompt_wait(status, waiting_for), (status, waiting_for), "只在 status 真是 waiting 时才纠正");
        }
    }
}

pub fn load_running_info() -> HashMap<String, RunningInfo> {
    let mut map = match dirs::home_dir() {
        Some(h) => load_running_info_in(&h.join(".claude").join("sessions"), &pid_alive),
        None => HashMap::new(),
    };
    // codex writes no status file; its running sessions come from the open-rollout scan (#288)
    for r in codex_running_sessions().into_iter().chain(opencode_running_sessions()) {
        map.entry(r.session_id).or_insert(RunningInfo { name: r.name, status: r.status, pty_id: String::new(), waiting_for: r.waiting_for, pid: r.pid });
    }
    map
}

/// Testable version of `load_running_info`: a directory + "is this pid still alive?".
/// When a process is killed / crashes / its terminal is closed, claude does not delete `sessions/<pid>.json`: the file stays but the process is gone --
/// such an entry must not count as "running", otherwise the sidebar shows running forever and even blocks reopening ("already running, cannot start twice")
pub fn load_running_info_in(dir: &Path, alive: &dyn Fn(u32) -> bool) -> HashMap<String, RunningInfo> {
    static CACHE: std::sync::OnceLock<PtyIdCache> = std::sync::OnceLock::new();
    load_running_info_with(dir, alive, CACHE.get_or_init(PtyIdCache::default), &|pid| get_env_var_of_pid(pid, "MAKIT_PTY_ID"))
}

/// `MAKIT_PTY_ID` of a running claude process, remembered per (pid, session id) (#348).
///
/// Why: the variable is part of the process environment, fixed when the process starts, but it used to be re-read on every scan with one
/// `ps -Eww` per running session -- measured 16.4 ms each, 263 ms for the 16 live sessions on the dev machine, and that scan runs on every full load
/// and on each incremental `list_sessions_by_paths` (once a second while a session produces output). Processes that carry no marker (started outside makit)
/// are remembered as the empty string too, otherwise they would be asked again every time.
/// The key includes the session id because `claude --resume` reuses a session id under a new pid, and a recycled pid must not inherit an old answer.
#[derive(Default)]
pub struct PtyIdCache {
    map: std::sync::Mutex<HashMap<(u32, String), String>>,
}

impl PtyIdCache {
    pub fn get(&self, pid: u32, session_id: &str, fetch: &dyn Fn(u32) -> Option<String>) -> String {
        let key = (pid, session_id.to_string());
        if let Some(v) = self.map.lock().ok().and_then(|m| m.get(&key).cloned()) {
            return v;
        }
        // the lock is not held while `ps` runs
        let v = fetch(pid).unwrap_or_default();
        if let Ok(mut m) = self.map.lock() {
            m.insert(key, v.clone());
        }
        v
    }

    /// Forget entries whose process is no longer in the live set, so the map cannot grow without bound
    /// and a pid that is recycled later is asked again instead of inheriting a dead process's answer
    pub fn retain_live(&self, live: &std::collections::HashSet<(u32, String)>) {
        if let Ok(mut m) = self.map.lock() {
            m.retain(|k, _| live.contains(k));
        }
    }
}

/// `load_running_info_in` with the environment lookup and its cache injected, so a test can count how often the lookup runs
pub fn load_running_info_with(
    dir: &Path,
    alive: &dyn Fn(u32) -> bool,
    cache: &PtyIdCache,
    env_of: &dyn Fn(u32) -> Option<String>,
) -> HashMap<String, RunningInfo> {
    let mut map = HashMap::new();
    let mut live: std::collections::HashSet<(u32, String)> = std::collections::HashSet::new();
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return map,
    };
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let content = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let v: serde_json::Value = match serde_json::from_str(&content) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let session_id = match v.get("sessionId").and_then(|x| x.as_str()) {
            Some(s) => s.to_string(),
            None => continue,
        };
        let name = user_chosen_name(&v);
        let status = v
            .get("status")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let waiting_for = v
            .get("waitingFor")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let pid = v.get("pid").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        if pid > 0 && !alive(pid) {
            continue; // file left behind by a dead process
        }
        // Check the claude process's environment variables to get MAKIT_PTY_ID
        let pty_id = if pid > 0 {
            live.insert((pid, session_id.clone()));
            cache.get(pid, &session_id, env_of)
        } else {
            String::new()
        };
        map.insert(
            session_id,
            RunningInfo {
                name,
                status,
                waiting_for,
                pid,
                pty_id,
            },
        );
    }
    cache.retain_live(&live);
    map
}

// Lightweight scan: reads only the running state (~/.claude/sessions/*.json, plus the running codex processes), does not scan projects
pub fn list_running_sessions() -> Vec<RunningMeta> {
    let claude = match dirs::home_dir() {
        Some(h) => list_running_sessions_in(&h.join(".claude").join("sessions"), &pid_alive),
        None => vec![],
    };
    combine_running(combine_running(claude, codex_running_sessions()), opencode_running_sessions())
}

/// Testable version of `list_running_sessions`; likewise skips files left behind by dead processes
pub fn list_running_sessions_in(sessions_dir: &Path, alive: &dyn Fn(u32) -> bool) -> Vec<RunningMeta> {
    let mut result = vec![];
    if let Ok(entries) = std::fs::read_dir(sessions_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map_or(true, |e| e != "json") { continue; }
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
                    let session_id = v.get("sessionId").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    let status = v.get("status").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    let waiting_for = v.get("waitingFor").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    let pid = v.get("pid").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                    // name must be included: a rename writes exactly this file, and writing it only triggers `running-changed`.
                    // Without this field that path **structurally** cannot carry the title, and a rename would only take effect after a manual refresh (#4 / #8).
                    let name = user_chosen_name(&v);
                    if pid > 0 && !alive(pid) {
                        continue;
                    }
                    if !session_id.is_empty() {
                        result.push(RunningMeta { session_id, status, waiting_for, pid, name });
                    }
                }
            }
        }
    }
    result
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct RunningMeta {
    pub session_id: String,
    pub status: String,
    pub waiting_for: String,
    pub pid: u32,
    /// The session name claude wrote itself (`name` in `~/.claude/sessions/<pid>.json`). May be empty.
    /// Same source as `RunningInfo.name`; in `parse_session` it has the **highest priority** for display_name.
    pub name: String,
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct PtyBinding {
    pub pty_id: String,
    pub session_id: String,
    pub short_id: String,
    /// The session name claude wrote itself (`name` in `~/.claude/sessions/<pid>.json`). May be empty.
    pub name: String,
}

/// Match "tabs not yet bound to a session" with "running claude processes": pty_id -> session_id.
///
/// Why not reuse `list_sessions`: the only fact binding needs is `(pty_id, session_id)`, which claude
/// writes into `~/.claude/sessions/<pid>.json` the moment it starts. `list_sessions` scans
/// `~/.claude/projects/**/*.jsonl` -- **and that file does not exist until the user sends the first message**.
/// So a tab where "a new shell was opened and claude was typed by hand" is not in the sessions array at all before a message is sent,
/// `s.pty_id === t.id` can never match, and the title stays at "New session"; the manual refresh still goes through `list_sessions`,
/// so refreshing does not help either; while a resumed tab already has a jsonl and looks "fine".
/// The three symptoms share one root cause: the binding hung off a data source that appears later than itself.
///
/// It works only on the pty_ids passed in by the frontend: with no tab awaiting binding the frontend does not call this command, and not a single ps is run.
/// It returns early once the quota is filled; in the normal case (one new tab) it stops at the first hit.
pub fn resolve_pty_bindings(pty_ids: Vec<String>) -> Vec<PtyBinding> {
    let home = match dirs::home_dir() {
        Some(h) => h,
        None => return vec![],
    };
    resolve_bindings_in(
        &home.join(".claude").join("sessions"),
        &pty_ids,
        // Fold "which pty does this pid belong to now" into one question: a process that is already gone counts as having no marker.
        // sessions/*.json is not guaranteed to be cleaned when claude exits, so kill(0) first rules out dead pids,
        // saving a ps.
        &|pid| {
            if !pid_alive(pid) {
                return None;
            }
            get_env_var_of_pid(pid, "MAKIT_PTY_ID")
        },
    )
}

/// The pure-logic part of `resolve_pty_bindings`: a directory + the wanted pty_ids + a "pid -> pty_id" lookup.
/// Extracted so it can be tested -- the real implementation needs a live, non-Apple-signed process carrying MAKIT_PTY_ID,
/// which a unit test cannot create.
pub fn resolve_bindings_in(
    dir: &Path,
    pty_ids: &[String],
    pty_of_pid: &dyn Fn(u32) -> Option<String>,
) -> Vec<PtyBinding> {
    if pty_ids.is_empty() {
        return vec![];
    }
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return vec![],
    };
    let mut result: Vec<PtyBinding> = vec![];
    for entry in entries.flatten() {
        // Each tab can bind only one session; once the quota is full there is no need to keep scanning (the common case is a single new tab)
        if result.len() == pty_ids.len() {
            break;
        }
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let v: serde_json::Value = match fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
        {
            Some(v) => v,
            None => continue,
        };
        let session_id = match v.get("sessionId").and_then(|x| x.as_str()) {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => continue,
        };
        let pid = v.get("pid").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        if pid == 0 {
            continue;
        }
        let pty_id = match pty_of_pid(pid) {
            Some(p) if pty_ids.iter().any(|want| *want == p) => p,
            _ => continue,
        };
        result.push(PtyBinding {
            pty_id,
            short_id: session_id.split('-').next().unwrap_or("").to_string(),
            session_id,
            name: user_chosen_name(&v),
        });
    }
    result
}

#[cfg(unix)]
pub fn pid_alive(pid: u32) -> bool {
    // signal 0: only an existence / permission check, no signal is really sent. But it also succeeds for a **zombie** (dead, parent has not waited yet),
    // so zombies must be excluded as well, otherwise a killed session keeps showing as running until the parent reaps it
    let exists = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
    exists && !is_zombie(pid)
}

/// Whether the process is a zombie. On macOS this uses `proc_pidinfo` (much cheaper than forking a `ps`; the patrol asks every 3 seconds).
/// Measured (macOS 26): for a zombie `kill(pid, 0)` succeeds and `ps` shows state Z, while `proc_pidinfo` returns 0 with errno = ESRCH.
/// Other failures (e.g. EPERM: another user's process) are treated as alive: better to show too much than to kill by mistake
#[cfg(target_os = "macos")]
fn is_zombie(pid: u32) -> bool {
    const SZOMB: u32 = 5; // <sys/proc.h>
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let n = unsafe { libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut libc::c_void, size) };
    let errno = std::io::Error::last_os_error().raw_os_error();
    if n == size {
        info.pbi_status == SZOMB
    } else {
        errno == Some(libc::ESRCH)
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn is_zombie(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| s.rsplit(')').next().and_then(|rest| rest.trim_start().chars().next()))
        == Some('Z')
}

#[cfg(windows)]
pub fn pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: the handle is closed before returning; the exit code is a plain out-parameter
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            // Access denied means it exists but belongs to someone else: better to show too much than to kill by mistake
            return std::io::Error::last_os_error().raw_os_error() == Some(5);
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code);
        CloseHandle(h);
        ok != 0 && code == STILL_ACTIVE as u32
    }
}

#[cfg(not(any(unix, windows)))]
pub fn pid_alive(_pid: u32) -> bool {
    true
}

#[cfg(test)]
mod pty_binding_tests {
    use std::fs;

    /// Regression, the second half of #169: the title of a tab where "claude was typed by hand in a new shell" does not sync.
    ///
    /// The original binding hung off the `sessions` array (`list_sessions` -> scanning
    /// `~/.claude/projects/**/*.jsonl`), and that jsonl is **not created until the user sends the first message**.
    /// So a newly started claude is not in sessions at all before a message is sent,
    /// `s.pty_id === t.id` can never match, tab.sessionId stays null, and the title stays at "New session".
    /// The manual refresh still goes through `list_sessions`, hence "refreshing did not fix it either"; a resumed tab already has a
    /// jsonl, hence "resumed ones are fine" -- the three statements in the report are three sides of one root cause.
    ///
    /// The only fact really needed is `(pty_id, session_id)`, which claude writes into
    /// `~/.claude/sessions/<pid>.json` the moment it starts. This tests exactly that "reading only that directory is enough".
    ///
    /// Evidence measured before the fix: pid 86431 had MAKIT_PTY_ID=t_msngclks3eo5, session 32318d5f
    /// had been alive for nearly 2 hours, while the tab with id t_msngclks3eo5 in localStorage was still
    /// `kind:"new" / label:"New session" / sessionId:null` -- because 32318d5f.jsonl did not exist.
    fn write(dir: &std::path::Path, file: &str, json: &str) {
        fs::write(dir.join(file), json).unwrap();
    }

    #[test]
    fn binds_from_sessions_dir_without_any_jsonl() {
        let dir = std::env::temp_dir().join(format!("makit-bind-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // the one we want to bind: pid 4321 -> t_wanted
        write(
            &dir,
            "4321.json",
            r#"{"pid":4321,"sessionId":"32318d5f-1111-2222-3333-444455556666","name":"ai-claw-studio-6d"}"#,
        );
        // another's pty must not get mixed up
        write(
            &dir,
            "4322.json",
            r#"{"pid":4322,"sessionId":"deadbeef-0000-0000-0000-000000000000","name":"别人"}"#,
        );
        // pid=0 (claude wrote no pid): must be skipped, and the environment variables must not be queried
        write(
            &dir,
            "4323.json",
            r#"{"pid":0,"sessionId":"aaaaaaaa-0000-0000-0000-000000000000"}"#,
        );
        // not a json suffix / bad json: neither may crash the whole scan
        write(&dir, "notes.txt", "t_wanted");
        write(&dir, "broken.json", "{ this is not json");

        let asked = std::cell::RefCell::new(Vec::<u32>::new());
        let pty_of = |pid: u32| -> Option<String> {
            asked.borrow_mut().push(pid);
            match pid {
                4321 => Some("t_wanted".into()),
                4322 => Some("t_someone_else".into()),
                _ => None,
            }
        };

        let out = super::resolve_bindings_in(&dir, &["t_wanted".to_string()], &pty_of);

        assert_eq!(out.len(), 1, "只该绑上 t_wanted 那一个");
        assert_eq!(out[0].pty_id, "t_wanted");
        assert_eq!(out[0].session_id, "32318d5f-1111-2222-3333-444455556666");
        assert_eq!(out[0].short_id, "32318d5f", "short_id 取第一段 uuid");
        assert_eq!(
            out[0].name, "ai-claw-studio-6d",
            "要把 claude 写的会话名带回去，否则 tab 只能显示 [shortId]"
        );
        assert!(
            !asked.borrow().contains(&0),
            "pid=0 不该触发环境变量查询（每次查询是一个 ps 进程）"
        );

        // pty_ids empty: not a single directory read may happen -- the zero-cost path when the frontend has no tab awaiting binding
        let never = |_pid: u32| -> Option<String> {
            panic!("pty_ids 为空时不该查任何 pid");
        };
        assert!(super::resolve_bindings_in(&dir, &[], &never).is_empty());

        // no match means empty, not "pick one at random and return it"
        let out = super::resolve_bindings_in(&dir, &["t_nobody".to_string()], &pty_of);
        assert!(out.is_empty(), "没有命中的 pty_id 时必须返回空");

        let _ = fs::remove_dir_all(&dir);
    }
}

// --------------- codex tab binding (#231) ---------------
//
// While running, claude writes `~/.claude/sessions/<pid>.json` (pid + session id), and tab binding relies on it; codex does not write this file,
// so typing `codex` by hand in a shell / a new tab can never bind a session (the status dot, reorderable view, and killing the process on tab close all fail).
// The two facts available on the codex side: the process environment has `MAKIT_PTY_ID` (= the tab id); the process has its own rollout file open,
// and `session_meta.payload.id` on the first line of that file is the session id.

/// In the output of `lsof -Fn`, the session files codex has open (under `sessions_dir` and ending in .jsonl)
pub fn rollout_paths_from_lsof(output: &str, sessions_dir: &Path) -> Vec<std::path::PathBuf> {
    output
        .lines()
        .filter_map(|l| l.strip_prefix('n'))
        .map(std::path::PathBuf::from)
        .filter(|p| p.starts_with(sessions_dir) && p.extension().is_some_and(|e| e == "jsonl"))
        .collect()
}

/// The session id in the first-line `session_meta` of the rollout file
pub fn codex_session_id_of(path: &Path) -> Option<String> {
    use std::io::BufRead;
    let f = fs::File::open(path).ok()?;
    let first = std::io::BufReader::new(f).lines().map_while(Result::ok).find(|l| !l.trim().is_empty())?;
    let v: serde_json::Value = serde_json::from_str(&first).ok()?;
    if v.get("type").and_then(|t| t.as_str()) != Some("session_meta") {
        return None;
    }
    v.pointer("/payload/id").and_then(|x| x.as_str()).map(String::from)
}

/// Running codex processes whose `MAKIT_PTY_ID` is in `pty_ids` -> (tab id, session id).
/// Called only when a tab awaits binding (one process-table pass + one ps / lsof per matching process)
pub fn codex_pty_bindings(pty_ids: &[String]) -> Vec<PtyBinding> {
    let Some(sessions_dir) = dirs::home_dir().map(|h| h.join(".codex").join("sessions")) else { return vec![] };
    let mut result = vec![];
    for pid in crate::process::pids_named("codex") {
        let Some(pty) = get_env_var_of_pid(pid, "MAKIT_PTY_ID").filter(|p| pty_ids.contains(p)) else { continue };
        let lsof = match std::process::Command::new("lsof").args(["-p", &pid.to_string(), "-Fn"]).output() {
            Ok(o) => o,
            Err(e) => {
                log::warn!(target: "running", "codex binding: cannot run lsof for pid {pid}: {e}");
                continue;
            }
        };
        let paths = rollout_paths_from_lsof(&String::from_utf8_lossy(&lsof.stdout), &sessions_dir);
        if let Some(sid) = paths.iter().find_map(|p| codex_session_id_of(p)) {
            let short_id = sid.split('-').next().unwrap_or("").to_string();
            result.push(PtyBinding { pty_id: pty, session_id: sid, short_id, name: String::new() });
        } else {
            // this pass runs repeatedly while the tab awaits binding, so keep it at debug
            log::debug!(target: "running", "codex binding: pid {pid} has no readable rollout file yet ({} candidates)", paths.len());
        }
    }
    result
}

// --------------- codex running state (#288) ---------------
// claude writes `~/.claude/sessions/<pid>.json` while it runs, so everything above knows what is running. codex writes nothing,
// so before this a codex session was never `running`: always "stopped" in the sidebar, even with the TUI open in a terminal.
// What codex does leave is an open rollout file: a live codex process has its session's `rollout-*.jsonl` open (same fact the
// tab binding above relies on). That says "running", but not waiting / busy (no status field), so those sessions count as idle.

/// codex sessions that are running: `procs` = (pid, `lsof -p <pid> -Fn` output) for each live codex process.
/// A process with no readable rollout open (just started, or lsof failed) is skipped; two processes on one session count once.
pub fn codex_running_in(procs: &[(u32, String)], sessions_dir: &Path, session_id_of: &dyn Fn(&Path) -> Option<String>) -> Vec<RunningMeta> {
    let mut result: Vec<RunningMeta> = vec![];
    for (pid, lsof_out) in procs {
        let paths = rollout_paths_from_lsof(lsof_out, sessions_dir);
        let Some(session_id) = paths.iter().find_map(|p| session_id_of(p)) else { continue };
        if result.iter().any(|r| r.session_id == session_id) {
            continue;
        }
        result.push(RunningMeta { session_id, status: "idle".into(), waiting_for: String::new(), pid: *pid, name: String::new() });
    }
    result
}

/// Sessions of the codex processes running on this machine (any terminal, not only makit's tabs).
/// One process-table pass per call plus one `lsof` per codex process, so callers must not run it per frame; the patrol runs it every 3 s.
/// No `pgrep` / `lsof` (Windows) just means no codex entries: no log here, it would repeat every few seconds
/// (`codex_pty_bindings` already warns when the tools are missing).
pub fn codex_running_sessions() -> Vec<RunningMeta> {
    let Some(sessions_dir) = dirs::home_dir().map(|h| h.join(".codex").join("sessions")) else { return vec![] };
    let procs: Vec<(u32, String)> = crate::process::pids_named("codex")
        .into_iter()
        .filter_map(|pid| {
            let lsof = std::process::Command::new("lsof").args(["-p", &pid.to_string(), "-Fn"]).output().ok()?;
            Some((pid, String::from_utf8_lossy(&lsof.stdout).into_owned()))
        })
        .collect();
    codex_running_in(&procs, &sessions_dir, &codex_session_id_of)
}

// --------------- opencode (#284) ---------------

/// Running opencode terminal UIs resolved to sessions, with busy / idle from the database. No opencode process -> no database read at all.
pub fn opencode_running_sessions() -> Vec<RunningMeta> {
    let now_ms = chrono::Local::now().timestamp_millis();
    let procs = crate::opencode::live_processes(now_ms);
    if procs.is_empty() {
        return vec![];
    }
    let Some(db) = crate::opencode::db_path().filter(|p| p.exists()) else { return vec![] };
    let conn = match crate::opencode::open_read_only(&db) {
        Ok(c) => c,
        Err(e) => {
            log::warn!(target: "running", "opencode running state: {e}");
            return vec![];
        }
    };
    let cands = crate::opencode::read_candidates(&conn).unwrap_or_default();
    let mut result: Vec<RunningMeta> = vec![];
    for p in &procs {
        let Some(session_id) = crate::opencode::session_of_proc(p, &cands) else { continue };
        if result.iter().any(|r| r.session_id == session_id) {
            continue;
        }
        let status = if crate::opencode::is_busy(&conn, &session_id) { "busy" } else { "idle" };
        result.push(RunningMeta { session_id, status: status.into(), waiting_for: String::new(), pid: p.pid, name: String::new() });
    }
    result
}

/// opencode processes whose `MAKIT_PTY_ID` is in `pty_ids` -> (tab id, session id). Called only when a tab awaits binding.
pub fn opencode_pty_bindings(pty_ids: &[String]) -> Vec<PtyBinding> {
    let now_ms = chrono::Local::now().timestamp_millis();
    let procs: Vec<_> = crate::opencode::live_processes(now_ms)
        .into_iter()
        .filter_map(|p| get_env_var_of_pid(p.pid, "MAKIT_PTY_ID").filter(|t| pty_ids.contains(t)).map(|t| (t, p)))
        .collect();
    if procs.is_empty() {
        return vec![];
    }
    let Some(db) = crate::opencode::db_path().filter(|p| p.exists()) else { return vec![] };
    let cands = match crate::opencode::open_read_only(&db).and_then(|c| crate::opencode::read_candidates(&c)) {
        Ok(c) => c,
        Err(e) => {
            log::warn!(target: "running", "opencode binding: {e}");
            return vec![];
        }
    };
    procs
        .into_iter()
        .filter_map(|(pty_id, p)| {
            let session_id = crate::opencode::session_of_proc(&p, &cands)?;
            let short_id = session_id.strip_prefix("ses_").unwrap_or(&session_id).chars().take(8).collect();
            Some(PtyBinding { pty_id, session_id, short_id, name: String::new() })
        })
        .collect()
}

/// Running sessions of both tools; if a session id is in both, the claude entry (it has the real status) wins.
pub fn combine_running(claude: Vec<RunningMeta>, codex: Vec<RunningMeta>) -> Vec<RunningMeta> {
    let mut result = claude;
    for c in codex {
        if !result.iter().any(|r| r.session_id == c.session_id) {
            result.push(c);
        }
    }
    result
}

#[cfg(test)]
mod codex_running_tests {
    use super::*;
    use std::path::PathBuf;

    /// Why test this: what goes wrong on screen is "codex is open in a terminal and its row in the sidebar says stopped"
    /// (the row also sorts into history instead of the running groups).
    const DIR: &str = "/Users/me/.codex/sessions";
    fn lsof(files: &[&str]) -> String {
        files.iter().enumerate().map(|(i, f)| format!("f{}\nn{f}\n", i + 3)).collect::<String>()
    }
    fn id_from_name(p: &Path) -> Option<String> {
        // stands in for reading the session_meta line: rollout-<id>.jsonl -> <id>
        p.file_stem()?.to_str()?.strip_prefix("rollout-").map(String::from)
    }
    fn run(procs: &[(u32, String)]) -> Vec<RunningMeta> {
        codex_running_in(procs, &PathBuf::from(DIR), &id_from_name)
    }

    #[test]
    fn a_process_with_its_rollout_open_is_a_running_idle_session() {
        let got = run(&[(100, lsof(&["/Users/me/.codex/sessions/2026/10/24/rollout-abc.jsonl"]))]);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].session_id.as_str(), got[0].status.as_str(), got[0].pid), ("abc", "idle", 100));
        assert!(got[0].waiting_for.is_empty() && got[0].name.is_empty());
    }

    #[test]
    fn a_process_without_a_rollout_open_is_not_a_session_yet() {
        assert!(run(&[(100, lsof(&["/Users/me/.codex/log/codex-tui.log"]))]).is_empty(), "only rollout files under sessions_dir count");
        assert!(run(&[(100, String::new())]).is_empty(), "lsof printed nothing");
        assert!(run(&[(100, lsof(&["/elsewhere/rollout-x.jsonl"]))]).is_empty(), "outside sessions_dir");
    }

    #[test]
    fn two_processes_two_sessions_but_one_session_twice_counts_once() {
        let a = "/Users/me/.codex/sessions/2026/10/24/rollout-a.jsonl";
        let b = "/Users/me/.codex/sessions/2026/10/24/rollout-b.jsonl";
        let got = run(&[(1, lsof(&[a])), (2, lsof(&[b]))]);
        assert_eq!(got.iter().map(|r| r.session_id.as_str()).collect::<Vec<_>>(), vec!["a", "b"]);
        assert_eq!(run(&[(1, lsof(&[a])), (2, lsof(&[a]))]).len(), 1, "same session held by two pids");
    }

    #[test]
    fn claude_entry_wins_over_a_codex_entry_for_the_same_id() {
        let claude = vec![RunningMeta { session_id: "x".into(), status: "busy".into(), waiting_for: String::new(), pid: 7, name: String::new() }];
        let codex = vec![
            RunningMeta { session_id: "x".into(), status: "idle".into(), waiting_for: String::new(), pid: 8, name: String::new() },
            RunningMeta { session_id: "y".into(), status: "idle".into(), waiting_for: String::new(), pid: 9, name: String::new() },
        ];
        let got = combine_running(claude, codex);
        assert_eq!(got.len(), 2);
        assert_eq!(got.iter().find(|r| r.session_id == "x").unwrap().status, "busy");
        assert!(got.iter().any(|r| r.session_id == "y"));
    }
}

#[cfg(test)]
mod dead_pid_tests {
    use super::*;

    /// Why test this: what goes wrong on screen is "after a process is killed the sidebar keeps showing running" and "clicking it says already running and cannot be opened twice, so it cannot be opened"
    fn dir_with(name: &str, entries: &[(&str, &str, u32)]) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("makit-running-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        for (i, (sid, status, pid)) in entries.iter().enumerate() {
            let body = format!(r#"{{"sessionId":"{sid}","status":"{status}","pid":{pid},"name":"n{i}"}}"#);
            fs::write(d.join(format!("{pid}-{i}.json")), body).unwrap();
        }
        d
    }

    #[test]
    fn a_session_whose_process_is_gone_is_not_running() {
        let d = dir_with("incr", &[("alive-s", "busy", 111), ("dead-s", "busy", 222)]);
        let got = list_running_sessions_in(&d, &|pid| pid == 111);
        let ids: Vec<_> = got.iter().map(|r| r.session_id.as_str()).collect();
        assert_eq!(ids, ["alive-s"], "kill 掉的进程留下的文件不算在跑");
    }

    #[test]
    fn full_scan_path_skips_dead_processes_too() {
        let d = dir_with("full", &[("alive-s", "idle", 111), ("dead-s", "waiting", 222)]);
        let got = load_running_info_in(&d, &|pid| pid == 111);
        assert!(got.contains_key("alive-s"));
        assert!(!got.contains_key("dead-s"), "全量扫描和增量路径判断要一致");
    }

    #[test]
    fn an_entry_without_a_pid_is_kept_because_we_cannot_tell() {
        let d = dir_with("nopid", &[("s", "idle", 0)]);
        assert_eq!(list_running_sessions_in(&d, &|_| false).len(), 1, "没有 pid 的旧格式判断不了，保留");
    }

    /// A killed process is a zombie until the parent waits: `kill(pid, 0)` still succeeds for a zombie, misreporting "already dead" as "still alive".
    /// The end-to-end measurement tripped on exactly this: after the kill the sidebar still showed running 8 seconds later
    #[cfg(unix)]
    #[test]
    fn a_zombie_is_not_alive() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        // no wait: after it exits it becomes a zombie (its parent is this test process, which did not reap it)
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!pid_alive(pid), "僵尸进程不算活着");
        child.wait().unwrap();
    }

    #[test]
    fn the_real_pid_check_knows_this_process_is_alive_and_a_reaped_child_is_not() {
        assert!(pid_alive(std::process::id()));
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert!(!pid_alive(pid), "已经退出并被回收的进程");
    }
}

#[cfg(test)]
mod codex_binding_tests {
    use super::*;

    /// Why test this: what goes wrong on screen is "running codex in a shell, the tab keeps showing shell, no status dot, and the reorderable view does not appear"
    #[test]
    fn lsof_output_picks_only_rollout_files_under_the_sessions_dir() {
        let out = "p15369\nfcwd\nn/Users/me/proj\nf3\nn/Users/me/.codex/sessions/2026/10/01/rollout-2026-10-01T13-14-24-01a0f5e2.jsonl\nf4\nn/Users/me/.codex/log/codex-tui.log\nf5\nn/Users/me/other.jsonl\n";
        let got = rollout_paths_from_lsof(out, Path::new("/Users/me/.codex/sessions"));
        assert_eq!(got, vec![std::path::PathBuf::from("/Users/me/.codex/sessions/2026/10/01/rollout-2026-10-01T13-14-24-01a0f5e2.jsonl")]);
        assert!(rollout_paths_from_lsof("", Path::new("/x")).is_empty());
    }

    #[test]
    fn session_id_comes_from_the_session_meta_line() {
        let d = std::env::temp_dir().join(format!("makit-codex-bind-{}", std::process::id()));
        let _ = fs::create_dir_all(&d);
        let f = d.join("rollout.jsonl");
        fs::write(&f, "{\"type\":\"session_meta\",\"payload\":{\"id\":\"01a0f5e2-9cd9\",\"cwd\":\"/w\"}}\n{\"type\":\"event_msg\"}\n").unwrap();
        assert_eq!(codex_session_id_of(&f).as_deref(), Some("01a0f5e2-9cd9"));
        fs::write(&f, "{\"type\":\"event_msg\"}\n").unwrap();
        assert_eq!(codex_session_id_of(&f), None, "第一行不是 session_meta：不认");
        assert_eq!(codex_session_id_of(&d.join("nope.jsonl")), None);
    }
}

#[cfg(test)]
mod pty_id_cache_tests {
    use super::*;
    use std::cell::Cell;

    /// Why test this (#348): reading `MAKIT_PTY_ID` costs one `ps -Eww` per running session (16 ms each), and the scan runs on every refresh and once a second
    /// while a session produces output. If the answer is not remembered, the sidebar burns ~260 ms of CPU per refresh with 16 live sessions;
    /// if it is remembered wrongly (a recycled pid, a resumed session), a tab binds to the wrong session.
    fn dir_with(name: &str, entries: &[(&str, u32)]) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("makit-ptyid-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        for (sid, pid) in entries {
            fs::write(d.join(format!("{pid}.json")), format!(r#"{{"sessionId":"{sid}","status":"idle","pid":{pid}}}"#)).unwrap();
        }
        d
    }

    #[test]
    fn a_second_scan_does_not_ask_the_environment_again() {
        let d = dir_with("twice", &[("s1", 101), ("s2", 102)]);
        let cache = PtyIdCache::default();
        let calls = Cell::new(0u32);
        let env_of = |pid: u32| {
            calls.set(calls.get() + 1);
            (pid == 101).then(|| "pty-a".to_string())
        };
        let first = load_running_info_with(&d, &|_| true, &cache, &env_of);
        assert_eq!(calls.get(), 2, "第一次每个会话问一次");
        let second = load_running_info_with(&d, &|_| true, &cache, &env_of);
        assert_eq!(calls.get(), 2, "第二次不能再起进程去读环境变量");
        assert_eq!(first["s1"].pty_id, "pty-a");
        assert_eq!(second["s1"].pty_id, "pty-a", "缓存的值要原样返回");
        assert_eq!(second["s2"].pty_id, "", "没有标记的进程也只问一次，缓存空串");
    }

    #[test]
    fn only_a_new_session_is_asked() {
        let d = dir_with("new", &[("s1", 101)]);
        let cache = PtyIdCache::default();
        let calls = Cell::new(0u32);
        let env_of = |_pid: u32| {
            calls.set(calls.get() + 1);
            Some("p".to_string())
        };
        load_running_info_with(&d, &|_| true, &cache, &env_of);
        fs::write(d.join("102.json"), r#"{"sessionId":"s2","status":"idle","pid":102}"#).unwrap();
        load_running_info_with(&d, &|_| true, &cache, &env_of);
        assert_eq!(calls.get(), 2, "老的不重问，只问新出现的那个");
    }

    #[test]
    fn a_session_that_went_away_is_forgotten_so_a_recycled_pid_is_asked_afresh() {
        let d = dir_with("gone", &[("s1", 101)]);
        let cache = PtyIdCache::default();
        let calls = Cell::new(0u32);
        let env_of = |_pid: u32| {
            calls.set(calls.get() + 1);
            Some(format!("p{}", calls.get()))
        };
        let a = load_running_info_with(&d, &|_| true, &cache, &env_of);
        assert_eq!(a["s1"].pty_id, "p1");
        // the process dies: the file is still there but the pid is not alive any more
        load_running_info_with(&d, &|_| false, &cache, &env_of);
        // the same pid and session id come back (resume + a recycled pid): this is a different process and must be asked again
        let b = load_running_info_with(&d, &|_| true, &cache, &env_of);
        assert_eq!(calls.get(), 2);
        assert_eq!(b["s1"].pty_id, "p2", "死过一次的不能沿用旧答案");
    }

    #[test]
    fn a_different_session_id_on_the_same_pid_is_not_served_from_the_old_entry() {
        let d = dir_with("sid", &[("s1", 101)]);
        let cache = PtyIdCache::default();
        let env_of = |_pid: u32| Some("p".to_string());
        load_running_info_with(&d, &|_| true, &cache, &env_of);
        fs::write(d.join("101.json"), r#"{"sessionId":"s9","status":"idle","pid":101}"#).unwrap();
        let calls = Cell::new(0u32);
        let counting = |_pid: u32| {
            calls.set(calls.get() + 1);
            Some("q".to_string())
        };
        let got = load_running_info_with(&d, &|_| true, &cache, &counting);
        assert_eq!(calls.get(), 1, "键里带 session id：同一个 pid 换了会话要重问");
        assert_eq!(got["s9"].pty_id, "q");
    }
}

#[cfg(test)]
mod derived_name_tests {
    //! Why test this: Claude Code names every session nobody named "<folder>-<2 hex>" by itself (`"nameSource": "derived"`) and
    //! writes it into the same `name` field a real rename uses. Taken as a rename, it outranks the session's real title, so tabs and
    //! sidebar rows read "myproject-6c" / "notes-9c" instead of the title the user gave or the first message. Only a name the
    //! user chose may win; files from older Claude Code versions have no `nameSource` and only ever held user renames.
    use std::fs;
    use std::path::PathBuf;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("makit-derived-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("1.json"), r#"{"pid":11,"sessionId":"aaaaaaaa-1111-1111-1111-111111111111","name":"myproject-6c","nameSource":"derived"}"#).unwrap();
        fs::write(d.join("2.json"), r#"{"pid":12,"sessionId":"bbbbbbbb-2222-2222-2222-222222222222","name":"报税助手","nameSource":"user"}"#).unwrap();
        fs::write(d.join("3.json"), r#"{"pid":13,"sessionId":"cccccccc-3333-3333-3333-333333333333","name":"old-rename"}"#).unwrap();
        d
    }

    fn by_id<'a>(pairs: &'a [(String, String)], prefix: &str) -> &'a str {
        pairs.iter().find(|(id, _)| id.starts_with(prefix)).map(|(_, n)| n.as_str()).expect(prefix)
    }

    #[test]
    fn running_list_drops_a_derived_name_and_keeps_user_names() {
        let d = dir("list");
        let out = super::list_running_sessions_in(&d, &|_| true);
        let pairs: Vec<(String, String)> = out.into_iter().map(|r| (r.session_id, r.name)).collect();
        assert_eq!(by_id(&pairs, "aaaaaaaa"), "", "a name Claude Code made up must not count as a rename");
        assert_eq!(by_id(&pairs, "bbbbbbbb"), "报税助手", "a name the user set stays");
        assert_eq!(by_id(&pairs, "cccccccc"), "old-rename", "no nameSource (older Claude Code) = a user rename, as before");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn full_scan_drops_a_derived_name_too() {
        let d = dir("scan");
        let cache = super::PtyIdCache::default();
        let map = super::load_running_info_with(&d, &|_| true, &cache, &|_| None);
        assert_eq!(map["aaaaaaaa-1111-1111-1111-111111111111"].name, "");
        assert_eq!(map["bbbbbbbb-2222-2222-2222-222222222222"].name, "报税助手");
        assert_eq!(map["cccccccc-3333-3333-3333-333333333333"].name, "old-rename");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn binding_a_tab_does_not_carry_a_derived_name_as_its_label() {
        let d = dir("bind");
        let pty_of = |pid: u32| -> Option<String> { Some(format!("t_{pid}")) };
        let want = vec!["t_11".to_string(), "t_12".to_string()];
        let out = super::resolve_bindings_in(&d, &want, &pty_of);
        let pairs: Vec<(String, String)> = out.into_iter().map(|b| (b.session_id, b.name)).collect();
        assert_eq!(by_id(&pairs, "aaaaaaaa"), "");
        assert_eq!(by_id(&pairs, "bbbbbbbb"), "报税助手");
        let _ = fs::remove_dir_all(&d);
    }
}
