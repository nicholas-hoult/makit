//! Switch and write bridge for the local session interface (#299): the settings 「允许本机其他程序读取会话」 (let other local programs read sessions) and 「允许从手机回话和批准」 (allow replying and approving from the phone).
//! Both are off by default; toggling takes effect immediately, and on quit the interface is stopped and the socket cleaned up.
//!
//! The interface itself lives in `makit_core::link` (protocol, security checks); this module handles three things:
//! 1. When to start and when to stop ([`decide`]);
//! 2. How requests that touch the UI get back to the GPUI main thread: the socket thread sends a [`MainRequest`] into a channel, and the main thread handles it and replies ([`attach_window`]).
//!    This covers writing to terminals, taking screen snapshots, opening new session tabs, and resuming sessions;
//! 3. The session list and transcripts use core's `CoreBackend` directly, without the main thread.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use futures::StreamExt;
use gpui::{App, Entity, WindowHandle};
use makit_core::link::{AfterRestart, Backend, CoreBackend, Cursor, Handle, OpenError, Screen, SessionInfo, TranscriptPage, UpdateStatus};

use crate::state::{AppEvent, AppState};

/// What to do after comparing the preference with the actual state.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Keep,
}

/// Pure decision: wanted on but not running → start; wanted off but running → stop; otherwise leave it.
/// Why test this separately: one wrong toggle means either the user turned it off but it still listens (they think it's safe but it isn't off), or it's on but never came up (other programs can't connect).
pub fn decide(enabled: bool, running: bool) -> Action {
    match (enabled, running) {
        (true, false) => Action::Start,
        (false, true) => Action::Stop,
        _ => Action::Keep,
    }
}

/// Work for the main thread.
#[derive(Debug, PartialEq)]
pub enum MainOp {
    /// Write bytes to the session's terminal
    Write { session_id: String, bytes: Vec<u8> },
    /// Screen snapshot of the session's terminal
    Screen { session_id: String },
    /// Open a new tab in the directory and start the tool (already checked by `plan_open` / `validate_open_text`), `text` is the first message; `trust`/
    /// `permission_mode` see #D-2168 (claude only; `handle_line` has already vetted the tool before the call)
    /// `session_id`: the id a claude session must take (`--session-id`, #344); `None` for an old-style open
    Open { cwd: String, tool: String, text: Option<String>, trust: bool, permission_mode: Option<String>, session_id: Option<String> },
    /// Resume an ended session; the tab reuse policy belongs to the caller (#D-2138/#D-2140): with `allow_new_tab` false and no tab to reuse, it opens nothing and returns a structured refusal;
    /// `permission_mode` see #D-2168 (only used when a new tab is really opened; silently ignored when reusing a tab)
    Resume { session_id: String, allow_new_tab: bool, permission_mode: Option<String> },
    /// Stop the session's process and keep the tab (same as the sidebar's 「停止会话」 (stop session), #D-2299); refused by default while running / waiting for approval, runs only with `force:true`
    Stop { session_id: String, force: bool },
    /// Really close this session's tab (same as the sidebar's 「关闭」 (close), #D-2300); same refusal rules as `Stop`
    Close { session_id: String, force: bool },
    /// The session was archived / taken out of the archive through the link (#372): the app's own list has to follow, or the link's `sessions` keeps answering from a stale copy
    SetArchived { session_id: String, archived: bool },
    /// The session was deleted (moved to the trash) through the link: drop it from the app's list and close its tab
    Removed { session_id: String },
    /// Something came back that the list does not have (a restored session): rescan
    Rescan,
    /// The local session interface's `update check` (#D-2122): the currently known update status, not a forced online recheck
    UpdateCheck,
    /// The local session interface's `update install`: install the new version already found and restart; `after_restart` is the session to pick up after the restart
    UpdateInstall { after_restart: Option<AfterRestart> },
}

