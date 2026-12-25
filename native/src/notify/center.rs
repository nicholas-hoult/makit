//! `Notifier`: the notification runtime (a GPUI entity, mounted as the global `GlobalNotifier`). It wires the pure logic together:
//!
//! ```text
//! hook line ──classify_hook_event──┐
//!                                ├─ Arbiter (primary/secondary per kind) ─ deliver (on screen? switches?) ─ Book (record reducer) ─ Effects
//! session list status ─classify_status_change─┘                                                                              │
//!   banner / withdraw -> system (UNUserNotificationCenter) · Dock badge · save (prefs.notifications) · flash window ◄─┘
//! ```
//!
//! When things get marked read (#215 section 4): when the window is focused and the active tab is that session (tab switch, window back to front); on clicking the banner; on clicking the entry in the notification center;
//! on typing in the terminal (package A calls `mark_session_read`).

use crate::tr;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use futures::channel::mpsc::unbounded;
use futures::StreamExt;
use gpui::{App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, Global, Pixels, ScrollHandle, Window};

use crate::state::{AppEvent, AppState};
use crate::workspace::model::collect_containers;

use super::book::{Banner, Book, Effects};
use super::classify::{classify_hook_event, classify_status_change, Arbiter, RunStatus};
use super::deliver::{self, deliver, is_on_screen, on_screen_session};
use super::model::{Kind, Signal};
use super::system::{set_dock_badge, Permission, SysEvent, System};

/// Duration of the window flash (App.css `window-notify-flash 0.55s`)
pub const FLASH_MS: u64 = 550;

/// Events the Notifier sends to other packages (`cx.subscribe(&notifier, …)`)
#[derive(Clone, Debug, PartialEq)]
pub enum NotifyEvent {
    /// On jump the session was already in a tab and has been switched to: ask package C to flash the landing marker on that pane (the Tauri version's `flashContainer`)
    FlashPane { container_id: String },
    /// On jump the session is in no tab: ask package B to locate it in the sidebar (the Tauri version's `revealSidebarSession`). Locate only, do not open
    RevealSession { session_id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Hook,
    Status,
}

pub struct Notifier {
    state: Entity<AppState>,
    pub book: Book,
    arbiter: Arbiter,
    /// Last seen running status (the status-file path diffs against it)
    status_prev: HashMap<String, RunStatus>,
    /// Whether the first status observation has been made: a wait seen on the first observation only goes into the center, no banner (checklist G "first poll after startup")
    status_baseline: bool,
    pub window_active: bool,
    pub permission: Permission,
    system: System,
    /// Banner that arrived while the permission dialog is still open: re-sent after authorization (only the newest is kept; the same session replaces anyway)
    pending_banner: Option<Banner>,
    last_badge: Option<usize>,

    // ---- Drawer ----
    pub open: bool,
    /// Keyboard-highlighted row (index into book.records)
    pub selected: Option<usize>,
    /// Position of the bell in the window (recorded when package C draws the bell in the title bar; the drawer's left aligns to it, checklist A "position the drawer at the bell's left")
    pub bell_bounds: Option<Bounds<Pixels>>,
    pub focus: FocusHandle,
    restore_focus: Option<FocusHandle>,
    /// List scrolling (scrolls the highlighted row into view on keyboard moves)
    pub scroll: ScrollHandle,
    pub scrollbar: Entity<crate::scrollbar::Scrollbar>,

