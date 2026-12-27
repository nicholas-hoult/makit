//! Automatic tab <-> session binding (matches Tauri App.tsx `tryBindPtyTabs` + the `[sessions]` effect):
//! for claude started by hand in a shell / new tab, figure out which session it is and write the session id back to the tab
//! (the tab becomes resume: title, status dot, sidebar highlight / 「已打开」 (open), ⌘L, "no notification while you're watching", killing children on tab close, `claude -r` resume after restart all depend on it).
//!
//! Two sources (same as Tauri):
//! 1. A running session carries `pty_id` (the process's `MAKIT_PTY_ID`); if it equals some tab id -> bind directly (`match_running`)
//! 2. Before the first message is sent the jsonl doesn't exist yet and the session isn't in the list: read `~/.claude/sessions/<pid>.json` (core `resolve_pty_bindings`)
//!
//! Why test it separately: when it's wrong, the sidebar doesn't highlight the current session, clicking it says 「正在运行中不能重复启动」 (already running, can't start again), and the conversation is lost after restart.

use std::collections::HashSet;

use makit_core::SessionMeta;

use crate::workspace::model::{collect_containers, LayoutNode, TabKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingTab {
    pub container_id: String,
    pub tab_id: String,
}

/// Shell / new tabs not yet bound to a session
pub fn pending_tabs(root: &LayoutNode) -> Vec<PendingTab> {
    let mut out = Vec::new();
    for c in collect_containers(root) {
        for t in &c.tabs {
            if matches!(t.kind, TabKind::Shell | TabKind::New) && t.session_id.is_none() {
                out.push(PendingTab { container_id: c.id.clone(), tab_id: t.id.clone() });
            }
        }
    }
    out
}

/// Running sessions whose `pty_id` equals a tab id -> (tab, session)
pub fn match_running<'a>(pending: &[PendingTab], sessions: &'a [SessionMeta]) -> Vec<(PendingTab, &'a SessionMeta)> {
    pending
        .iter()
        .filter_map(|p| sessions.iter().find(|s| s.running && !s.pty_id.is_empty() && s.pty_id == p.tab_id).map(|s| (p.clone(), s)))
        .collect()
}

/// What to do when a session is clicked (#253)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenDecision {
    /// It's already in one of this app's tabs: switch there
    Switch { container_id: String, tab_id: String },
    /// It's running in **another terminal** (not this app): can't start it again; show PID + directory (#319: a PID alone doesn't help the user find which
    /// window it's in; `cwd` is already a field of `SessionMeta`, no extra `ps` lookup needed)
    BlockedExternal { pid: u32, cwd: String },
    /// Not running: open a new resume tab
    OpenNew,
}

/// Decision order: (1) a tab whose `session_id` is this session (any tab kind: a session started by hand in a shell tab and auto-bound counts too)
/// (2) the session is running and its `pty_id` (process env var `MAKIT_PTY_ID`) equals some tab id (started by hand in this app's shell / new tab,
/// not bound yet) (3) running but not in this app's tabs -> external process (4) otherwise -> open new
pub fn decide_open(root: &LayoutNode, s: &SessionMeta) -> OpenDecision {
    let containers = collect_containers(root);
    let find = |pred: &dyn Fn(&crate::workspace::model::PaneTab) -> bool| {
        containers.iter().find_map(|c| c.tabs.iter().find(|t| pred(t)).map(|t| OpenDecision::Switch { container_id: c.id.clone(), tab_id: t.id.clone() }))
    };
    if let Some(d) = find(&|t| t.session_id.as_deref() == Some(s.session_id.as_str())) {
        return d;
    }
    if s.running && !s.pty_id.is_empty() {
        if let Some(d) = find(&|t| t.id == s.pty_id) {
            return d;
        }
    }
    if s.running && s.pid != 0 {
        return OpenDecision::BlockedExternal { pid: s.pid, cwd: s.cwd.clone() };
    }
    OpenDecision::OpenNew
}