/// The main thread's reply.
#[derive(Debug, PartialEq)]
pub enum MainReply {
    Done,
    Screen(Screen),
    UpdateStatus(UpdateStatus),
    /// `resume` succeeded: which branch it actually took (#D-2138).
    Resumed(makit_core::link::ResumeAction),
}

/// One request: sent by the socket thread to the main thread, with the reply coming back on `reply`. Errors are `OpenError` (not a plain `String`): when `open`/`resume`
/// hit the capacity limit they must carry the structured `capacity_limit` (#D-2099); `Write`/`Screen` use the same channel with errors wrapped as is in
/// `OpenError::Other`, and `From<OpenError> for String` downgrades them back to plain messages in each `Backend` method
pub struct MainRequest {
    pub op: MainOp,
    pub reply: std_mpsc::Sender<Result<MainReply, OpenError>>,
}

/// Upper bound on waiting for the main thread's reply. Even when the main thread is busy (e.g. heavy output), the phone shouldn't spin forever.
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);

/// The app's own session list, mirrored for the socket thread (None until the first full scan has finished, or while the link is off).
pub type LiveSessions = Arc<Mutex<Option<Vec<makit_core::SessionMeta>>>>;

/// Backend for the interface: reads go to core, writes go through the channel to the main thread.
pub struct NativeBackend {
    core: CoreBackend,
    write_on: Arc<AtomicBool>,
    tx: UnboundedSender<MainRequest>,
    timeout: Duration,
    /// Current state of each session's tab ("open"/"stopped"; sessions without a tab are not in this map; #D-2143's `has_tab` and #D-2300's
    /// `tab_state` both read from here); the main thread updates it on `WorkspaceChanged`, this side only reads it, without going through the main thread
    tab_states: Arc<Mutex<HashMap<String, &'static str>>>,
    /// The `sessions` op reads this when it holds a list: the app already keeps it current (full scan + incremental updates + the
    /// running patrol), so answering from it costs nothing, where `CoreBackend` rescans every session file's mtime (~230 ms of
    /// syscalls, repeated every 5 s by a polling client). Without a list yet (start-up), it falls back to that scan.
    live: LiveSessions,
}

impl NativeBackend {
    pub fn new(write_on: Arc<AtomicBool>, tx: UnboundedSender<MainRequest>, tab_states: Arc<Mutex<HashMap<String, &'static str>>>) -> Self {
        Self { core: CoreBackend::new(), write_on, tx, timeout: WRITE_TIMEOUT, tab_states, live: Arc::new(Mutex::new(None)) }
    }

    pub fn with_live(mut self, live: LiveSessions) -> Self {
        self.live = live;
        self
    }

    fn ask(&self, op: MainOp) -> Result<MainReply, OpenError> {
        let (reply, wait) = std_mpsc::channel();
        self.tx.unbounded_send(MainRequest { op, reply }).map_err(|_| OpenError::from("makit is shutting down"))?;
        wait.recv_timeout(self.timeout).map_err(|_| OpenError::from("makit did not respond"))?
    }

    fn ask_done(&self, op: MainOp) -> Result<(), OpenError> {
        match self.ask(op)? {
            MainReply::Done => Ok(()),
            MainReply::Screen(_) | MainReply::UpdateStatus(_) | MainReply::Resumed(_) => Err("unexpected reply".into()),
        }
    }
}

impl Backend for NativeBackend {
    fn sessions(&self, limit: usize) -> Result<Vec<SessionInfo>, String> {
        let live = self.live.lock().unwrap().clone();
        let mut list = match live {
            Some(all) => makit_core::link::session_infos(all, limit),
            None => self.core.sessions(limit)?,
        };
        let states = self.tab_states.lock().unwrap();
        for s in &mut list {
            let state = states.get(&s.session_id).copied();
            s.has_tab = state.is_some();
            s.tab_state = state.unwrap_or("none").to_string();
        }
        Ok(list)
    }

    fn transcript(&self, session_id: &str, cursor: Cursor) -> Result<TranscriptPage, String> {
        self.core.transcript(session_id, cursor)
    }

