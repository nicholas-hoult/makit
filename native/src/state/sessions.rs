//! Incremental merging of the session list (ported from `src/running-merge.ts` and the `sessions-changed` merge in App.tsx).
//!
//! Data flow: core's watcher reports `RunningChanged` → `list_running_sessions` → `merge_running`;
//! it reports `SessionsChanged(paths)` → `list_sessions_by_paths` → `merge_updated`. A full scan (startup / ⌘R) replaces the list outright.
//!
//! Why test it separately: a rename only triggers running-changed (it writes `~/.claude/sessions/<pid>.json`, not the jsonl);
//! if this path can't carry the title, a rename only shows up after ⌘R (#4 / #8); and "new data even when nothing changed" makes the sidebar redraw for nothing (#219).

use makit_core::{RunningMeta, SessionMeta};
use std::collections::HashMap;

/// Merge one running state into one session. Returns whether anything changed.
///
/// Known limitation (same as the TS version): when the name is cleared / the process exits, display_name is **left alone** — the fallback targets
/// (customTitle / agentName) aren't delivered with SessionMeta, so clearing it would just trade an old bug for a new one.
pub fn apply_running_meta(s: &mut SessionMeta, r: Option<&RunningMeta>) -> bool {
    let Some(r) = r else {
        if !s.running {
            return false;
        }
        s.running = false;
        s.status = "idle".into();
        s.waiting_for.clear();
        s.pid = 0;
        return true;
    };
    let renamed = !r.name.is_empty() && (s.display_name != r.name || s.name_source != "rename");
    if s.running && s.status == r.status && s.waiting_for == r.waiting_for && s.pid == r.pid && !renamed {
        return false;
    }
    s.running = true;
    s.status = r.status.clone();
    s.waiting_for = r.waiting_for.clone();
    s.pid = r.pid;
    if !r.name.is_empty() {
        s.display_name = r.name.clone();
        s.name_source = "rename".into();
    }
    true
}

/// Merge one running-changed into the whole list. Returns whether any entry changed (if not, the view needn't be notified).
/// Sessions for which `skip` is true are not merged (the ones whose archive is being written to disk).
pub fn merge_running(list: &mut [SessionMeta], running: &[RunningMeta], skip: impl Fn(&SessionMeta) -> bool) -> bool {
    let map: HashMap<&str, &RunningMeta> = running.iter().map(|r| (r.session_id.as_str(), r)).collect();
    let mut changed = false;
    for s in list.iter_mut() {
        if skip(s) {
            continue;
        }
        changed |= apply_running_meta(s, map.get(s.session_id.as_str()).copied());
    }
    changed
}

/// Merge incremental parse results into the list: replace or add by session_id; child process lists keep the old value (the incremental command
/// doesn't scan the full process table); finally re-sort by mtime (most recent first). Returns whether anything changed.
pub fn merge_updated(list: &mut Vec<SessionMeta>, updated: Vec<SessionMeta>, skip: impl Fn(&str) -> bool) -> bool {
    let mut changed = false;
    for mut u in updated {
        if skip(&u.session_id) {
            continue;
        }
        match list.iter_mut().find(|s| s.session_id == u.session_id) {
            Some(old) => {
                u.child_processes = old.child_processes.clone();
                if *old != u {
                    *old = u;
                    changed = true;
                }
            }
            None => {
                list.push(u);
                changed = true;
            }
        }
    }
    if changed {
        list.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    }
    changed
}

/// What to do when a full scan fails (same as the catch in Tauri App.tsx `load()`): **keep the existing list**; one failed
/// scan must not wipe the sessions the user already sees; `error` goes into `load_error`, and the UI shows a 「加载失败」 (failed to load) banner from it
pub fn apply_full_scan(current: &mut Vec<SessionMeta>, result: Result<Vec<SessionMeta>, String>) -> Option<String> {
    match result {
        Ok(list) => {
            *current = list;
            None
        }
        Err(e) => Some(e),
    }
}

