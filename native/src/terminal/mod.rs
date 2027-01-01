//! Terminal: alacritty_terminal does the PTY + VT parsing, GPUI draws the grid (#221 prototype -> #226 parity with the Tauri version).
//!
//! Structure follows Zed's `crates/terminal` + `crates/terminal_view` (69e2130, the commit matching gpui 0.2.2):
//! - The PTY and parsing run on alacritty's EventLoop thread; parse results are written into `Term` (guarded by a FairMutex).
//!   It parses as much as it reads: when parsing falls behind it stops reading from the PTY, and once the kernel buffer is full a program like `yes` blocks on write --
//!   natural backpressure (the thing the Tauri version had to add specially in #229); memory depends only on the scrollback line count.
//! - It sends events (new content, title, replies to write back to the PTY, ...) to the GPUI side through `Listener`;
//!   on a Wakeup the GPUI side only calls `notify`; on the next frame's prepaint it locks the Term and flattens the visible area into
//!   background blocks + text runs, which paint draws. However fast the output, a frame is painted only once.
//!
//! Submodules: `element` (painting + mouse hooks), `input` (keyboard / IME / mouse / wheel), `search` (⌘F),
//! pure logic (all tested): `size` `links` `wheel` `scrollbar` `contrast` `osc` `pty` `drop_paths` `zoom` `keys` `palette` `segment`.
//!
//! Public interface (for the workspace / overlay packages):
//! - `TerminalView::new(spec, ...)`; events `TerminalEvent` (title / exit), `TerminalSpawnEvent` (cwd correction / cwd-missing),
//!   `SearchResults` (⌘F count)
//! - `shutdown()` (close a tab, kill everything), `retry_spawn(cwd)` (retry after the recovery dialog confirms), `notice(text)` (write a notice on screen)
//! - `fit_now()` (rows and columns settle immediately after a tab switch / maximize), `flush_resize()` (on releasing the split divider)
//! - `insert_text(text)` / `insert_paths(paths)` (paste semantics: bracketed paste depends on the program's mode)
//! - `selection_text()`、`search_*`、`cwd()`

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event as AlacEvent, EventListener, Notify, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle, Processor, Rgb};
use futures::channel::mpsc::{unbounded, UnboundedSender};
use futures::StreamExt;
use gpui::{
    actions, div, prelude::*, px, App, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, MouseButton,
    Pixels, Window,
};

pub mod active_region;
mod element;
pub(crate) use element::text_font;
mod input;
mod search;

pub mod contrast;
pub mod drop_paths;
pub mod exit_notice;
mod burst;
pub mod fonts;
pub mod grid;
pub mod keys;
pub mod links;
pub mod osc;
pub mod palette;
pub mod pty;
pub mod pty_trace;
pub mod screen;
pub mod scrollbar;
pub mod segment;
pub mod size;
pub mod starting;
pub mod wheel;
pub mod zoom;

#[cfg(test)]
#[cfg(unix)]
mod flood_test;

use burst::Burst;
use element::TerminalElement;
use links::ExistCache;
use palette::TermColors;
use scrollbar::Activity;
use search::SearchState;
use size::{clamp_size, fallback_size, is_visible_area, plan_resize, propose_geometry, ColsFollower, Follow, PtyLedger, Size, COLS_FOLLOW_MS};

use crate::actions::terminal as act;
use crate::perf;
use crate::theme::ActiveTheme;

actions!(terminal, [Copy, Paste, ScrollPageUp, ScrollPageDown]);

/// Monospace font stack, same as the TS version's `fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace, ..."`:
/// ui-monospace is SF Mono on macOS; the first one that loads, in order, is used
pub use fonts::FONT_STACK;
/// Space between the terminal content and the pane edge: 2px on every side (the usual native-terminal default).
/// It used to be the Tauri version's `.xterm-inner` 6 / 10 / 16 / 10 left over from the WebView days.
/// An inset rather than padding: padding would be counted into the size, so the row count overflows and
/// selection coordinates shift.
pub const INSET_TOP: f32 = 2.0;
pub const INSET_RIGHT: f32 = 2.0;
pub const INSET_BOTTOM: f32 = 2.0;
pub const INSET_LEFT: f32 = 2.0;
/// Cursor blink interval (the 600ms of xterm's CursorBlinkStateManager)
pub const CURSOR_BLINK_MS: u64 = 600;
/// Text of every row on screen (scrollback excluded), trailing whitespace removed; placeholder cells of wide characters are skipped (used to detect the active region)
fn screen_lines(term: &Term<Listener>, rows: usize, cols: usize) -> Vec<String> {
    use alacritty_terminal::term::cell::Flags;
    let grid = term.grid();
    (0..rows)
        .map(|r| {
            let row = &grid[alacritty_terminal::index::Line(r as i32)];
            let mut s = String::with_capacity(cols);
            for c in 0..cols {
                let cell = &row[alacritty_terminal::index::Column(c)];
                if !cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    s.push(cell.c);
                }
            }
            s.truncate(s.trim_end().len());
            s
        })
        .collect()
}

/// How often search results are recomputed at most during heavy output
const SEARCH_REFRESH_MS: u64 = 250;

#[derive(Clone)]
pub struct Listener(UnboundedSender<AlacEvent>);

impl EventListener for Listener {
    fn send_event(&self, event: AlacEvent) {
        let _ = self.0.unbounded_send(event);
    }
}

/// The size interface alacritty needs
#[derive(Clone, Copy)]
struct TermSize {
    cols: usize,
    rows: usize,
}

impl Dimensions for TermSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Events a terminal tab sends outward
pub enum TerminalEvent {
    TitleChanged,
    Exited,
    /// Enter pressed after the process exited: the workspace runs the tab again (#287)
    ResumeRequested,
}

