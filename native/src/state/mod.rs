//! `AppState`: data shared across the whole app (a GPUI entity, installed as the global `GlobalAppState`).
//!
//! Holds: the session list (core watcher callbacks + incremental parsing, replacing the prototype's 2s / 30s polling), the workspace model,
//! persisted prefs (pins / sidebar options / theme / notification log / switches, `NativeState`).
//! Does not hold: views' own transient state (hover, scroll position, terminal entities...), which stays in each view.
//!
//! ## Reading
//! ```ignore
//! let state = AppState::global(cx);            // Entity<AppState>
//! let s = state.read(cx);
//! s.sessions / s.workspace.state / s.prefs.pinned_sessions …
//! ```
//! A view calls `cx.observe(&state, |_, _, cx| cx.notify()).detach()` in `new` and redraws whenever data changes;
//! to tell "what changed", use `cx.subscribe(&state, |this, _, ev: &AppEvent, cx| …)`.
//!
//! ## Writing
//! ```ignore
//! state.update(cx, |s, cx| {
//!     s.workspace.split(&cid, Dir::V);   // change the workspace
//!     s.workspace_changed(cx);           // → notify + emit AppEvent::WorkspaceChanged + debounced save
//! });
//! state.update(cx, |s, cx| s.update_prefs(cx, |p| p.sidebar.collapsed ^= true)); // change prefs + save
//! ```
//! After a change **always** call the matching `*_changed` / `update_prefs`, otherwise nothing is saved and other views don't know.

pub mod binding;
pub mod capacity;
pub mod resources;
pub mod sessions;

use std::collections::HashSet;

use futures::channel::mpsc::unbounded;
use futures::StreamExt;
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global};
use makit_core::watcher::WatchEvent;
use makit_core::SessionMeta;

use crate::persist::{NativeState, Saver};
use crate::workspace::model::{default_workspace, Workspace};

/// Events emitted by AppState (received via `cx.subscribe`). Simple views only need `cx.observe`.
#[derive(Clone, Debug)]
pub enum AppEvent {
    /// The session list changed (full / incremental / running state)
    SessionsChanged,
    /// The workspace tree changed (tab open/close, splits, focus switch...)
    WorkspaceChanged,
    /// Persisted prefs changed
    PrefsChanged,
}

/// Detect Claude Code / Codex on this machine and log the result (so when something breaks the log shows "what was detected at the time", #254)
fn detect_tools() -> makit_core::environment::ToolPresence {
    let t = makit_core::environment::detect();
    log::info!(
        target: "environment",
        "tool detection: Claude Code command {} session folder {:?}; Codex command {} session folder {:?}; opencode command {} data folder {:?}",
        t.claude_bin, t.claude_dir, t.codex_bin, t.codex_dir, t.opencode_bin, t.opencode_dir
    );
    t
}

pub struct AppState {
    /// All sessions, by mtime descending (most recent first). Empty before `loaded`
    pub sessions: Vec<SessionMeta>,
    pub loaded: bool,
    /// Whether this machine shows signs of Claude Code / Codex (#197, used by the welcome card hint when there are no sessions). Checked once at startup, refreshed when the session list changes
    pub tools: makit_core::environment::ToolPresence,
    /// Workspace model (pure logic, see workspace/model.rs). Written into `prefs.workspace` when persisting
    pub workspace: Workspace,
    /// The rest of the persisted prefs. **`prefs.workspace` is only filled from `workspace` when saving**, don't read it otherwise
    pub prefs: NativeState,
    /// Sessions being archived to disk (incremental results don't overwrite them meanwhile, same as archivingRef in the TS version)
    pub archiving: HashSet<String>,
    /// Sessions picked for hibernation by the capacity-limit eviction queue (#D-2106; the sidebar uses it to tell them from "stopped by the user, #287"). Not persisted, and "why"
    /// it stopped isn't recorded -- as soon as the session runs again (whether resumed by one of these resume paths or started by the user with `claude -r` in another terminal),
    /// `sessions_changed` removes it from this set: self-healing, without relying on every resume path remembering to clean up
    pub evicted_sessions: HashSet<String>,
    saver: Option<Saver>,
    /// Last time `~/.claude/sessions/*.json` was read to bind tabs (running-changed fires every 500ms while active; 2s throttle, same as Tauri)
    last_bind_attempt: Option<std::time::Instant>,
    /// Reason the latest session scan failed (same as the error state in Tauri App.tsx; Root draws a "load failed" banner).
    /// Existing sessions are not cleared on failure -- one failed scan must not wipe the session list the user already sees
    pub load_error: Option<String>,
}