/// Whether the 3-second liveness patrol has anything to look at (#288).
/// claude: only while something runs (a killed process leaves no file event, so we must poll to see it stop).
/// codex writes no file at all, so a codex that starts or exits is only ever noticed by polling: poll whenever the list holds a codex session.
pub fn needs_running_patrol(list: &[SessionMeta]) -> bool {
    list.iter().any(|m| (m.running && m.pid > 0) || m.tool == "codex" || m.tool == "opencode")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn session(id: &str) -> SessionMeta {
        SessionMeta {
            session_id: id.into(),
            short_id: id.into(),
            cwd: "/p".into(),
            last_cwd: "/p".into(),
            git_branch: String::new(),
            user_msg_count: 1,
            first_user_msg: "build当前项目".into(),
            last_user_msg: String::new(),
            mtime: 0,
            mtime_display: String::new(),
            humanize: String::new(),
            is_worktree: false,
            git_root: "/p".into(),
            display_name: String::new(),
            name_source: String::new(),
            running: false,
            status: "idle".into(),
            waiting_for: String::new(),
            pid: 0,
            child_processes: Vec::new(),
            archived: false,
            storage_folder: String::new(),
            pty_id: String::new(),
            tool: "claude".into(),
        }
    }

    fn meta(status: &str, pid: u32, name: &str) -> RunningMeta {
        RunningMeta { session_id: "s1".into(), status: status.into(), waiting_for: String::new(), pid, name: name.into() }
    }

    // ---- scripts/test-running-merge.ts ----

    #[test]
    fn rename_takes_effect_without_rescan() {
        let mut s = SessionMeta { display_name: "旧名".into(), name_source: "custom-title".into(), ..session("s1") };
        assert!(apply_running_meta(&mut s, Some(&meta("busy", 4242, "新名"))));
        assert_eq!((s.display_name.as_str(), s.name_source.as_str()), ("新名", "rename"));

        let mut s = SessionMeta { display_name: "oc-install-pack脚本编写".into(), name_source: "custom-title".into(), ..session("s1") };
        apply_running_meta(&mut s, Some(&meta("busy", 4242, "")));
        assert_eq!((s.display_name.as_str(), s.name_source.as_str()), ("oc-install-pack脚本编写", "custom-title"), "名字为空时不动");
    }

    #[test]
    fn running_fields_are_carried_and_cleared() {
        let mut s = session("s1");
        let r = RunningMeta { waiting_for: "permission".into(), ..meta("waiting", 999, "") };
        apply_running_meta(&mut s, Some(&r));
        assert!(s.running);
        assert_eq!((s.status.as_str(), s.waiting_for.as_str(), s.pid), ("waiting", "permission", 999));

        let mut s = SessionMeta { running: true, status: "busy".into(), pid: 123, display_name: "旧名".into(), name_source: "rename".into(), ..session("s1") };
        assert!(apply_running_meta(&mut s, None));
        assert!(!s.running);
        assert_eq!((s.status.as_str(), s.pid, s.display_name.as_str()), ("idle", 0, "旧名"), "进程没了：状态清干净，标题故意不动");
    }

    #[test]
    fn unchanged_reports_no_change() {
        let mut s = session("s1");
        assert!(!apply_running_meta(&mut s, None), "本来就没跑、这轮也不在");
        let r = meta("busy", 7, "");
        let mut s = SessionMeta { running: true, status: "busy".into(), pid: 7, ..session("s1") };
        assert!(!apply_running_meta(&mut s, Some(&r)), "运行中且无变化");
        let mut s = SessionMeta { running: true, status: "busy".into(), pid: 7, display_name: "新名".into(), name_source: "rename".into(), ..session("s1") };
        assert!(!apply_running_meta(&mut s, Some(&meta("busy", 7, "新名"))), "改名已生效过");
        assert!(apply_running_meta(&mut s, Some(&meta("waiting", 7, "新名"))), "状态变了");
    }

    #[test]
    fn merge_list_and_skip() {
        let a = SessionMeta { running: true, status: "busy".into(), pid: 1, ..session("a") };
        let b = session("b");
        let mut list = vec![a, b];
        let r = RunningMeta { session_id: "a".into(), status: "busy".into(), waiting_for: String::new(), pid: 1, name: String::new() };
        assert!(!merge_running(&mut list, &[r.clone()], |_| false), "列表无变化");
        let w = RunningMeta { status: "waiting".into(), ..r };
        assert!(!merge_running(&mut list, &[w.clone()], |s| s.session_id == "a"), "被跳过的不合并");
        assert!(merge_running(&mut list, &[w], |_| false));
        assert_eq!(list[0].status, "waiting");
    }

    /// While typing, the session file is written constantly and each write lands here. If the content didn't change it must not report "changed", or the whole sidebar re-sorts and redraws (a flash)
    #[test]
    fn merge_updated_reports_no_change_when_nothing_differs() {
        let mut list = vec![SessionMeta { mtime: 20, ..session("b") }, SessionMeta { mtime: 10, ..session("a") }];
        assert!(!merge_updated(&mut list, vec![SessionMeta { mtime: 10, ..session("a") }], |_| false), "内容一样，不算变化");
        let ids: Vec<&str> = list.iter().map(|s| s.session_id.as_str()).collect();
        assert_eq!(ids, ["b", "a"], "顺序不动");
    }

    #[test]
    fn merge_updated_keeps_children_and_sorts_by_mtime() {
        let mut old = SessionMeta { mtime: 10, ..session("a") };
        old.child_processes = vec![makit_core::ProcessInfo { pid: 5, ppid: 1, command: "node".into() }];
        let mut list = vec![SessionMeta { mtime: 20, ..session("b") }, old];
        let upd = vec![SessionMeta { mtime: 30, user_msg_count: 9, ..session("a") }, SessionMeta { mtime: 25, ..session("new") }];
        assert!(merge_updated(&mut list, upd, |_| false));
        let ids: Vec<&str> = list.iter().map(|s| s.session_id.as_str()).collect();
        assert_eq!(ids, ["a", "new", "b"], "最近在前");
        assert_eq!(list[0].user_msg_count, 9);
        assert_eq!(list[0].child_processes.len(), 1, "子进程沿用旧值");
        assert!(!merge_updated(&mut list, vec![SessionMeta { mtime: 99, ..session("a") }], |id| id == "a"), "归档中的跳过");
    }

    #[test]
    fn full_scan_failure_keeps_old_list_and_reports_error() {
        let mut list = vec![session("a"), session("b")];
        let err = apply_full_scan(&mut list, Err("拒绝访问 ~/.claude/projects".into()));
        assert_eq!(err.as_deref(), Some("拒绝访问 ~/.claude/projects"));
        assert_eq!(list.len(), 2, "失败不能把已经看到的会话清空");
    }

    #[test]
    fn full_scan_success_replaces_list_and_clears_error() {
        let mut list = vec![session("a")];
        let err = apply_full_scan(&mut list, Ok(vec![session("b"), session("c")]));
        assert_eq!(err, None);
        assert_eq!(list.iter().map(|s| s.session_id.as_str()).collect::<Vec<_>>(), ["b", "c"]);
    }

    #[test]
    fn patrol_runs_for_a_running_claude_or_any_codex_session() {
        let running = SessionMeta { running: true, status: "busy".into(), pid: 5, ..session("a") };
        assert!(needs_running_patrol(&[running]), "claude running with a pid");
        assert!(!needs_running_patrol(&[session("a"), session("b")]), "nothing running, no codex: nothing to poll");
        assert!(!needs_running_patrol(&[SessionMeta { running: true, pid: 0, ..session("a") }]), "running but no pid to watch");
        let codex = SessionMeta { tool: "codex".into(), ..session("c") };
        assert!(needs_running_patrol(&[codex]), "a codex session exists: its start / exit leaves no file event, so poll");
        let opencode = SessionMeta { tool: "opencode".into(), ..session("o") };
        assert!(needs_running_patrol(&[opencode]), "same for opencode: only its database changes, never a pid file");
    }
}