/// Where to bring an ended session back when a request comes in through the local-session link (#D-2044): the
/// caller only gives a `session_id`, already not running (checked before this), with no idea whether makit still
/// has a tab for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkResumeDecision {
    /// A tab for this session is still there -- stopped, or just sitting on its exited terminal: bring that one back.
    Revive { tab_id: String },
    /// No tab anywhere (closed, or never opened in makit): start a fresh one.
    OpenNew,
}

/// Find any tab bound to `session_id`, regardless of `stopped` (#D-2044): a resume through the link must reuse a
/// tab whose session simply exited on its own just as much as one the user explicitly stopped.
pub fn decide_link_resume(root: &LayoutNode, session_id: &str) -> LinkResumeDecision {
    for c in collect_containers(root) {
        if let Some(t) = c.tabs.iter().find(|t| t.session_id.as_deref() == Some(session_id)) {
            return LinkResumeDecision::Revive { tab_id: t.id.clone() };
        }
    }
    LinkResumeDecision::OpenNew
}

/// Every session id that currently has a tab somewhere, regardless of `stopped` (#D-2143): the local-session
/// link's `sessions` reports this per session as `has_tab` -- a caller can tell, for a whole batch, which
/// sessions `resume { allow_new_tab: false }` would actually revive without calling it on each one.
pub fn tabbed_session_ids(root: &LayoutNode) -> HashSet<String> {
    collect_containers(root).into_iter().flat_map(|c| c.tabs.iter()).filter_map(|t| t.session_id.clone()).collect()
}

/// Per-session tab state (#D-2300): `"open"` (has a tab, running) or `"stopped"` (has a tab, explicitly
/// stopped) -- a session with no tab at all is simply absent from this map. Lets the local-session link's
/// `sessions` tell a caller whether `stop` (process running, tab stays) or `close` (tab gone too) is the one
/// that applies, without guessing from `has_tab` alone. If a session somehow has more than one tab (not
/// supposed to happen -- this protocol assumes one tab per session, same as `tab_of_session`), the last one
/// collected into the map wins; not worth resolving since it should not occur.
pub fn tab_states(root: &LayoutNode) -> std::collections::HashMap<String, &'static str> {
    collect_containers(root)
        .into_iter()
        .flat_map(|c| c.tabs.iter())
        .filter_map(|t| t.session_id.clone().map(|sid| (sid, if t.stopped { "stopped" } else { "open" })))
        .collect()
}

/// Whether `WorkspaceView::resume_tab` has anything to do, given whether that tab currently has a live
/// `TerminalView` entry and if so whether its process has exited. `terminal_exited` is `None` when there is no
/// entry at all -- true for every tab right after a cold start (nothing has been rendered yet this launch) and
/// also right after the tab was explicitly stopped (its entry gets torn down then).
///
/// #D-2137: the bug this fixes. The old check was `!exited && !was_stopped` with `exited` defaulting to `false`
/// when there was no terminal entry -- so "no entry yet" read as "already running fine", and a tab resumed
/// through the local-session link (or any tab that simply was not the active one in its pane since launch) never
/// got its terminal built at all: `resume_tab` silently no-opped, `force_spawn_now` then found nothing to spawn,
/// and every `resume` after a restart came back "did not start a process". Needing revival is really just "is
/// there *not* a live, still-running terminal for it" -- `None` and `Some(true)` both mean yes.
pub fn needs_revival(terminal_exited: Option<bool>) -> bool {
    terminal_exited != Some(false)
}

/// What to do when a tab that is already known (stopped, or whose terminal exited) is asked to resume (#374): its own 「恢复」 button, Enter on it,
/// the sidebar's right-click 「恢复」. Unlike [`decide_open`] this starts from a tab, so a session that merely has *this* tab bound is not "already open".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResumeKnownDecision {
    /// Nothing else runs this session: bring the tab back
    Proceed,
    /// Another of this app's tabs already runs it: go there instead of starting a second process
    Switch { container_id: String, tab_id: String },
    /// A process outside this app runs it: show PID + directory, start nothing
    BlockedExternal { pid: u32, cwd: String },
}