    fn write_enabled(&self) -> bool {
        self.write_on.load(Ordering::SeqCst)
    }

    fn session_state(&self, session_id: &str) -> Option<(String, String)> {
        self.core.session_state(session_id)
    }

    /// #D-2188: must not inherit the default (`self.sessions(MAX_LIMIT)`, which `CoreBackend::sessions` filters
    /// to non-archived and caps) -- `resume` on an archived-but-still-on-disk session needs this to say it
    /// exists, same as `CoreBackend::session_exists` itself already correctly does by looking the file up on
    /// disk directly.
    fn session_exists(&self, session_id: &str) -> bool {
        self.core.session_exists(session_id)
    }

    fn write(&self, session_id: &str, bytes: Vec<u8>) -> Result<(), String> {
        Ok(self.ask_done(MainOp::Write { session_id: session_id.to_string(), bytes })?)
    }

    fn screen(&self, session_id: &str) -> Result<Screen, String> {
        match self.ask(MainOp::Screen { session_id: session_id.to_string() })? {
            MainReply::Screen(s) => Ok(s),
            MainReply::Done | MainReply::UpdateStatus(_) | MainReply::Resumed(_) => Err("unexpected reply".into()),
        }
    }

    fn open(&self, cwd: &str, tool: &str, text: Option<&str>, trust: bool, permission_mode: Option<&str>) -> Result<(), OpenError> {
        self.ask_done(MainOp::Open { cwd: cwd.to_string(), tool: tool.to_string(), text: text.map(String::from), trust, permission_mode: permission_mode.map(String::from), session_id: None })
    }

    fn open_pinned(&self, cwd: &str, tool: &str, text: Option<&str>, trust: bool, permission_mode: Option<&str>, session_id: &str) -> Result<(), OpenError> {
        self.ask_done(MainOp::Open { cwd: cwd.to_string(), tool: tool.to_string(), text: text.map(String::from), trust, permission_mode: permission_mode.map(String::from), session_id: Some(session_id.to_string()) })
    }

    fn supports_pinned_session_id(&self) -> bool {
        true
    }

    fn resume(&self, session_id: &str, allow_new_tab: bool, permission_mode: Option<&str>) -> Result<makit_core::link::ResumeAction, OpenError> {
        match self.ask(MainOp::Resume { session_id: session_id.to_string(), allow_new_tab, permission_mode: permission_mode.map(String::from) })? {
            MainReply::Resumed(action) => Ok(action),
            MainReply::Done | MainReply::Screen(_) | MainReply::UpdateStatus(_) => Err("unexpected reply".into()),
        }
    }

    fn stop(&self, session_id: &str, force: bool) -> Result<(), OpenError> {
        self.ask_done(MainOp::Stop { session_id: session_id.to_string(), force })
    }

    fn close(&self, session_id: &str, force: bool) -> Result<(), OpenError> {
        self.ask_done(MainOp::Close { session_id: session_id.to_string(), force })
    }

    fn update_check(&self) -> Result<UpdateStatus, String> {
        match self.ask(MainOp::UpdateCheck)? {
            MainReply::UpdateStatus(s) => Ok(s),
            MainReply::Done | MainReply::Screen(_) | MainReply::Resumed(_) => Err("unexpected reply".into()),
        }
    }

    fn update_install(&self, after_restart: Option<AfterRestart>) -> Result<(), String> {
        Ok(self.ask_done(MainOp::UpdateInstall { after_restart })?)
    }

    // The file work is the core's; then the app's own list is told, because the link answers `sessions` from a copy of it. A failure to tell
    // (window closed) is not the caller's problem: the change itself is on disk.
    fn archive(&self, session_id: &str) -> Result<(), String> {
        self.core.archive(session_id)?;
        let _ = self.ask_done(MainOp::SetArchived { session_id: session_id.to_string(), archived: true });
        Ok(())
    }

    fn unarchive(&self, session_id: &str) -> Result<(), String> {
        self.core.unarchive(session_id)?;
        let _ = self.ask_done(MainOp::SetArchived { session_id: session_id.to_string(), archived: false });
        Ok(())
    }