impl EventEmitter<AppEvent> for AppState {}

pub struct GlobalAppState(pub Entity<AppState>);
impl Global for GlobalAppState {}

impl AppState {
    /// Create the entity and install it as a global; start the full scan and directory watching. With `saver` None nothing is written to disk (for tests)
    pub fn init(mut prefs: NativeState, saver: Option<Saver>, cx: &mut App) -> Entity<Self> {
        let first_launch = prefs.workspace.is_none();
        let mut workspace = Workspace::new(prefs.workspace.take().unwrap_or_else(default_workspace));
        if first_launch {
            let home = dirs::home_dir().map(|h| h.display().to_string()).unwrap_or_else(|| "/".into());
            workspace.open_shell(&home);
        }
        let state = cx.new(|cx| {
            let mut s = Self {
                sessions: Vec::new(),
                loaded: false,
                tools: detect_tools(),
                workspace,
                prefs,
                archiving: HashSet::new(),
                evicted_sessions: HashSet::new(),
                saver,
                last_bind_attempt: None,
                load_error: None,
            };
            s.start_session_feed(cx);
            s
        });
        cx.set_global(GlobalAppState(state.clone()));
        state
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalAppState>().0.clone()
    }

    /// One full scan at startup, then incremental via the watcher: RunningChanged → merge running state;
    /// SessionsChanged(paths) → parse only those files (with an 800ms trailing coalesce, same as the TS version).
    fn start_session_feed(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
        let (tx, mut rx) = unbounded::<WatchEvent>();
        makit_core::watcher::start(move |ev| {
            let _ = tx.unbounded_send(ev);
        });
        cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut running = false;
                let mut paths: Vec<String> = Vec::new();
                let mut absorb = |ev: WatchEvent| match ev {
                    WatchEvent::RunningChanged => running = true,
                    WatchEvent::SessionsChanged(p) => paths.extend(p),
                };
                let first_is_file = matches!(first, WatchEvent::SessionsChanged(_));
                absorb(first);
                // Trailing coalesce is only for the jsonl path (each time parses files; title sync doesn't mind the delay);
                // running state is handled on arrival, same as Tauri (running-changed immediately calls list_running_sessions)
                if first_is_file {
                    cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
                }
                while let Ok(ev) = rx.try_recv() {
                    absorb(ev);
                }
                if running {
                    let list = cx.background_executor().spawn(async { makit_core::running::list_running_sessions() }).await;
                    if this
                        .update(cx, |s, cx| {
                            s.apply_running(list, cx);
                            s.bind_pending_tabs(false, cx);
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                if !paths.is_empty() {
                    paths.sort();
                    paths.dedup();
                    let updated = cx
                        .background_executor()
                        .spawn(async move { makit_core::sessions::list_sessions_by_paths(paths, Some("smart".into())) })
                        .await;
                    let ok = this.update(cx, |s, cx| match updated {
                        Ok(list) => {
                            s.load_error = None;
                            s.apply_updated(list, cx);
                            // codex doesn't write ~/.claude/sessions, so the running-state path can't trigger binding; try once whenever its session file changes (2s throttle)
                            s.bind_pending_tabs(false, cx);
                        }
                        // Incremental parse failed: leave the current list alone, just record the reason; the next successful scan clears it
                        Err(e) => s.load_error = Some(e),
                    });
                    if ok.is_err() {
                        break;
                    }
                }
            }
        })
        .detach();

        // Liveness patrol: a killed / crashed process or a closed terminal produces no file events (nobody deletes `sessions/<pid>.json`),
        // so watching alone never sees "stopped". While any session runs, reread the running state every 3s (all tiny files of a few dozen bytes;
        // dead processes are filtered out by `list_running_sessions`); with no running session, do nothing.
        // codex writes no files, so its start / exit can only be found by this patrol: keep patrolling while the list has a codex session (#288, see `needs_running_patrol`)
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
            let any_running = match this.update(cx, |s, _| sessions::needs_running_patrol(&s.sessions)) {
                Ok(v) => v,
                Err(_) => break,
            };
            if !any_running {
                continue;
            }
            let list = cx.background_executor().spawn(async { makit_core::running::list_running_sessions() }).await;
            if this.update(cx, |s, cx| s.apply_running(list, cx)).is_err() {
                break;
            }
        })
        .detach();
    }

    /// Full rescan (startup, ⌘R)
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let t = std::time::Instant::now();
            let result = cx
                .background_executor()
                .spawn(async { makit_core::sessions::list_sessions(Some("smart".into())) })
                .await;
            crate::perf::mark("session list returned");
            match &result {
                Ok(list) => log::debug!(target: "state", "list_sessions: {} sessions, {:?}", list.len(), t.elapsed()),
                Err(e) => log::error!(target: "state", "list_sessions failed: {e}"),
            }
            let _ = this.update(cx, |s, cx| {
                let first = !s.loaded;
                s.load_error = sessions::apply_full_scan(&mut s.sessions, result);
                s.loaded = true;
                s.sessions_changed(cx);
                if first {
                    s.bind_pending_tabs(true, cx);
                }
            });
        })
        .detach();
    }

    fn apply_running(&mut self, list: Vec<makit_core::RunningMeta>, cx: &mut Context<Self>) {
        let _stall = crate::stall::section("merge-running");
        let archiving = self.archiving.clone();
        // Archived sessions don't merge running state (same as `s.archived || archivingRef` in Tauri mergeRunning)
        if sessions::merge_running(&mut self.sessions, &list, |s| s.archived || archiving.contains(&s.session_id)) {
            self.sessions_changed(cx);
        }
    }

    fn apply_updated(&mut self, updated: Vec<SessionMeta>, cx: &mut Context<Self>) {
        let _stall = crate::stall::section("merge-updated");
        let archiving = self.archiving.clone();
        if sessions::merge_updated(&mut self.sessions, updated, |id| archiving.contains(id)) {
            self.sessions_changed(cx);
        }
    }

    pub fn session(&self, id: &str) -> Option<&SessionMeta> {
        self.sessions.iter().find(|s| s.session_id == id)
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.prefs.pinned_sessions.iter().any(|p| p == id)
    }

    /// Whether the sidebar should show this session as "put to sleep by the capacity cap" rather than plain
    /// "stopped" (#D-2106). Only meaningful while it is actually not running -- `sessions_changed` prunes a
    /// session out of `evicted_sessions` the moment it sees it running again, from any resume path.
    pub fn is_evicted(&self, id: &str) -> bool {
        self.evicted_sessions.contains(id)
    }

    pub fn toggle_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        self.update_prefs(cx, |p| {
            if let Some(i) = p.pinned_sessions.iter().position(|x| x == id) {
                p.pinned_sessions.remove(i);
            } else {
                p.pinned_sessions.push(id.to_string());
            }
        });
    }

    // ---- Exits to call after a change ----

    pub fn sessions_changed(&mut self, cx: &mut Context<Self>) {
        // Refresh detection only while there are no sessions (with sessions the hint isn't shown; a few stats, cheap)
        if self.sessions.is_empty() {
            self.tools = detect_tools();
        }
        // Self-heal: whichever path got it running again, it should no longer carry the "hibernated" mark (#D-2106)
        if !self.evicted_sessions.is_empty() {
            let sessions = &self.sessions;
            self.evicted_sessions.retain(|id| sessions.iter().find(|m| &m.session_id == id).is_none_or(|m| !m.running));
        }
        cx.emit(AppEvent::SessionsChanged);
        cx.notify();
        self.bind_running_tabs(cx);
    }

    /// A running session's `pty_id` equals an unbound tab's id → bind it (same as the `[sessions]` effect in Tauri App.tsx)
    fn bind_running_tabs(&mut self, cx: &mut Context<Self>) {
        let pending = binding::pending_tabs(&self.workspace.state.root);
        if pending.is_empty() {
            return;
        }
        let hits: Vec<(binding::PendingTab, String, String, String)> = binding::match_running(&pending, &self.sessions)
            .into_iter()
            .map(|(p, s)| (p, s.session_id.clone(), s.short_id.clone(), s.cwd.clone()))
            .collect();
        if hits.is_empty() {
            return;
        }
        for (p, sid, short, cwd) in &hits {
            self.workspace.bind_session_to_tab(&p.container_id, &p.tab_id, sid, short, None, Some(cwd));
        }
        self.workspace_changed(cx);
    }

    /// For claude that hasn't sent its first message yet (no jsonl, not in the session list): read `~/.claude/sessions/<pid>.json`
    /// (core `resolve_pty_bindings`, same as Tauri `tryBindPtyTabs`). Does nothing without tabs waiting to bind; 2s throttle, `force` skips it
    pub fn bind_pending_tabs(&mut self, force: bool, cx: &mut Context<Self>) {
        let pending = binding::pending_tabs(&self.workspace.state.root);
        if pending.is_empty() {
            return;
        }
        let now = std::time::Instant::now();
        if !force && self.last_bind_attempt.is_some_and(|t| now.duration_since(t) < std::time::Duration::from_secs(2)) {
            return;
        }
        self.last_bind_attempt = Some(now);
        let ids: Vec<String> = pending.iter().map(|p| p.tab_id.clone()).collect();
        cx.spawn(async move |this, cx| {
            // claude relies on ~/.claude/sessions/<pid>.json; codex on MAKIT_PTY_ID in the process environment + the rollout file it has open
            let bindings = cx
                .background_executor()
                .spawn(async move {
                    let mut b = makit_core::running::resolve_pty_bindings(ids.clone());
                    b.extend(makit_core::running::codex_pty_bindings(&ids));
                    b.extend(makit_core::running::opencode_pty_bindings(&ids));
                    b
                })
                .await;
            if bindings.is_empty() {
                return;
            }
            let _ = this.update(cx, |s, cx| {
                // While the background job ran, the tab may have been bound / closed by another path: go by the current workspace
                let still = binding::pending_tabs(&s.workspace.state.root);
                let mut changed = false;
                for b in bindings {
                    let Some(p) = still.iter().find(|p| p.tab_id == b.pty_id) else { continue };
                    let cwd = s.session(&b.session_id).map(|m| m.cwd.clone());
                    let label = (!b.name.is_empty()).then_some(b.name.as_str());
                    s.workspace.bind_session_to_tab(&p.container_id, &p.tab_id, &b.session_id, &b.short_id, label, cwd.as_deref());
                    changed = true;
                }
                if changed {
                    s.workspace_changed(cx);
                }
            });
        })
        .detach();
    }

    pub fn workspace_changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(AppEvent::WorkspaceChanged);
        cx.notify();
        self.save();
    }

    pub fn update_prefs(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut NativeState)) {
        let language_before = self.prefs.language.clone();
        f(&mut self.prefs);
        crate::ui_scale::set(self.prefs.ui_scale);
        if self.prefs.language != language_before {
            crate::i18n::apply(&self.prefs.language);
        }
        cx.emit(AppEvent::PrefsChanged);
        cx.notify();
        self.save();
    }

    /// All current persisted content (workspace + prefs)
    pub fn snapshot(&self) -> NativeState {
        let mut s = self.prefs.clone();
        s.workspace = Some(self.workspace.state.clone());
        s
    }

    fn save(&self) {
        if let Some(saver) = &self.saver {
            saver.save(self.snapshot());
        }
    }

    /// Call before quitting: flush debounced state immediately
    pub fn flush(&self) {
        if let Some(saver) = &self.saver {
            saver.save(self.snapshot());
            saver.flush();
        }
    }
}