/// Start-up events (a separate event type, so `TerminalEvent` stays untouched and the workspace's match need not change)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSpawnEvent {
    /// The resume tab was moved to start in the session's original directory (#190): the workspace rewrites the persisted tab cwd accordingly
    CwdCorrected(String),
    /// The resume tab's directory is gone, start refused (#173): handed to the recovery dialog (no red text); call `retry_spawn` after confirmation
    CwdMissing(String),
}

/// ⌘F result changed (for the search bar's "3/17"; the text is built with `zoom::format_search_count`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchResults {
    /// 0-based; -1 when over the highlight limit (1000)
    pub index: i64,
    pub count: usize,
}

/// The user typed / pasted in this terminal (for the notification package E: = saw this session; on integration forward to `Notifier::mark_session_read(session_id)`).
/// Continuous typing emits this only once more than 1 second after the previous emission
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserInput {
    pub session_id: Option<String>,
}

impl EventEmitter<UserInput> for TerminalView {}
impl EventEmitter<TerminalEvent> for TerminalView {}
impl EventEmitter<TerminalSpawnEvent> for TerminalView {}
impl EventEmitter<SearchResults> for TerminalView {}

/// How to start
#[derive(Clone)]
pub struct SpawnSpec {
    /// Tab id, injected into the child process as the environment variable `MAKIT_PTY_ID` (run-state binding and killing escaped processes on tab close both rely on it)
    pub pty_id: Option<String>,
    pub cwd: Option<String>,
    /// Command typed into the shell like keystrokes after start (same as the WebView version's initCommand: `clear && claude -r <id>`)
    pub init_command: Option<String>,
    pub session_id: Option<String>,
    /// Tab kind in perf.log: resume / new / shell. A resume tab refuses to start when its directory is missing (the cwd gate)
    pub kind: &'static str,
    /// Which click triggered this terminal (the open-terminal timeline is measured from here)
    pub clicked_at: Instant,
}

struct PtyHandle {
    notifier: Notifier,
    pid: u32,
}