    fn delete(&self, session_id: &str) -> Result<(), String> {
        self.core.delete(session_id)?;
        let _ = self.ask_done(MainOp::Removed { session_id: session_id.to_string() });
        Ok(())
    }

    fn undelete(&self, session_id: &str) -> Result<(), String> {
        self.core.undelete(session_id)?;
        let _ = self.ask_done(MainOp::Rescan);
        Ok(())
    }

    fn sessions_archived(&self, limit: usize) -> Result<Vec<SessionInfo>, String> {
        let live = self.live.lock().unwrap().clone();
        match live {
            Some(all) => Ok(makit_core::link::archived_session_infos(all, limit)),
            None => self.core.sessions_archived(limit),
        }
    }
}

/// Mirror the app's session list for the socket thread, but only while the link is on and the first full scan is done:
/// cloning a thousand sessions on every change is not worth it when nobody can ask.
fn refresh_live(live: &LiveSessions, state: &AppState) {
    let want = state.prefs.link_enabled && state.loaded;
    *live.lock().unwrap() = want.then(|| state.sessions.clone());
}

/// At startup decide from the preferences whether to start, then follow preference changes immediately; stop on quit. Call after `AppState::init`.
/// Returns the receiver for write requests, to be handed to [`attach_window`] once the window exists.
pub fn init(state: &Entity<AppState>, cx: &mut App) -> UnboundedReceiver<MainRequest> {
    let (tx, rx) = unbounded::<MainRequest>();
    let write_on = Arc::new(AtomicBool::new(false));
    let running: Arc<Mutex<Option<Handle>>> = Arc::new(Mutex::new(None));
    let tab_states: Arc<Mutex<HashMap<String, &'static str>>> = Arc::new(Mutex::new(crate::state::binding::tab_states(&state.read(cx).workspace.state.root)));
    let live: LiveSessions = Arc::new(Mutex::new(None));
    let sync = {
        let running = running.clone();
        let live = live.clone();
        let write_on = write_on.clone();
        let tab_states = tab_states.clone();
        move |enabled: bool, write: bool| {
            // With the read switch off, writing is never available; once the interface stops, nobody can call it anyway
            write_on.store(enabled && write, Ordering::SeqCst);
            let mut slot = running.lock().expect("link switch lock");
            match decide(enabled, slot.is_some()) {
                Action::Start => *slot = makit_core::link::start(Arc::new(NativeBackend::new(write_on.clone(), tx.clone(), tab_states.clone()).with_live(live.clone()))),
                Action::Stop => {
                    if let Some(h) = slot.take() {
                        h.stop();
                    }
                }
                Action::Keep => {}
            }
        }
    };
    {
        let p = &state.read(cx).prefs;
        sync(p.link_enabled, p.link_write_enabled);
    }
    let on_prefs = sync.clone();
    let live_sub = live.clone();
    cx.subscribe(state, move |state, ev: &AppEvent, cx| match ev {
        AppEvent::PrefsChanged => {
            let p = &state.read(cx).prefs;
            on_prefs(p.link_enabled, p.link_write_enabled);
            refresh_live(&live_sub, state.read(cx));
        }
        // `sessions`' `has_tab` / `tab_state` (#D-2143/#D-2300) read this without hopping to the main thread --
        // keep it current whenever the workspace changes instead
        AppEvent::WorkspaceChanged => {
            *tab_states.lock().unwrap() = crate::state::binding::tab_states(&state.read(cx).workspace.state.root);
        }
        AppEvent::SessionsChanged => refresh_live(&live_sub, state.read(cx)),
    })
    .detach();
    cx.on_app_quit(move |_| {
        if let Some(h) = running.lock().expect("link switch lock").take() {
            h.stop();
        }
        async {}
    })
    .detach();
    rx
}