    // ---- Window flash ----
    pub flash_seq: u64,
    pub flash_until: Option<Instant>,
}

impl EventEmitter<NotifyEvent> for Notifier {}

pub struct GlobalNotifier(pub Entity<Notifier>);
impl Global for GlobalNotifier {}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Notifier {
    /// Create the entity, mount the global, start the hook server and the system notification layer. Call after `AppState::init` and before opening the window
    pub fn init(state: Entity<AppState>, cx: &mut App) -> Entity<Self> {
        let (sys_tx, mut sys_rx) = unbounded::<SysEvent>();
        let (hook_tx, mut hook_rx) = unbounded::<String>();
        let book = Book::from_saved(&state.read(cx).prefs.notifications);
        let system = System::start(sys_tx);
        let this = cx.new(|cx| {
            cx.subscribe(&state, |this: &mut Self, _, ev: &AppEvent, cx| match ev {
                AppEvent::SessionsChanged => this.on_sessions_changed(cx),
                AppEvent::WorkspaceChanged => this.read_what_is_on_screen(cx),
                AppEvent::PrefsChanged => {}
            })
            .detach();
            cx.spawn(async move |this, cx| {
                while let Some(line) = hook_rx.next().await {
                    if this.update(cx, |n, cx| n.on_hook_line(&line, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
            cx.spawn(async move |this, cx| {
                while let Some(ev) = sys_rx.next().await {
                    if this.update(cx, |n, cx| n.on_sys_event(ev, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
            let scroll = ScrollHandle::new();
            let scrollbar = crate::scrollbar::Scrollbar::handle(&scroll, cx);
            Self {
                state: state.clone(),
                book,
                arbiter: Arbiter::default(),
                status_prev: HashMap::new(),
                status_baseline: false,
                window_active: true,
                permission: if system.available() { Permission::Unknown } else { Permission::Unavailable },
                pending_banner: None,
                system,
                last_badge: None,
                open: false,
                selected: None,
                bell_bounds: None,
                focus: cx.focus_handle(),
                restore_focus: None,
                scroll,
                scrollbar,
                flash_seq: 0,
                flash_until: None,
            }
        });
        start_hook_server(hook_tx);
        this.update(cx, |n, _| n.sync_badge());
        cx.set_global(GlobalNotifier(this.clone()));
        this
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalNotifier>().0.clone()
    }

    pub fn try_global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<GlobalNotifier>().map(|g| g.0.clone())
    }

    pub fn unread_count(&self) -> usize {
        self.book.unread_count()
    }

    // ---------- Sources ----------

    fn on_hook_line(&mut self, line: &str, cx: &mut Context<Self>) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            log::warn!(target: "notify", "hook line is not JSON, skipped");
            return;
        };
        if let Some((sid, sig)) = classify_hook_event(&v) {
            self.handle(&sid, sig, Source::Hook, false, cx);
        }
    }

    /// The session list changed: diff the running status to produce wait / leave wait / turn finished
    fn on_sessions_changed(&mut self, cx: &mut Context<Self>) {
        let (loaded, now) = {
            let s = self.state.read(cx);
            let now: HashMap<String, RunStatus> = s
                .sessions
                .iter()
                .filter(|m| m.running && !m.status.is_empty())
                .map(|m| (m.session_id.clone(), RunStatus::new(&m.status, &m.waiting_for)))
                .collect();
            (s.loaded, now)
        };
        if !loaded {
            return;
        }
        let quiet = !self.status_baseline;
        let ids: HashSet<String> = self.status_prev.keys().chain(now.keys()).cloned().collect();
        let prev = std::mem::take(&mut self.status_prev);
        for sid in ids {
            if let Some(sig) = classify_status_change(prev.get(&sid), now.get(&sid)) {
                self.handle(&sid, sig, Source::Status, quiet, cx);
            }
        }
        self.status_prev = now;
        self.status_baseline = true;
    }

    fn on_sys_event(&mut self, ev: SysEvent, cx: &mut Context<Self>) {
        match ev {
            SysEvent::Clicked(sid) => {
                // Banner clicked: jump there + mark read (#215 problem 8: in the Tauri version the click did nothing)
                cx.activate(true);
                self.navigate(&sid, cx);
            }
            SysEvent::Permission(p) => {
                self.permission = p;
                // The permission dialog was just dismissed: if granted, send the pending banner; if refused, drop it
                if let Some(b) = self.pending_banner.take() {
                    if p == Permission::Granted {
                        self.post_banner(&b, cx);
                    }
                }
                cx.notify();
            }
        }
    }

    fn handle(&mut self, sid: &str, sig: Signal, source: Source, quiet: bool, cx: &mut Context<Self>) {
        match source {
            Source::Hook => self.arbiter.note_hook(sid, &sig),
            Source::Status if !self.arbiter.allow_status(sid, &sig) => return,
            Source::Status => {}
        }
        let e = match sig {
            Signal::Notify { kind, message } => {
                let on_screen = is_on_screen(&self.state.read(cx).workspace.state, self.window_active, sid);
                let has_body = kind != Kind::TurnComplete || !message.is_empty();
                let prefs = self.state.read(cx).prefs.notify.clone();
                let d = deliver(kind, on_screen, has_body, quiet, &prefs);
                self.book.notify(sid, kind, &message, now_ms(), d)
            }
            Signal::Resolved => self.book.resolve(sid),
            Signal::Clear => self.book.clear_session(sid),
        };
        self.apply(e, cx);
    }

    // ---------- Effects ----------

    fn apply(&mut self, e: Effects, cx: &mut Context<Self>) {
        if e.flash {
            self.flash_window(cx);
        }
        if let Some(b) = &e.banner {
            self.post_banner(b, cx);
        }
        self.system.withdraw(&e.withdraw);
        if e.changed {
            self.clamp_selection();
            let saved = self.book.to_saved();
            self.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.notifications = saved));
            self.sync_badge();
            cx.notify();
        }
    }

    fn sync_badge(&mut self) {
        let n = self.book.unread_count();
        if self.last_badge != Some(n) {
            self.last_badge = Some(n);
            set_dock_badge(n);
        }
    }

    /// Light up the window border (checklist A "window flash reminder", App.css `.app-notify-flash`)
    pub fn flash_window(&mut self, cx: &mut Context<Self>) {
        self.flash_seq += 1;
        self.flash_until = Some(Instant::now() + Duration::from_millis(FLASH_MS));
        cx.notify();
        let seq = self.flash_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(FLASH_MS + 50)).await;
            let _ = this.update(cx, |n, cx| {
                if n.flash_seq == seq {
                    n.flash_until = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Banner text: title "Claude <kind label>" (checklist G); with no original words the body is "session name — project name" (checklist G),
    /// with original words they go in the subtitle and the words become the body (#215, following the reference product). The name is looked up at send time (#8)
    pub fn banner_text(&self, b: &Banner, cx: &App) -> (String, String, String) {
        let title = format!("Claude {}", b.kind.label());
        let (name, project) = self.names(&b.session_id, cx);
        let who = if project.is_empty() { name } else { format!("{name} — {project}") };
        if b.message.is_empty() {
            (title, String::new(), who)
        } else {
            (title, who, b.message.clone())
        }
    }

    fn post_banner(&mut self, b: &Banner, cx: &App) {
        let (title, subtitle, body) = self.banner_text(b, cx);
        match deliver::plan_post(self.permission) {
            deliver::PostPlan::Now => self.system.post(&b.session_id, &title, &subtitle, &body, b.sound, b.kind == Kind::TurnComplete),
            deliver::PostPlan::AskThenPost => {
                // One is already waiting for the permission dialog: just replace it with the newest, do not prompt again
                if self.pending_banner.replace(b.clone()).is_none() {
                    self.system.request_permission();
                }
            }
            deliver::PostPlan::Skip => log::info!(target: "notify", "no app identity or permission denied, banner not sent (title / body may contain conversation text, not logged)"),
        }
    }

    /// Session name + project name, looked up on demand (#8). If the session is not in the list: the name is the first 8 chars of the id and the project name is empty (same fallback as the Tauri version)
    pub fn names(&self, sid: &str, cx: &App) -> (String, String) {
        match self.state.read(cx).session(sid) {
            Some(m) => (
                crate::sidebar::groups::session_title(&m.display_name, &m.first_user_msg, &m.short_id),
                crate::sidebar::groups::project_name(&m.git_root, &m.cwd),
            ),
            None => (sid.chars().take(8).collect(), String::new()),
        }
    }

    // ---------- Mark read / jump ----------

    /// Mark the session in front of the user as read when the window is focused (tab switch / window back to front, #215 problem 6)
    fn read_what_is_on_screen(&mut self, cx: &mut Context<Self>) {
        let sid = on_screen_session(&self.state.read(cx).workspace.state, self.window_active).map(String::from);
        if let Some(sid) = sid {
            let e = self.book.mark_read(&sid);
            self.apply(e, cx);
        }
    }

    /// The window focus changed (called by the observer that `attach_window` installs)
    pub fn set_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.window_active == active {
            return;
        }
        self.window_active = active;
        if active {
            self.read_what_is_on_screen(cx);
        }
    }

    /// For package A: the user typed in this terminal = they saw it (#215)
    pub fn mark_session_read(&mut self, sid: &str, cx: &mut Context<Self>) {
        let e = self.book.mark_read(sid);
        self.apply(e, cx);
    }

    pub fn mark_all_read(&mut self, cx: &mut Context<Self>) {
        let e = self.book.mark_all_read();
        self.apply(e, cx);
    }

    pub fn remove(&mut self, sid: &str, cx: &mut Context<Self>) {
        let e = self.book.remove(sid);
        self.apply(e, cx);
    }

    pub fn clear_all(&mut self, cx: &mut Context<Self>) {
        let e = self.book.clear_all();
        self.apply(e, cx);
    }

    /// Jump to this session (checklist G "jump"): mark read; if it is already in a tab -> switch there and flash the marker, leave the sidebar alone;
    /// if it is in no tab -> locate in the sidebar. Locate only, do not open the session
    pub fn navigate(&mut self, sid: &str, cx: &mut Context<Self>) {
        let e = self.book.mark_read(sid);
        self.apply(e, cx);
        let found = {
            let ws = &self.state.read(cx).workspace.state;
            collect_containers(&ws.root)
                .into_iter()
                .find_map(|c| c.tabs.iter().find(|t| t.session_id.as_deref() == Some(sid)).map(|t| (c.id.clone(), t.id.clone())))
        };
        match found {
            Some((cid, tid)) => {
                self.state.update(cx, |s, cx| {
                    s.workspace.tab_click(&cid, &tid);
                    s.workspace_changed(cx);
                });
                cx.emit(NotifyEvent::FlashPane { container_id: cid });
            }
            None => {
                if self.state.read(cx).session(sid).is_none() {
                    // #215 problem 7: the Tauri version failed silently here. The session may be archived / the list not loaded yet
                    log::info!(target: "notify", "jump: session {sid} is not in the list (archived or not loaded yet)");
                }
                cx.emit(NotifyEvent::RevealSession { session_id: sid.to_string() });
            }
        }
    }

    // ---------- Permission (for package D's settings panel) ----------

    pub fn request_permission(&self) {
        self.system.request_permission();
    }

    pub fn refresh_permission(&self) {
        self.system.refresh_permission();
    }

    /// Settings panel "send test notification": governed by the master switch (#215 problem 13). Returns whether it was actually handed to the system
    pub fn send_test(&self, cx: &App) -> bool {
        if !self.state.read(cx).prefs.notify.system || !self.system.available() {
            return false;
        }
        self.system.post("makit-selftest", &tr!("notify.selftest.title"), "", &tr!("notify.selftest.body"), false, false);
        true
    }

    // ---------- Drawer ----------

    /// On open, highlight the first unread by default; when all are read, highlight the first row (checklist G)
    fn initial_selection(&self) -> Option<usize> {
        if self.book.records.is_empty() {
            return None;
        }
        Some(self.book.records.iter().position(|r| !r.read).unwrap_or(0))
    }

    fn clamp_selection(&mut self) {
        let n = self.book.records.len();
        self.selected = if n == 0 { None } else { Some(self.selected.unwrap_or(0).min(n - 1)) };
    }

    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.close(window, cx);
        } else {
            self.open(window, cx);
        }
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            return;
        }
        self.open = true;
        self.selected = self.initial_selection();
        // Remember the previous focus (usually the terminal) and restore it on close (the Tauri version's useRestoreFocusOnClose)
        self.restore_focus = window.focused(cx).filter(|f| *f != self.focus);
        self.focus.focus(window);
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        if let Some(f) = self.restore_focus.take() {
            f.focus(window);
        }
        cx.notify();
    }

    /// Up / down move, wrapping around
    pub fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.book.records.len() as isize;
        if n == 0 {
            return;
        }
        let cur = self.selected.map(|i| i as isize).unwrap_or(if delta > 0 { -1 } else { 0 });
        let i = (cur + delta).rem_euclid(n) as usize;
        self.selected = Some(i);
        self.scroll.scroll_to_item(i);
        cx.notify();
    }

    /// Enter / click a row: mark read, jump, close the drawer
    pub fn activate_row(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sid) = self.book.records.get(idx).map(|r| r.session_id.clone()) else { return };
        self.close(window, cx);
        self.navigate(&sid, cx);
    }
}

/// Hook server. **When both versions are open, whichever starts later gets the hook** (decided 2026-09-27, same as the current behavior):
/// `makit_core::hook::start` removes the old `~/.claude/makit/hook.sock` before binding, so the later starter gets the new socket,
/// while the earlier starter stays attached to the unlinked old inode and never receives a connection again (no error) — only the status file is left as its fallback
/// (waits still notify, but it cannot tell the original words of approval / answer and never receives Stop).
///
/// Not started when `MAKIT_NATIVE_NO_HOOK=1` (for test instances that must not steal the hook; under a fake HOME the socket is in the fake directory anyway and steals nothing).
fn start_hook_server(tx: futures::channel::mpsc::UnboundedSender<String>) {
    if std::env::var_os("MAKIT_NATIVE_NO_HOOK").is_some() {
        log::info!(target: "notify", "MAKIT_NATIVE_NO_HOOK: hook server not started, relying on state files only");
        return;
    }
    if let Some(p) = makit_core::hook::socket_path() {
        log::info!(target: "notify", "hook server: {} (the instance started last receives the hook)", p.display());
    }
    makit_core::hook::start(move |line| {
        // the status line helper's reports share this socket (#340); they are kept by the store and are not notifications
        if makit_core::statusline_store::ingest(&line) {
            return;
        }
        let _ = tx.unbounded_send(line);
    });
}