/// The link under ⌘-hover (underlined with a hand cursor; ⌘+click opens it)
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HoverLink {
    /// (row, start column, end column inclusive) in the viewport
    pub segments: Vec<(usize, usize, usize)>,
    pub target: LinkTarget,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LinkTarget {
    Url(String),
    /// Already resolved against the cwd, with `:line:col` stripped
    Path(String),
}

pub struct TerminalView {
    term: Arc<FairMutex<Term<Listener>>>,
    events_tx: UnboundedSender<AlacEvent>,
    // -- Reflowable view (#231 phase 3): draw only the few rows of the active region --
    /// When on, the active region is detected every frame and only those rows are drawn (history is drawn by the reading view from the session file). Off = terminal view, exactly as before
    pub(crate) active_only: bool,
    /// Height used for layout (in active-region mode the element is only a few rows tall, but the PTY must be sized for the whole pane, otherwise claude lays out its menu in a few rows and the options get cut off)
    pub(crate) layout_h_override: Option<f32>,
    active_tracker: active_region::Tracker,
    /// For the self-check export: which rows were actually drawn last frame
    pub(crate) dbg_drawn: String,
    /// How this frame is drawn (always Whole when `active_only` is off)
    pub(crate) active_show: active_region::Show,
    pty: Option<PtyHandle>,
    spec: SpawnSpec,
    /// The cwd gate: `Some(false)` for a resume tab; `Some(true)` for the retry after the recovery dialog confirms; `None` otherwise (fall back)
    allow_fallback: Option<bool>,
    /// Start refused / failed: wait for `retry_spawn`; layout no longer spawns automatically
    spawn_blocked: bool,
    /// Current directory reported via OSC 7 (written by the PTY read thread, read by link resolution)
    cwd: Arc<Mutex<String>>,
    focus: FocusHandle,
    pub title: String,
    pub exited: bool,
    shut_down: bool,
    // -- Geometry (#156 / #203) --
    font_size: f32,
    cell_w: Pixels,
    line_h: Pixels,
    /// Current size of the terminal grid (must agree with the PTY ledger)
    size: Size,
    /// The size layout measured as wanted (the column count may still be throttled and lagging behind)
    desired: Size,
    ledger: PtyLedger,
    follower: ColsFollower,
    follow_timer: bool,
    cols_due: bool,
    /// Make the next layout apply rows and columns immediately (tab switch, font size, maximize, divider release)
    immediate: bool,
    last_layout: Option<Instant>,
    /// The area measured by the last layout (debug export: check that "area / cell width" agrees with the grid / PTY column counts)
    laid_out: (f32, f32),
    // -- Input --
    /// Keystrokes typed before the PTY is ready, written in order once it is (a retry reuses the same buffer)
    pending_input: Vec<u8>,
    marked_text: Option<String>,
    // -- Scrolling --
    precise_pending: f32,
    discrete_pending: f32,
    scroll_activity: Activity,
    gutter_hover: bool,
    /// While dragging the slider: the pointer's offset inside the slider at press time
    slider_drag: Option<f32>,
    slider_hover: bool,
    last_display_offset: usize,
    // -- Mouse --
    selecting: bool,
    mouse_btn_down: Option<keys::MouseBtn>,
    last_report_cell: Option<(usize, usize)>,
    last_mouse: Option<gpui::Point<Pixels>>,
    // -- Links --
    hover: Option<HoverLink>,
    exist_cache: ExistCache,
    /// The session's latest working directory (read from its file, refreshed every few seconds), a second base for relative paths (#300)
    session_cwd: Option<(f64, Option<String>)>,
    // -- Cursor --
    blink_on: bool,
    blink_epoch: u64,
    // -- Search --
    search: SearchState,
    colors: TermColors,
    epoch: Instant,
    // -- Performance instrumentation --
    created_at: Instant,
    first_output_at: Option<Instant>,
    /// Time of the latest shell output; the start-up command waits until the shell has finished printing its prompt and gone quiet (see `pty::init_command_ready`)
    last_output_at: Option<Instant>,
    /// Start-up command not yet written to the shell; while it is set, typed input queues in `pending_input`, behind it
    init_pending: Option<Vec<u8>>,
    spawned_at: Option<Instant>,
    first_paint_logged: bool,
    burst: Option<Burst>,
    last_dump: Option<Instant>,
    last_user_input: Option<Instant>,
}

impl TerminalView {
    pub fn new(spec: SpawnSpec, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let created_at = Instant::now();
        let (tx, mut rx) = unbounded();
        let size = Size { cols: 80, rows: 24 };
        let config = Config {
            scrolling_history: size::SCROLLBACK,
            // Word separators for double-click selection follow the reference terminal (#214)
            semantic_escape_chars: links::WORD_SEPARATORS.to_string(),
            // xterm `cursorBlink: true`
            default_cursor_style: CursorStyle { shape: CursorShape::Block, blinking: true },
            ..Config::default()
        };
        let term_size = TermSize { cols: size.cols as usize, rows: size.rows as usize };
        let term = Arc::new(FairMutex::new(Term::new(config, &term_size, Listener(tx.clone()))));

        // Event pump: handle a batch of events together, notifying only once per batch
        cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(ev) = rx.try_recv() {
                    batch.push(ev);
                }
                let alive = this.update(cx, |view, cx| {
                    for ev in batch {
                        view.handle_event(ev, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        // On app quit, kill the process tree synchronously (window close and ⌘Q both come through here); background threads get cut off when the process exits, so this blocks. The escaped-process sweep is batched elsewhere (see `kill_blocking`)
        cx.on_app_quit(|this, _| {
            this.kill_blocking();
            async {}
        })
        .detach();

        // Redraw once when the 「starting…」 hint becomes due; if output came first, that redraw changes nothing
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(starting::DELAY).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();

        let _ = window;
        let allow_fallback = if spec.kind == "resume" { Some(false) } else { None };
        let initial_cwd = spec.cwd.clone().unwrap_or_default();
        Self {
            term,
            events_tx: tx,
            // The settings-page switch is wired up in 3.6; during development / self-check it is turned on with an environment variable (#231)
            active_only: std::env::var_os("MAKIT_NATIVE_ACTIVE_ONLY").is_some(),
            layout_h_override: None,
            active_tracker: active_region::Tracker::default(),
            dbg_drawn: String::new(),
            active_show: active_region::Show::Whole,
            pty: None,
            spec,
            allow_fallback,
            spawn_blocked: false,
            cwd: Arc::new(Mutex::new(initial_cwd)),
            // Do not grab focus here: restoring a layout creates several terminals at once, and the workspace view gives focus to the current tab
            focus: cx.focus_handle(),
            title: String::new(),
            exited: false,
            shut_down: false,
            font_size: zoom::DEFAULT_FONT_SIZE,
            cell_w: px(7.5),
            line_h: px(16.0),
            size,
            desired: size,
            ledger: PtyLedger::default(),
            follower: ColsFollower::new(COLS_FOLLOW_MS),
            follow_timer: false,
            cols_due: false,
            immediate: true,
            last_layout: None,
            laid_out: (0.0, 0.0),
            pending_input: Vec::new(),
            marked_text: None,
            precise_pending: 0.0,
            discrete_pending: 0.0,
            scroll_activity: Activity::default(),
            gutter_hover: false,
            slider_drag: None,
            slider_hover: false,
            last_display_offset: 0,
            selecting: false,
            mouse_btn_down: None,
            last_report_cell: None,
            last_mouse: None,
            hover: None,
            exist_cache: ExistCache::default(),
            session_cwd: None,
            blink_on: true,
            blink_epoch: 0,
            search: SearchState::default(),
            colors: TermColors::default(),
            epoch: Instant::now(),
            created_at,
            first_output_at: None,
            last_output_at: None,
            init_pending: None,
            spawned_at: None,
            first_paint_logged: false,
            burst: None,
            last_dump: None,
            last_user_input: None,
        }
    }

    fn now_ms(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64() * 1000.0
    }

    // ───────────────────────── Start / shut down ─────────────────────────

    /// Spawn only after the first layout has measured the real size (never before the container has a size, same as the Tauri version):
    /// cwd correction -> cwd gate -> fallback -> start the shell (with the OSC 7 scan) -> record the spawn size in the ledger -> if there is an initCommand, queue it (typed once the shell is quiet; keystrokes typed meanwhile wait behind it), otherwise write out the pending input
    fn spawn(&mut self, size: Size, cx: &mut Context<Self>) {
        if self.pty.is_some() || self.spawn_blocked || self.shut_down {
            return;
        }
        let init = self.spec.init_command.clone();
        let requested = self.spec.cwd.clone().unwrap_or_default();
        let plan = match pty::plan_spawn(init.as_deref(), &requested, self.allow_fallback) {
            Ok(p) => p,
            Err(e) => {
                self.spawn_blocked = true;
                if let Some(dir) = e.strip_prefix("cwd-missing:") {
                    log::warn!(target: "pty", "start directory does not exist: {dir}");
                    cx.emit(TerminalSpawnEvent::CwdMissing(dir.to_string()));
                } else {
                    log::error!(target: "pty", "PTY failed to start (planning): {e}");
                    self.write_local(&format!("\x1b[31m{}\x1b[0m\r\n", crate::ts!("terminal.spawn_failed", e = e)));
                }
                return;
            }
        };
        if let Some(c) = &plan.corrected {
            self.spec.cwd = Some(c.clone());
            cx.emit(TerminalSpawnEvent::CwdCorrected(c.clone()));
        }
        if let Some(from) = &plan.fell_back_from {
            self.write_local(&pty::fallback_notice(from, &plan.cwd));
        }
        if let Ok(mut c) = self.cwd.lock() {
            *c = plan.cwd.clone();
        }
        let shell = pty::user_shell();
        let env = pty::build_env(self.spec.pty_id.as_deref(), init.as_deref(), &shell, pty::home_dir().as_deref());
        let options = tty::Options {
            // login shell: reads .zprofile to get the full PATH (brew / cargo / nvm)
            shell: Some(tty::Shell::new(shell, pty::shell_args())),
            working_directory: Some(PathBuf::from(&plan.cwd)),
            drain_on_exit: true,
            env,
            #[cfg(windows)]
            escape_args: false,
        };
        let ws = self.window_size_for(size);
        let result = tty::new(&options, ws, 0).and_then(|p| pty::ScanningPty::new(p, self.cwd.clone())).and_then(|p| {
            let pid = p.child_pid();
            EventLoop::new(self.term.clone(), Listener(self.events_tx.clone()), p, true, false).map(|el| (el, pid))
        });
        match result {
            Ok((event_loop, pid)) => {
                let notifier = Notifier(event_loop.channel());
                let _io_thread = event_loop.spawn();
                self.ledger.spawned(size);
                let init_cmd = init.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(|c| format!("{c}\r").into_bytes());
                if init_cmd.is_none() {
                    let pending = std::mem::take(&mut self.pending_input);
                    if !pending.is_empty() {
                        notifier.notify(pending);
                    }
                }
                self.pty = Some(PtyHandle { notifier, pid });
                if init_cmd.is_some() {
                    // typed only once the shell is ready, or its first characters are swallowed (see `pty::init_command_ready`)
                    self.init_pending = init_cmd;
                    self.spawned_at = Some(Instant::now());
                    self.start_init_waiter(cx);
                }
                self.start_blink(cx);
                if std::env::var_os("MAKIT_TERM_FLOOD").is_some() {
                    self.start_flood_probe(cx);
                }
            }
            Err(e) => {
                self.spawn_blocked = true;
                log::error!(target: "pty", "PTY failed to start: {e}");
                self.write_local(&format!("\x1b[31m{}\x1b[0m\r\n", crate::ts!("terminal.spawn_failed", e = e)));
            }
        }
    }

    /// Retry after the recovery dialog confirms (the user has just confirmed this directory, so fallback is allowed). Reuses the same pending input and terminal
    pub fn retry_spawn(&mut self, cwd: Option<String>, cx: &mut Context<Self>) {
        if self.pty.is_some() || self.shut_down {
            return;
        }
        if let Some(c) = cwd {
            self.spec.cwd = Some(c);
        }
        self.allow_fallback = Some(true);
        self.spawn_blocked = false;
        self.immediate = true;
        cx.notify();
    }

    /// Write a notice line on screen (bypassing the PTY), e.g. after "start refused, dialog dismissed", so a dead pane with no clue is not left behind.
    /// Written verbatim (same as Tauri `terminalManager.notice` = `xterm.writeln`), with no extra color wrapper -- the caller decides
    /// which color to use and whether to split it into segments (see `pty::cwd_missing_notice`)
    pub fn notice(&mut self, text: &str, cx: &mut Context<Self>) {
        self.write_local(&format!("{text}\r\n"));
        cx.notify();
    }

    /// Feed straight to the parser (yellow text / red text / notices), bypassing the PTY, so the shell never runs it as a command
    fn write_local(&mut self, s: &str) {
        let mut term = self.term.lock();
        let mut p: Processor = Processor::new();
        p.advance(&mut *term, s.as_bytes());
    }

    /// Close the tab and kill everything (parity checklist invariant 21). SIGHUP + SIGKILL to the process group, SIGKILL to each descendant, then sweep for escaped processes by `MAKIT_PTY_ID`
    /// with `ps -xEww` (core's `kill_pty_by_pid`). ps / pgrep take tens of milliseconds, so this runs on a background thread to keep the UI smooth;
    /// on app quit `kill_blocking` is used instead.
    pub fn shutdown(&mut self) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        if let Some(p) = self.pty.take() {
            let _ = p.notifier.0.send(Msg::Shutdown);
            let id = self.spec.pty_id.clone().unwrap_or_default();
            let pid = p.pid;
            std::thread::spawn(move || makit_core::process::kill_pty_by_pid(pid, &id));
        }
    }

    /// App quit: kill the process tree only (pgrep, a few ms). The `ps -xEww` sweep for escaped processes scans the
    /// whole process table, so it is done once for all tabs by `WorkspaceView::shutdown_all`, not once per tab:
    /// with ten tabs the per-tab scan made quitting take ~15 s and the in-place updater look like it never restarted.
    fn kill_blocking(&mut self) {
        let _ = self.shutdown_for_quit();
    }

    /// Kills the tree now and returns the pty id so the caller can batch the escaped-process sweep
    pub fn shutdown_for_quit(&mut self) -> Option<String> {
        self.shut_down = true;
        if let Some(p) = self.pty.take() {
            let _ = p.notifier.0.send(Msg::Shutdown);
            makit_core::process::kill_tree(p.pid);
        }
        self.spec.pty_id.clone().filter(|id| !id.is_empty())
    }

    /// Child process pid (for tests / forensics)
    pub fn child_pid(&self) -> Option<u32> {
        self.pty.as_ref().map(|p| p.pid)
    }

    /// The shell is alive and has no child process left, so whatever ran in this tab (a tool) has exited (#338).
    pub fn shell_idle(&self) -> bool {
        self.child_pid().is_some_and(|pid| !makit_core::process::has_child_process(pid))
    }

    /// The current directory tracked via OSC 7
    pub fn cwd(&self) -> String {
        self.cwd.lock().map(|c| c.clone()).unwrap_or_default()
    }

    // ───────────────────────── Events ─────────────────────────

    fn handle_event(&mut self, ev: AlacEvent, cx: &mut Context<Self>) {
        match ev {
            AlacEvent::Wakeup => {
                let now = Instant::now();
                if self.first_output_at.is_none() {
                    self.first_output_at = Some(now);
                }
                self.last_output_at = Some(now);
                self.track_burst(now, cx);
                if self.search.active() {
                    self.search_schedule_refresh(cx);
                }
                cx.notify();
            }
            AlacEvent::Title(t) => {
                self.title = t;
                cx.emit(TerminalEvent::TitleChanged);
                cx.notify();
            }
            AlacEvent::ResetTitle => {
                self.title.clear();
                cx.emit(TerminalEvent::TitleChanged);
                cx.notify();
            }
            AlacEvent::PtyWrite(s) => self.write_pty(s.into_bytes()),
            AlacEvent::ColorRequest(index, format) => {
                let c = self.colors_for_request(index);
                let rgb = Rgb { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8 };
                let reply = format(rgb);
                self.write_pty(reply.into_bytes());
            }
            AlacEvent::TextAreaSizeRequest(format) => {
                let ws = self.window_size_for(self.size);
                self.write_pty(format(ws).into_bytes());
            }
            AlacEvent::ClipboardStore(_, text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            AlacEvent::ClipboardLoad(_, format) => {
                let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
                self.write_pty(format(&text).into_bytes());
            }
            AlacEvent::ChildExit(_) | AlacEvent::Exit => {
                if !self.exited {
                    self.exited = true;
                    // A dim line saying the process ended; with the exit code / signal when we have one (#288)
                    let status = if let AlacEvent::ChildExit(s) = ev { Some(s) } else { None };
                    self.write_local(&format!("\r\n\x1b[2m{}\x1b[0m\r\n", exit_notice::exit_notice(status)));
                    self.write_local(&format!("\x1b[2m{}\x1b[0m\r\n", crate::ts!("terminal.press_enter_to_resume")));
                    cx.emit(TerminalEvent::Exited);
                    cx.notify();
                }
            }
            AlacEvent::Bell | AlacEvent::MouseCursorDirty | AlacEvent::CursorBlinkingChange => {}
        }
    }

    fn colors_for_request(&self, index: usize) -> u32 {
        let overrides = self.term.lock().colors()[index];
        if let Some(c) = overrides {
            return ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32;
        }
        match index {
            0..=255 => self.colors.indexed(index as u8),
            256 => self.colors.fg,
            257 => self.colors.bg,
            258 => self.colors.cursor,
            _ => self.colors.fg,
        }
    }

    fn track_burst(&mut self, now: Instant, cx: &mut Context<Self>) {
        match &mut self.burst {
            Some(b) if b.continues_at(now) => b.wakeup(now),
            _ => {
                self.flush_burst();
                self.burst = Some(Burst::new(now));
                // Poll every 600ms; once output has been idle for 500ms, write this burst out
                cx.spawn(async move |this, cx| loop {
                    cx.background_executor().timer(Duration::from_millis(600)).await;
                    let done = this
                        .update(cx, |v, _| {
                            let idle = v.burst.as_ref().map(|b| b.last_wakeup.elapsed().as_millis() >= 500).unwrap_or(true);
                            if idle {
                                v.flush_burst();
                            }
                            idle
                        })
                        .unwrap_or(true);
                    if done {
                        break;
                    }
                })
                .detach();
            }
        }
    }

    fn flush_burst(&mut self) {
        let Some(b) = self.burst.take() else { return };
        let ms = b.span_ms();
        // Record only substantial bursts of output, not typing a single letter
        if ms < 200.0 {
            return;
        }
        perf::record(serde_json::json!({
            "kind": "terminal-burst",
            "app": "gpui",
            "ms": ms.round(),
            "frames": b.frames,
            "fps": ((b.frames as f64) / (ms / 1000.0) * 10.0).round() / 10.0,
            "max_frame_ms": (b.max_frame_ms * 10.0).round() / 10.0,
            // output arrived -> frame painted (#354); max_frame_ms above mostly reflects how often the program writes
            "max_latency_ms": (b.max_latency_ms * 10.0).round() / 10.0,
            "wakeups": b.wakeups,
        }));
    }

    // ───────────────────────── Size (#156 / #203) ─────────────────────────

    fn window_size_for(&self, s: Size) -> WindowSize {
        WindowSize {
            num_lines: s.rows,
            num_cols: s.cols,
            cell_width: f32::from(self.cell_w) as u16,
            cell_height: f32::from(self.line_h) as u16,
        }
    }

    /// Called once per frame in prepaint (= at most one resize per frame). Does nothing when the measured area is too small (invisible / an ancestor is hidden)
    fn layout(&mut self, width: f32, height: f32, cell_w: Pixels, line_h: Pixels, cx: &mut Context<Self>) {
        let height = self.layout_h_override.unwrap_or(height);
        if !is_visible_area(width, height) {
            return;
        }
        self.laid_out = (width, height);
        let now = Instant::now();
        // Painted again after a gap (switched back to the tab, just became visible): rows and columns settle immediately this time
        let long_gap = self.last_layout.map(|t| now.duration_since(t).as_millis() > 100).unwrap_or(true);
        self.last_layout = Some(now);
        let metrics_changed = cell_w != self.cell_w || line_h != self.line_h;
        self.cell_w = cell_w;
        self.line_h = line_h;
        // Clamp the lower bound on both sides: the grid and the PTY use the same clamped number (#156)
        let proposed = clamp_size(propose_geometry(width, height, f32::from(cell_w), f32::from(line_h)));
        self.desired = proposed;
        if self.pty.is_none() {
            if proposed != self.size {
                self.apply_size(proposed);
            }
            self.spawn(proposed, cx);
            return;
        }
        let immediate = std::mem::take(&mut self.immediate) || long_gap || metrics_changed;
        if std::mem::take(&mut self.cols_due) {
            self.apply_size(proposed);
            return;
        }
        let buffer_lines = {
            let t = self.term.lock();
            t.grid().history_size() + t.screen_lines()
        };
        let plan = plan_resize(self.size, proposed, buffer_lines, immediate);
        if plan.cols_now {
            self.apply_size(proposed);
            return;
        }
        if plan.rows_now {
            self.apply_size(Size { cols: self.size.cols, rows: proposed.rows });
        }
        if plan.cols_later {
            match self.follower.request(self.now_ms()) {
                Follow::RunNow => self.apply_size(proposed),
                Follow::Scheduled { at } => self.schedule_cols(at, cx),
            }
        }
    }

    fn schedule_cols(&mut self, at: f64, cx: &mut Context<Self>) {
        if self.follow_timer {
            return;
        }
        self.follow_timer = true;
        let delay = (at - self.now_ms()).max(0.0) as u64;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(delay)).await;
            let _ = this.update(cx, |v, cx| {
                v.follow_timer = false;
                let now = v.now_ms();
                if v.follower.fire(now) {
                    v.cols_due = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The only place that changes the grid size + notifies the PTY. The decision and the bookkeeping are one action (`ledger.claim`); the claim is reverted if sending fails
    fn apply_size(&mut self, s: Size) {
        if s != self.size {
            if pty_trace::enabled() {
                pty_trace::log(&format!("resize {}x{}->{}x{}", self.size.cols, self.size.rows, s.cols, s.rows));
            }
            self.term.lock().resize(TermSize { cols: s.cols as usize, rows: s.rows as usize });
            self.size = s;
        }
        let Some(p) = &self.pty else { return };
        let claim = self.ledger.claim(s);
        if claim.send && p.notifier.0.send(Msg::Resize(self.window_size_for(s))).is_err() {
            self.ledger.revert(s, claim.prev);
        }
    }

    /// Fallback spawn for a tab that is not actually painted this frame (e.g. another pane is maximized): otherwise its PTY
    /// would never get a layout(), so a resume tab restored in the background could not start its process, with no state and no notifications (#226).
    /// Does nothing if it has already started / is blocked / is closed; once it is really painted, the next frame corrects it to the real size immediately
    /// (`immediate` is true at construction)
    pub fn spawn_hidden_fallback(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.pty.is_some() || self.spawn_blocked || self.shut_down {
            return;
        }
        let (_, cell_w, line_h) = element::metrics(window, self.font_size);
        let size = fallback_size(f32::from(cell_w), f32::from(line_h));
        self.spawn(size, cx);
    }

    /// After a tab switch / maximize / restore: rows and columns settle immediately on the next frame
    pub fn fit_now(&mut self, cx: &mut Context<Self>) {
        self.immediate = true;
        cx.notify();
    }

    /// On releasing the split divider: the owed column count is applied immediately (#203)
    pub fn flush_resize(&mut self, cx: &mut Context<Self>) {
        if self.follower.flush(self.now_ms()) {
            self.cols_due = true;
        }
        self.immediate = true;
        cx.notify();
    }

    pub fn grid_size(&self) -> Size {
        self.size
    }

    pub fn font_size(&self) -> f32 {
        self.font_size
    }

    /// Font-size zoom: affects only the current pane, not persisted; skipped at the limits; afterwards goes through the same fit path (immediate) to sync the PTY size
    pub fn zoom(&mut self, z: zoom::Zoom, cx: &mut Context<Self>) {
        let next = zoom::next_font_size(self.font_size, z);
        if next == self.font_size {
            return;
        }
        self.font_size = next;
        self.fit_now(cx);
    }

    // ───────────────────────── Writing ─────────────────────────

    /// Write to the PTY; if it is not ready yet, keep the bytes (written all at once after a successful spawn)
    fn write_pty(&mut self, bytes: Vec<u8>) {
        match &self.pty {
            Some(p) if self.init_pending.is_none() => p.notifier.notify(bytes),
            _ => self.pending_input.extend(bytes),
        }
    }

    /// Content written in through the local session API (#299): written straight to the PTY, not counted as the user typing on this machine's keyboard (no `UserInput` is emitted)
    pub fn write_remote(&mut self, bytes: Vec<u8>) {
        self.write_pty(bytes);
    }

    /// Screen snapshot wanted by the local session API (#299): the text and colors of the current screen, see `screen::snapshot`
    pub fn screen_snapshot(&self) -> makit_core::link::Screen {
        screen::snapshot(&self.term.lock())
    }

    /// User input (keyboard / IME / paste / drag-in): emits `UserInput` (throttled to 1 second), then writes as usual
    fn write_user_cx(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.last_user_input.map(|t| now.duration_since(t).as_millis() >= 1000).unwrap_or(true) {
            self.last_user_input = Some(now);
            cx.emit(UserInput { session_id: self.spec.session_id.clone() });
        }
        self.write_user(bytes);
    }

    /// User input: jump back to the bottom, clear the selection, make the cursor light up again
    fn write_user(&mut self, bytes: Vec<u8>) {
        {
            let mut term = self.term.lock();
            if term.grid().display_offset() != 0 {
                term.scroll_display(Scroll::Bottom);
            }
            term.selection = None;
        }
        self.blink_on = true;
        self.blink_epoch += 1;
        self.write_pty(bytes);
    }

    /// Insert a piece of text with the semantics of a paste (used to insert paths when files are dragged in): the bracketed-paste markers are included only if the program enabled DECSET 2004
    /// (macOS file names may contain newlines, and writing them bare would act like Enter and execute; a program like `cat` that has not enabled it would echo the markers verbatim).
    /// Returns false when the PTY is not up yet, without queueing
    pub fn insert_text(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if self.pty.is_none() || text.is_empty() {
            return false;
        }
        let bytes = self.paste_bytes(text);
        self.write_user_cx(bytes, cx);
        cx.notify();
        true
    }

    /// File paths dragged in: quoted per the dropPaths rules, joined with spaces, with one trailing space
    pub fn insert_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) -> bool {
        let ps: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let text = drop_paths::format_paths_for_terminal(&ps);
        self.insert_text(&text, cx)
    }

    fn paste_bytes(&self, text: &str) -> Vec<u8> {
        if self.term.lock().mode().contains(TermMode::BRACKETED_PASTE) {
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
        } else {
            text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
        }
    }

    /// The currently selected text (used by the context menu's "Copy" and "Search selection")
    pub fn selection_text(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|s| !s.is_empty())
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selection_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else { return };
        let bytes = self.paste_bytes(&text);
        self.write_user_cx(bytes, cx);
        cx.notify();
    }

    fn scroll_page(&mut self, up: bool, cx: &mut Context<Self>) {
        self.term.lock().scroll_display(if up { Scroll::PageUp } else { Scroll::PageDown });
        cx.notify();
    }

    fn scroll_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.term.lock().scroll_display(Scroll::Bottom);
        cx.notify();
    }

    // ───────────────────────── Start-up command / cursor blink ─────────────────────────

    /// Types the start-up command into the shell once it is ready, then whatever was typed meanwhile.
    fn start_init_waiter(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(40)).await;
            let done = this.update(cx, |v, _| {
                if v.shut_down || v.init_pending.is_none() {
                    return true;
                }
                let now = Instant::now();
                let since_spawn = v.spawned_at.map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
                let quiet = v.last_output_at.map(|t| now.saturating_duration_since(t));
                if !pty::init_command_ready(since_spawn, quiet) {
                    return false;
                }
                if let (Some(cmd), Some(p)) = (v.init_pending.take(), &v.pty) {
                    p.notifier.notify(cmd);
                    let pending = std::mem::take(&mut v.pending_input);
                    if !pending.is_empty() {
                        p.notifier.notify(pending);
                    }
                }
                true
            });
            if !matches!(done, Ok(false)) {
                break;
            }
        })
        .detach();
    }

    fn start_blink(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut last_epoch = u64::MAX;
            loop {
                cx.background_executor().timer(Duration::from_millis(CURSOR_BLINK_MS)).await;
                let alive = this.update(cx, |v, cx| {
                    if v.shut_down {
                        return false;
                    }
                    // Just typed: stay lit for this beat (restart the timing)
                    if v.blink_epoch != last_epoch {
                        last_epoch = v.blink_epoch;
                        if !v.blink_on {
                            v.blink_on = true;
                            cx.notify();
                        }
                        return true;
                    }
                    let blinking = v.term.lock().cursor_style().blinking;
                    if blinking {
                        v.blink_on = !v.blink_on;
                        cx.notify();
                    } else if !v.blink_on {
                        v.blink_on = true;
                        cx.notify();
                    }
                    true
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    // ───────────────────────── Debug / perf ─────────────────────────

    /// Backpressure measurement (unattended, `MAKIT_TERM_FLOOD=1`): 1.5 seconds after the terminal is up, type `yes` and let it flood for 5 seconds, measuring app memory and how many frames were painted,
    /// then send Ctrl-C and measure how long until the output stops (time from the last Wakeup to the Ctrl-C). The result goes to stderr, with lines starting `[term-flood]`
    fn start_flood_probe(&mut self, cx: &mut Context<Self>) {
        fn rss_mb() -> f64 {
            let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output();
            out.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().ok()).unwrap_or(0.0) / 1024.0
        }
        cx.spawn(async move |this, cx| {
            let ex = cx.background_executor().clone();
            ex.timer(Duration::from_millis(1500)).await;
            let rss0 = rss_mb();
            let _ = this.update(cx, |v, _| v.write_user(b"yes\r".to_vec()));
            ex.timer(Duration::from_secs(5)).await;
            let rss1 = rss_mb();
            let frames = this.update(cx, |v, _| v.burst.as_ref().map(|b| b.frames).unwrap_or(0)).unwrap_or(0);
            let sent = Instant::now();
            let _ = this.update(cx, |v, _| v.write_user(vec![0x03]));
            loop {
                ex.timer(Duration::from_millis(20)).await;
                let last = this.update(cx, |v, _| v.burst.as_ref().map(|b| b.last_wakeup)).ok().flatten();
                match last {
                    Some(t) if t.elapsed().as_millis() < 300 && sent.elapsed().as_secs() < 30 => continue,
                    _ => {
                        let stop = last.map(|t| t.saturating_duration_since(sent).as_millis()).unwrap_or(0);
                        eprintln!(
                            "[term-flood] yes for 5 s: app RSS {rss0:.1}MB -> {rss1:.1}MB (+{:.1}MB), {frames} frames painted; output stopped {stop}ms after Ctrl-C",
                            rss1 - rss0
                        );
                        break;
                    }
                }
            }
        })
        .detach();
    }

    /// Line height (logical pixels): the reflowable view uses it to compute the height of the active-region item
    pub(crate) fn line_h_px(&self) -> f32 {
        f32::from(self.line_h)
    }

    /// How many rows the picture is shifted up in active-region mode (mouse mapping / the IME candidate box must shift with it); always 0 in the terminal view
    pub(crate) fn row_shift(&self) -> usize {
        match (self.active_only, self.active_show) {
            (true, active_region::Show::Region(r)) => r.start,
            _ => 0,
        }
    }

    /// Called every frame (in prepaint): detect the active region and, via the holder, decide how to draw this frame
    pub(crate) fn update_active_region(&mut self) {
        if !self.active_only {
            self.active_show = active_region::Show::Whole;
            return;
        }
        let rows = self.size.rows as usize;
        let found = {
            let term = self.term.lock();
            // Alternate screen (claude fullscreen / vim): not an inline agent, draw the whole thing
            if term.mode().contains(TermMode::ALT_SCREEN) {
                None
            } else {
                let lines = screen_lines(&term, rows, self.size.cols as usize);
                let refs: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
                active_region::find(&refs)
            }
        };
        self.active_show = self.active_tracker.update(found, rows, self.now_ms().max(0.0) as u64);
    }

    /// Text of the visible area (for debugging: with `MAKIT_NATIVE_DUMP=<file>` it is written at most every 300ms while painting, to check the grid contents unattended)
    fn dump_text(&self) -> String {
        use alacritty_terminal::term::cell::Flags;
        let term = self.term.lock();
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let mut lines = vec![String::new(); self.size.rows as usize];
        for cell in content.display_iter {
            let row = (cell.point.line.0 + offset) as usize;
            if row < lines.len() && !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                lines[row].push(cell.c);
            }
        }
        let mode = *term.mode();
        let active = match (self.active_only, self.active_show) {
            (false, _) => "off".to_string(),
            (true, active_region::Show::Whole) => "whole".to_string(),
            (true, active_region::Show::Region(r)) => format!("{}..={}", r.start, r.end),
        };
        let lines: Vec<String> = std::iter::once(format!("active={active} {}", self.dbg_drawn)).chain(lines).collect();
        format!(
            "area={:.1}x{:.1} desired={}x{} cols={} rows={} pty={:?} font={}@{} cell={:.3}x{:.3} alt_screen={} display_offset={} history={} cwd={}\n{}\n",
            self.laid_out.0,
            self.laid_out.1,
            self.desired.cols,
            self.desired.rows,
            self.size.cols,
            self.size.rows,
            self.ledger.known().map(|s| (s.cols, s.rows)),
            element::picked_family().unwrap_or_default(),
            self.font_size,
            f32::from(self.cell_w),
            f32::from(self.line_h),
            mode.contains(TermMode::ALT_SCREEN),
            offset,
            term.grid().history_size(),
            self.cwd(),
            lines.iter().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n")
        )
    }

    /// For perf: the first time output is painted; counts frames during heavy output
    fn on_painted(&mut self) {
        let now = Instant::now();
        if let Some(path) = std::env::var_os("MAKIT_NATIVE_DUMP") {
            if self.last_dump.map(|t| now.duration_since(t).as_millis() >= 300).unwrap_or(true) {
                self.last_dump = Some(now);
                // One file per terminal (`<file>.<pty id>`), to check each of several panes; the original file name still gets the last one painted
                let text = self.dump_text();
                if let Some(id) = &self.spec.pty_id {
                    let mut per = path.clone();
                    per.push(format!(".{id}"));
                    let _ = std::fs::write(per, &text);
                }
                let _ = std::fs::write(path, text);
            }
        }
        if let Some(b) = &mut self.burst {
            b.painted(now);
        }
        if self.first_paint_logged {
            return;
        }
        let Some(out) = self.first_output_at else { return };
        self.first_paint_logged = true;
        let ms = |t: Instant| (t.duration_since(self.spec.clicked_at).as_secs_f64() * 1000.0).round();
        perf::record(serde_json::json!({
            "kind": "terminal-open",
            "app": "gpui",
            "tab": self.spec.kind,
            "ms": ms(out),
            "stages": [
                ["created", ms(self.created_at)],
                ["first output", ms(out)],
                ["first paint", ms(now)],
            ],
        }));
    }
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _stall = crate::stall::section("terminal-render");
        let theme = cx.theme().clone();
        self.colors = TermColors::from_theme(&theme);
        let show_jump = {
            let t = self.term.lock();
            scrollbar::should_show_jump_latest(t.grid().history_size() - t.grid().display_offset(), t.grid().history_size())
        };
        // "↓ jump to latest" (#205): right 18 / bottom 12 (relative to `.xterm-inner` in the Tauri version), padding 4/10, 1px border-strong outline,
        // fully rounded, bg-soft background, 11px text, line height 1.6, opacity 0.92 (hover: 1 + bg-hover); pressing it does not steal terminal focus
        let jump = div()
            .id("jump-latest")
            .absolute()
            .right(px(18.0))
            .bottom(px(12.0))
            .px(px(10.0))
            .py(px(4.0))
            .border_1()
            .border_color(theme.border_strong)
            .rounded_full()
            .bg(theme.bg_soft)
            .text_color(theme.fg)
            .text_size(px(11.0))
            .line_height(px(11.0 * 1.6))
            .opacity(0.92)
            .cursor_pointer()
            .occlude()
            .hover(|s| s.opacity(1.0).bg(theme.bg_hover))
            .child(crate::tr!("terminal.jump_latest"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|v, _, _, cx| v.scroll_to_bottom(cx)));
        div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(|v, _: &ScrollPageUp, _, cx| v.scroll_page(true, cx)))
            .on_action(cx.listener(|v, _: &ScrollPageDown, _, cx| v.scroll_page(false, cx)))
            .on_action(cx.listener(|v, _: &act::FontIncrease, _, cx| v.zoom(zoom::Zoom::In, cx)))
            .on_action(cx.listener(|v, _: &act::FontDecrease, _, cx| v.zoom(zoom::Zoom::Out, cx)))
            .on_action(cx.listener(|v, _: &act::FontReset, _, cx| v.zoom(zoom::Zoom::Reset, cx)))
            .relative()
            .size_full()
            .bg(theme.bg)
            .child(
                div()
                    .absolute()
                    .top(px(INSET_TOP))
                    .right(px(INSET_RIGHT))
                    .bottom(px(INSET_BOTTOM))
                    .left(px(INSET_LEFT))
                    .child(TerminalElement { view: cx.entity() })
                    .when(show_jump, |d| d.child(jump)),
            )
            .when(starting::visible(self.created_at.elapsed(), self.first_output_at.is_some(), self.spawn_blocked, self.exited), |d| {
                let label = if self.spec.kind == "resume" { crate::tr!("terminal.resuming") } else { crate::tr!("terminal.starting") };
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .text_color(theme.fg_muted)
                        .child(label),
                )
            })
    }
}