/// Once the window exists, serve main-thread requests (write to a terminal, take a screen, open a new session, resume a session) and send results back to the socket thread.
pub fn attach_window(handle: WindowHandle<crate::app::Root>, mut rx: UnboundedReceiver<MainRequest>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Some(req) = rx.next().await {
            let op = req.op;
            let result = handle
                .update(cx, move |root, window, cx| run(root, op, window, cx))
                .unwrap_or_else(|_| Err("makit window is closed".into()));
            // The requester may already have timed out and gone; failing to reply is fine
            let _ = req.reply.send(result);
        }
    })
    .detach();
}

/// Forces `tab_id`'s terminal to actually spawn now (not the next render pass): `Ok` only once a process is
/// really running, `Err` with a reason otherwise (#D-2118 -- see `WorkspaceView::force_spawn_now`'s own doc for
/// why this step cannot be skipped).
fn confirm_spawned(ws: &Entity<crate::workspace::WorkspaceView>, tab_id: &str, window: &mut gpui::Window, cx: &mut gpui::App, what: &str) -> Result<(), OpenError> {
    if ws.update(cx, |w, cx| w.force_spawn_now(tab_id, window, cx)) {
        Ok(())
    } else {
        Err(format!("{what} did not start a process").into())
    }
}

/// #D-2168: canonicalizes `cwd` (resolves `..` and symlinks -- the same form Claude Code's own `process.cwd()`
/// ends up recording in `~/.claude.json`, since POSIX `getcwd()` is already symlink-free) and refuses unless it
/// lands under one of the user's own configured auto-trust roots (also canonicalized), *before* writing
/// anything. Only then does it mark that directory trusted via [`makit_core::claude_config::trust_directory`].
fn try_trust_directory(cwd: &str, cx: &gpui::App) -> Result<(), OpenError> {
    let canonical_cwd = std::fs::canonicalize(cwd).map_err(|e| OpenError::from(format!("cwd: {e}")))?;
    let roots: Vec<std::path::PathBuf> =
        AppState::global(cx).read(cx).prefs.trust_roots.iter().filter_map(|r| std::fs::canonicalize(r).ok()).collect();
    if !makit_core::claude_config::is_under_trusted_root(&canonical_cwd, &roots) {
        return Err(OpenError::not_trusted_root("cwd is not under any configured auto-trust root"));
    }
    makit_core::claude_config::trust_directory(&canonical_cwd.to_string_lossy()).map_err(OpenError::from)
}