pub fn decide_resume_known(root: &LayoutNode, s: &SessionMeta, tab_id: &str) -> ResumeKnownDecision {
    // Same "running" bar as `decide_open`: a pid of 0 means it has not been fetched yet, so do not block on it
    if !(s.running && s.pid != 0) {
        return ResumeKnownDecision::Proceed;
    }
    if !s.pty_id.is_empty() {
        // The process is this very tab's own (its terminal just has not reported back yet)
        if s.pty_id == tab_id {
            return ResumeKnownDecision::Proceed;
        }
        if let Some(c) = collect_containers(root).into_iter().find(|c| c.tabs.iter().any(|t| t.id == s.pty_id)) {
            return ResumeKnownDecision::Switch { container_id: c.id.clone(), tab_id: s.pty_id.clone() };
        }
    }
    ResumeKnownDecision::BlockedExternal { pid: s.pid, cwd: s.cwd.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::sessions::tests::session;
    use crate::workspace::model::{ContainerNode, PaneTab};

    fn tab(id: &str, kind: TabKind, sid: Option<&str>) -> PaneTab {
        PaneTab {
            id: id.into(),
            kind,
            cwd: "/w".into(),
            init_command: None,
            session_id: sid.map(String::from),
            session_short_id: None,
            label: String::new(),
            stopped: false, pinned: false,
        }
    }

    fn root(tabs: Vec<PaneTab>) -> LayoutNode {
        LayoutNode::Container(ContainerNode { id: "c1".into(), active_tab_id: tabs[0].id.clone(), tabs, tab_history: vec![] })
    }

    #[test]
    fn only_unbound_shell_and_new_tabs_are_pending() {
        let r = root(vec![
            tab("t_shell", TabKind::Shell, None),
            tab("t_new", TabKind::New, None),
            tab("t_bound", TabKind::Shell, Some("s1")),
            tab("t_resume", TabKind::Resume, Some("s2")),
        ]);
        let ids: Vec<_> = pending_tabs(&r).into_iter().map(|p| p.tab_id).collect();
        assert_eq!(ids, ["t_shell", "t_new"]);
    }

    #[test]
    fn running_session_with_matching_pty_id_binds() {
        let pending = vec![PendingTab { container_id: "c1".into(), tab_id: "t_a".into() }, PendingTab { container_id: "c1".into(), tab_id: "t_b".into() }];
        let mut a = session("sa");
        a.running = true;
        a.pty_id = "t_a".into();
        let mut stopped = session("sb");
        stopped.running = false; // An exited session isn't bound (its pty_id is left over from last time)
        stopped.pty_id = "t_b".into();
        let mut other = session("sc");
        other.running = true;
        other.pty_id = String::new(); // A session not running inside makit has no pty_id
        let sessions = vec![a, stopped, other];
        let got: Vec<_> = match_running(&pending, &sessions).into_iter().map(|(p, s)| (p.tab_id, s.session_id.clone())).collect();
        assert_eq!(got, [("t_a".to_string(), "sa".to_string())]);
    }

    /// Why test (#253): when wrong, "the session is clearly running in one of this app's tabs, but clicking it pops 『正在运行中，不能重复启动』 (already running, can't start again) instead of switching there"
    fn running(id: &str, pid: u32, pty: &str) -> SessionMeta {
        let mut s = session(id);
        s.running = true;
        s.pid = pid;
        s.pty_id = pty.into();
        s
    }

    #[test]
    fn session_in_a_resume_tab_switches_there() {
        let r = root(vec![tab("t1", TabKind::Shell, None), tab("t2", TabKind::Resume, Some("s1"))]);
        let d = decide_open(&r, &running("s1", 100, "t2"));
        assert_eq!(d, OpenDecision::Switch { container_id: "c1".into(), tab_id: "t2".into() });
    }

    #[test]
    fn session_bound_to_a_shell_tab_also_switches() {
        // Started by hand in a shell tab and auto-bound: session_id is filled in, but the tab kind is still Shell
        let r = root(vec![tab("t_shell", TabKind::Shell, Some("s1"))]);
        let d = decide_open(&r, &running("s1", 100, "t_shell"));
        assert_eq!(d, OpenDecision::Switch { container_id: "c1".into(), tab_id: "t_shell".into() }, "不能因为不是 Resume 标签就当成外部进程");
    }

    #[test]
    fn running_session_not_yet_bound_is_found_by_pty_id() {
        // claude run by hand in a shell tab, no first message yet, tab not bound, but MAKIT_PTY_ID in the process env is this tab
        let r = root(vec![tab("t_shell", TabKind::Shell, None), tab("t_other", TabKind::Shell, None)]);
        let d = decide_open(&r, &running("s9", 100, "t_shell"));
        assert_eq!(d, OpenDecision::Switch { container_id: "c1".into(), tab_id: "t_shell".into() });
    }

    #[test]
    fn running_in_another_terminal_is_blocked_with_its_pid() {
        let r = root(vec![tab("t1", TabKind::Shell, None)]);
        assert_eq!(decide_open(&r, &running("s2", 4242, "")), OpenDecision::BlockedExternal { pid: 4242, cwd: "/p".into() }, "没有 pty_id = 不是本软件开的");
        // pty_id points at a tab that no longer exists (left over from last time): also external
        assert_eq!(decide_open(&r, &running("s2", 4242, "t_gone")), OpenDecision::BlockedExternal { pid: 4242, cwd: "/p".into() });
    }

    #[test]
    fn not_running_opens_a_new_tab() {
        let r = root(vec![tab("t1", TabKind::Shell, None)]);
        let mut s = session("s3");
        s.running = false;
        s.pty_id = "t1".into(); // A pty_id left over after exit must not count as "running in this tab"
        assert_eq!(decide_open(&r, &s), OpenDecision::OpenNew);
    }

    #[test]
    fn pid_zero_running_flag_is_not_blocked() {
        // running but pid is 0 (not fetched yet): keep the old behavior -- don't block, just open
        let r = root(vec![tab("t1", TabKind::Shell, None)]);
        assert_eq!(decide_open(&r, &running("s4", 0, "")), OpenDecision::OpenNew);
    }

    /// #D-2044: a resume through the local-session link must reuse a stopped tab, not open a second one for the
    /// same session -- that was piling up tabs every time the other side resumed an ended session.
    #[test]
    fn link_resume_revives_a_stopped_tab_instead_of_opening_a_new_one() {
        let mut t = tab("t1", TabKind::Resume, Some("s1"));
        t.stopped = true;
        let r = root(vec![t]);
        assert_eq!(decide_link_resume(&r, "s1"), LinkResumeDecision::Revive { tab_id: "t1".into() });
    }

    /// A tab whose process just exited on its own (not through the explicit "stop") is not marked `stopped` either,
    /// but it is still the same tab and must be reused -- `stopped` only tells the UI which placeholder to render.
    #[test]
    fn link_resume_revives_a_live_but_not_explicitly_stopped_tab_too() {
        let r = root(vec![tab("t1", TabKind::Resume, Some("s1"))]);
        assert_eq!(decide_link_resume(&r, "s1"), LinkResumeDecision::Revive { tab_id: "t1".into() });
    }

    #[test]
    fn link_resume_opens_a_new_tab_only_when_none_matches() {
        let r = root(vec![tab("t1", TabKind::Shell, None), tab("t2", TabKind::Resume, Some("other"))]);
        assert_eq!(decide_link_resume(&r, "s1"), LinkResumeDecision::OpenNew);
    }

    /// #D-2143: `sessions`'s `has_tab` field reads straight off this -- a stopped tab and a shell tab with no
    /// session both count correctly, and the same session bound to two tabs (split) is still just one entry.
    #[test]
    fn tabbed_session_ids_collects_every_bound_tab_once_regardless_of_stopped() {
        let mut stopped = tab("t2", TabKind::Resume, Some("s2"));
        stopped.stopped = true;
        let r = root(vec![tab("t1", TabKind::Resume, Some("s1")), stopped, tab("t3", TabKind::Shell, None), tab("t4", TabKind::Resume, Some("s1"))]);
        let mut ids: Vec<_> = tabbed_session_ids(&r).into_iter().collect();
        ids.sort();
        assert_eq!(ids, ["s1", "s2"]);
    }

    /// #D-2300: `sessions`'s `tab_state` reads straight off this -- unlike `tabbed_session_ids`, `stopped` is the
    /// whole point here (it is what tells a caller whether `stop` or `close` is the applicable one).
    #[test]
    fn tab_states_distinguishes_open_from_stopped_and_omits_sessions_with_no_tab() {
        let mut stopped = tab("t2", TabKind::Resume, Some("s2"));
        stopped.stopped = true;
        let r = root(vec![tab("t1", TabKind::Resume, Some("s1")), stopped, tab("t3", TabKind::Shell, None)]);
        let states = tab_states(&r);
        assert_eq!(states.get("s1"), Some(&"open"));
        assert_eq!(states.get("s2"), Some(&"stopped"));
        assert_eq!(states.get("s3"), None, "a session with no tab is absent, not \"none\" literally");
    }

    /// #D-2137: repro for "resume did not start a process" after a restart. No terminal entry yet must mean
    /// "needs reviving", not "already running fine" -- that was the whole bug.
    #[test]
    fn no_terminal_entry_needs_revival_just_like_an_exited_one() {
        assert!(needs_revival(None), "cold start / just-stopped: no entry at all -- must still revive");
        assert!(needs_revival(Some(true)), "entry exists but its process exited -- must revive");
        assert!(!needs_revival(Some(false)), "entry exists and is still alive -- leave it alone");
    }

    /// #374: a stopped tab's 「恢复」 started a second `claude -r` when the session was already running somewhere else -- two processes writing one transcript.
    #[test]
    fn resuming_a_tab_whose_session_runs_in_another_tab_switches_there() {
        let r = root(vec![tab("t_old", TabKind::Resume, Some("s1")), tab("t_live", TabKind::Resume, Some("s1"))]);
        let d = decide_resume_known(&r, &running("s1", 100, "t_live"), "t_old");
        assert_eq!(d, ResumeKnownDecision::Switch { container_id: "c1".into(), tab_id: "t_live".into() });
    }

    #[test]
    fn resuming_a_tab_whose_session_runs_in_an_outside_terminal_is_blocked() {
        let r = root(vec![tab("t_old", TabKind::Resume, Some("s1"))]);
        assert_eq!(decide_resume_known(&r, &running("s1", 4242, ""), "t_old"), ResumeKnownDecision::BlockedExternal { pid: 4242, cwd: "/p".into() });
        // A pty_id left over from a tab that no longer exists is outside too
        assert_eq!(decide_resume_known(&r, &running("s1", 4242, "t_gone"), "t_old"), ResumeKnownDecision::BlockedExternal { pid: 4242, cwd: "/p".into() });
    }

    #[test]
    fn resuming_a_tab_proceeds_when_nothing_runs_the_session_or_the_process_is_its_own() {
        let r = root(vec![tab("t_old", TabKind::Resume, Some("s1"))]);
        let mut idle = running("s1", 100, "t_old");
        idle.running = false;
        assert_eq!(decide_resume_known(&r, &idle, "t_old"), ResumeKnownDecision::Proceed, "没在跑");
        assert_eq!(decide_resume_known(&r, &running("s1", 100, "t_old"), "t_old"), ResumeKnownDecision::Proceed, "在跑的就是这个标签自己的进程");
        assert_eq!(decide_resume_known(&r, &running("s1", 0, ""), "t_old"), ResumeKnownDecision::Proceed, "pid 还没取到：和 decide_open 一样不拦");
    }
}