fn run(root: &mut crate::app::Root, op: MainOp, window: &mut gpui::Window, cx: &mut gpui::Context<crate::app::Root>) -> Result<MainReply, OpenError> {
    let ws = root.workspace_view();
    match op {
        MainOp::Write { session_id, bytes } => ws.update(cx, |w, cx| w.write_to_session(&session_id, bytes, cx)).map(|_| MainReply::Done).map_err(OpenError::from),
        MainOp::Screen { session_id } => ws.update(cx, |w, cx| w.screen_of_session(&session_id, cx)).map(MainReply::Screen).map_err(OpenError::from),
        MainOp::Open { cwd, tool, text, trust, permission_mode, session_id } => {
            if let Some(e) = crate::overlays::session_ops::capacity_block(cx) {
                return Err(e);
            }
            if trust {
                try_trust_directory(&cwd, cx)?;
            }
            let state = AppState::global(cx);
            let tab_id = state.update(cx, |s, cx| {
                let tid = s.workspace.open_new_session_with_id(&cwd, makit_core::ai_provider::tool_arg(&tool), text.as_deref(), permission_mode.as_deref(), session_id.as_deref());
                s.workspace_changed(cx);
                tid
            });
            let result = confirm_spawned(&ws, &tab_id, window, cx, "open");
            if result.is_ok() {
                crate::overlays::show_toast(crate::ts!("link.toast.remote_input"), crate::overlays::toast::REMOTE_INPUT, cx);
            }
            result.map(|_| MainReply::Done)
        }
        MainOp::Resume { session_id, allow_new_tab, permission_mode } => {
            if AppState::global(cx).read(cx).session(&session_id).is_none() {
                return Err("session not found".into());
            }
            if let Some(e) = crate::overlays::session_ops::capacity_block(cx) {
                return Err(e);
            }
            // The tab-reuse-vs-open-new policy is the caller's, not makit's (#D-2138/#D-2140): `resume_session`
            // itself refuses with `OpenError::no_tab` when `allow_new_tab` is false and there is nothing to
            // reuse, without opening anything.
            let (tab_id, action) = crate::overlays::session_ops::resume_session(&session_id, allow_new_tab, permission_mode.as_deref(), cx)?;
            confirm_spawned(&ws, &tab_id, window, cx, "resume").map(|_| MainReply::Resumed(action))
        }
        MainOp::SetArchived { session_id, archived } => {
            crate::overlays::session_ops::set_archived_for_link(&session_id, archived, cx);
            Ok(MainReply::Done)
        }
        MainOp::Removed { session_id } => {
            crate::overlays::session_ops::remove_session_for_link(&session_id, cx);
            Ok(MainReply::Done)
        }
        MainOp::Rescan => {
            AppState::global(cx).update(cx, |s, cx| s.refresh(cx));
            Ok(MainReply::Done)
        }
        MainOp::Stop { session_id, force } => crate::overlays::session_ops::stop_session_for_link(&session_id, force, cx).map(|_| MainReply::Done),
        MainOp::Close { session_id, force } => crate::overlays::session_ops::close_session_for_link(&session_id, force, cx).map(|_| MainReply::Done),
        MainOp::UpdateCheck => {
            let s = crate::update::status(cx);
            let (state, latest, notes, page_url) = match &s {
                crate::update::Status::Idle => ("idle", None, String::new(), String::new()),
                crate::update::Status::Checking => ("checking", None, String::new(), String::new()),
                crate::update::Status::Available(r) => ("available", Some(r.version.clone()), r.notes.clone(), r.page_url.clone()),
                crate::update::Status::Installing(r) => ("installing", Some(r.version.clone()), r.notes.clone(), r.page_url.clone()),
            };
            // This reply reports the currently known state; if nothing is checking / installing, kick off a new check, whose result the caller sees on its next check
            crate::update::check_now(false, cx);
            Ok(MainReply::UpdateStatus(UpdateStatus { current: crate::update::current_version().to_string(), state: state.to_string(), latest, notes, page_url }))
        }
        MainOp::UpdateInstall { after_restart } => {
            let Some(release) = crate::update::available(cx) else {
                return Err("no update available, call update check first".into());
            };
            match crate::update::apply::plan(&release, crate::app::is_dev_instance()) {
                crate::update::apply::Plan::InPlace(_) => {
                    if let Some(ar) = &after_restart {
                        crate::update::after_restart::stash(&crate::update::after_restart::Continuation { session_id: ar.session_id.clone(), text: ar.text.clone() });
                    }
                    crate::update::install(release, cx);
                    Ok(MainReply::Done)
                }
                _ => Err("this machine cannot update in place (homebrew-managed install or a dev instance): use the in-app update pill instead".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decide_starts_stops_or_keeps() {
        assert_eq!(decide(true, false), Action::Start);
        assert_eq!(decide(false, true), Action::Stop);
        assert_eq!(decide(true, true), Action::Keep);
        assert_eq!(decide(false, false), Action::Keep);
    }

    /// #D-2188: `Backend::session_exists`'s default implementation goes through `self.sessions(MAX_LIMIT)` --
    /// which `CoreBackend::sessions` filters to non-archived sessions and caps at `MAX_LIMIT` -- so it is wrong
    /// for any backend whose `sessions()` can leave sessions out for a reason that has nothing to do with
    /// whether they still exist (archived, or simply past the cap). `CoreBackend` itself gets this right
    /// (`session_exists` looks the file up on disk directly, ignoring `archived` and any cap) but
    /// `NativeBackend` wraps one and must not silently fall back to the broken default: it has to override
    /// `session_exists` to defer to its own `core`'s correct one. A missing override here is exactly how this
    /// bug slipped in once already (real repro: a session archived via the sidebar, still on disk, made
    /// `resume` reply `{"ok":false,"error":"session not found"}` on this machine on 2026-11-20) -- scanning the
    /// source for the override, rather than only asserting behavior, is what actually catches "someone deleted
    /// the override" the next time, since a real-disk assertion can't be made deterministic in a unit test.
    #[test]
    fn session_exists_is_overridden_to_defer_to_core_not_the_capped_sessions_list() {
        let src = include_str!("link_switch.rs");
        let impl_start = src.find("impl Backend for NativeBackend").expect("the impl block itself");
        let impl_block = &src[impl_start..];
        let impl_end = impl_block.find("\n}\n").map(|i| i + 1).unwrap_or(impl_block.len());
        assert!(impl_block[..impl_end].contains("fn session_exists"), "NativeBackend must override session_exists, not inherit the default");
    }

    #[test]
    fn link_is_off_by_default_and_old_state_files_load_with_it_off() {
        let d = crate::persist::NativeState::default();
        assert!(!d.link_enabled);
        assert!(!d.link_write_enabled);
        // State files from older versions lack these two fields: treat them as off; a missing field must not fail the load
        let old: crate::persist::NativeState = serde_json::from_str(r#"{"version":1,"reflow_view":true}"#).unwrap();
        assert!(!old.link_enabled && !old.link_write_enabled);
        assert!(old.reflow_view);
        // Old state with only reading enabled: writing stays off
        let read_only: crate::persist::NativeState = serde_json::from_str(r#"{"version":1,"link_enabled":true}"#).unwrap();
        assert!(read_only.link_enabled && !read_only.link_write_enabled);
    }

    // Why test this separately: writes cross a thread boundary. A lost reply means the phone spins forever; a wrong reply means "sent" but nothing in the terminal.
    fn backend(timeout_ms: u64) -> (NativeBackend, UnboundedReceiver<MainRequest>) {
        let (tx, rx) = unbounded();
        let mut b = NativeBackend::new(Arc::new(AtomicBool::new(true)), tx, Arc::new(Mutex::new(HashMap::new())));
        b.timeout = Duration::from_millis(timeout_ms);
        (b, rx)
    }

    #[test]
    fn write_waits_for_the_main_thread_and_returns_its_answer() {
        let (b, mut rx) = backend(2000);
        let main = std::thread::spawn(move || {
            let req = futures::executor::block_on(rx.next()).expect("a request");
            assert_eq!(req.op, MainOp::Write { session_id: "s1".into(), bytes: b"\r".to_vec() });
            req.reply.send(Ok(MainReply::Done)).unwrap();
            let req = futures::executor::block_on(rx.next()).expect("a second request");
            req.reply.send(Err("session not open in makit".into())).unwrap();
        });
        assert_eq!(b.write("s1", b"\r".to_vec()), Ok(()));
        assert_eq!(b.write("s2", b"x".to_vec()), Err("session not open in makit".into()));
        main.join().unwrap();
    }

    #[test]
    fn write_fails_fast_when_nobody_receives_and_times_out_when_nobody_answers() {
        let (b, rx) = backend(50);
        // The main thread never replies: time out, don't hang forever
        assert_eq!(b.write("s1", vec![1]), Err("makit did not respond".into()));
        // The receiver is gone (makit is quitting): fail immediately
        drop(rx);
        assert_eq!(b.write("s1", vec![1]), Err("makit is shutting down".into()));
    }

    // Why: the app's own list answers `sessions` instead of a disk rescan every 5 s. The fake ids below do not exist on disk, so
    // getting exactly them back proves the snapshot was used (a scan would return whatever this machine has).
    #[test]
    fn sessions_are_answered_from_the_live_list_with_tab_state() {
        let (tx, _rx) = unbounded();
        let tabs: Arc<Mutex<HashMap<String, &'static str>>> = Arc::new(Mutex::new(HashMap::from([("live-b".to_string(), "open")])));
        let live: LiveSessions = Arc::new(Mutex::new(Some(vec![
            crate::sidebar::groups::tests::mk("live-a", false, "", 10),
            crate::sidebar::groups::tests::mk("live-b", true, "busy", 20),
        ])));
        let b = NativeBackend::new(Arc::new(AtomicBool::new(false)), tx, tabs).with_live(live);
        let list = b.sessions(10).unwrap();
        let ids: Vec<&str> = list.iter().map(|s| s.session_id.as_str()).collect();
        assert_eq!(ids, ["live-b", "live-a"], "newest first, nothing from disk");
        assert!(list[0].has_tab && list[0].tab_state == "open");
        assert!(!list[1].has_tab && list[1].tab_state == "none");
        assert_eq!(list[0].state, "busy");
    }

    #[test]
    fn write_flag_follows_the_switch() {
        let (tx, _rx) = unbounded();
        let on = Arc::new(AtomicBool::new(false));
        let b = NativeBackend::new(on.clone(), tx, Arc::new(Mutex::new(HashMap::new())));
        assert!(!b.write_enabled());
        on.store(true, Ordering::SeqCst);
        assert!(b.write_enabled());
    }

    #[test]
    fn screen_open_and_resume_reach_the_main_thread_with_their_arguments() {
        let (b, mut rx) = backend(2000);
        let screen = Screen { cols: 80, rows: 2, cursor_x: 1, cursor_y: 0, lines: vec!["hi".into(), String::new()] };
        let expected = screen.clone();
        let main = std::thread::spawn(move || {
            let next = |rx: &mut UnboundedReceiver<MainRequest>| futures::executor::block_on(rx.next()).expect("a request");
            let req = next(&mut rx);
            assert_eq!(req.op, MainOp::Screen { session_id: "s1".into() });
            req.reply.send(Ok(MainReply::Screen(screen))).unwrap();
            let req = next(&mut rx);
            assert_eq!(req.op, MainOp::Open { cwd: "/Users/me/p".into(), tool: "codex".into(), text: None, trust: false, permission_mode: None, session_id: None });
            req.reply.send(Ok(MainReply::Done)).unwrap();
            let req = next(&mut rx);
            assert_eq!(
                req.op,
                MainOp::Open { cwd: "/Users/me/p".into(), tool: "claude".into(), text: Some("hi there".into()), trust: true, permission_mode: Some("acceptEdits".into()), session_id: None }
            );
            req.reply.send(Ok(MainReply::Done)).unwrap();
            let req = next(&mut rx);
            assert_eq!(req.op, MainOp::Resume { session_id: "s9".into(), allow_new_tab: false, permission_mode: None });
            req.reply.send(Err("session not found".into())).unwrap();
            let req = next(&mut rx);
            assert_eq!(req.op, MainOp::Resume { session_id: "s3".into(), allow_new_tab: true, permission_mode: Some("acceptEdits".into()) });
            req.reply.send(Ok(MainReply::Resumed(makit_core::link::ResumeAction::OpenedNewTab))).unwrap();
            // A reply of the wrong kind is an error, not a silent success
            let req = next(&mut rx);
            req.reply.send(Ok(MainReply::Done)).unwrap();
        });
        assert_eq!(b.screen("s1"), Ok(expected));
        assert_eq!(b.open("/Users/me/p", "codex", None, false, None), Ok(()));
        assert_eq!(b.open("/Users/me/p", "claude", Some("hi there"), true, Some("acceptEdits")), Ok(()));
        assert_eq!(b.resume("s9", false, None), Err("session not found".into()));
        assert_eq!(
            b.resume("s3", true, Some("acceptEdits")),
            Ok(makit_core::link::ResumeAction::OpenedNewTab),
            "allow_new_tab and permission_mode reach the main thread and the Resumed reply carries the action back"
        );
        assert_eq!(b.screen("s1"), Err("unexpected reply".into()));
        main.join().unwrap();
    }
}
