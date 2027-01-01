//! Workspace view: draws `AppState.workspace` (a recursive split tree, pure logic in model.rs) and owns each tab's terminal entity.
//!
//! Sources: `WorkspaceView.tsx` (layout / dividers / drag and drop), `ContainerView.tsx` (tab strip / welcome card),
//! `App.tsx` (titlebar, flash, ⌘digit / ⌥⌘ navigation, context menus), and the matching App.css sections (sizes / colours / animations all use its numbers).
//!
//! | File | Contents |
//! |---|---|
//! | `model.rs` | Recursive split tree + the useWorkspace handlers (pure logic) |
//! | `drop.rs` | Four drop zones, insertion marker, path quoting (pure logic) |
//! | `flash.rs` | Pane flash icon sets / name / keyframes (pure logic) |
//! | `labels.rs` | Titlebar text, tab titles, status dots (pure logic) |
//! | `splitter.rs` | Divider ratio, hit area; the `PaneResizing` global (the deferred-reflow hook for the terminal package) |
//! | `welcome.rs` | Welcome card (keys read from the single shortcut table) |
//! | `titlebar.rs` | Custom-drawn titlebar (mount points for the bell / sidebar divider) |
//! | `dnd.rs` | Drag payloads (`TabDrag` / `SessionDrag`) + drag preview |
//! | `menu.rs` | Temporary minimal context menu (until package D's shared component) |
//! | `selftest.rs` | Unattended self-test `MAKIT_NATIVE_SELFTEST=workspace` |
//!
//! Conventions:
//! - Every tree change goes through `state.update(cx, |s, cx| { s.workspace.xxx(..); s.workspace_changed(cx) })`;
//!   this view observes AppState, so it redraws and gives focus to the current tab's terminal by itself.
//! - Tab ids returned by closing tabs must go to `shutdown_tabs` to kill their terminals (the model never touches terminals).
//! - Layout uses flex sized by ratio (equivalent to the TS absolute positioning with RESIZER_PX = 0); a divider is a 10px grab box over the split.
//!   When maximized only that one container is drawn; the other containers' terminal entities stay in `terminals` (= the TS display:none keep-alive).

pub mod dnd;
pub mod drop;
pub mod empty_hint;
pub mod flash;
pub mod labels;
pub mod model;
pub mod selftest;
pub mod splitter;
pub mod tab_strip;
pub mod titlebar;
pub mod welcome;

use crate::tr;
use crate::ts;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, point, prelude::*, relative, svg, Animation, AnimationExt, AnyElement, App, BoxShadow, ClickEvent, Context,
    DragMoveEvent, Empty, Entity, ExternalPaths, FocusHandle, Focusable, FontWeight, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollHandle, SharedString, Size, Subscription, Transformation, WeakEntity, Window,
};
use crate::ui_scale::px;

use crate::actions::workspace as act;
use crate::state::AppState;
use crate::terminal::{SearchResults, SpawnSpec, TerminalEvent, TerminalSpawnEvent, TerminalView, UserInput};
use crate::theme::{ActiveTheme, Theme};
use dnd::{SessionDrag, TabDrag};
use drop::{accepts_pane_drop, is_tab_drag, overlay_fraction, tab_insert_index, DragKind};
use labels::{kind_icon, pane_dir_label, tab_status, tab_title};
use model::{
    collect_containers, find_container, find_nearest_container, layout_tree, resume_cmd, split_id, tabs_to_close, CloseScope,
    ContainerNode, Dir, Direction, LayoutNode, Rect, Side, SplitNode, TabKind,
};
use splitter::{drag_ratio, PaneResizing, HIT_PX};

/// An inactive tab's title is cut at this width so a strip holds a predictable number of tabs (#366 §9.2); the active one keeps 220
const INACTIVE_TITLE_MAX_PX: f32 = 120.0;
/// Width one inactive tab takes on the strip: its title at most `INACTIVE_TITLE_MAX_PX` plus icon, status, close button and padding
const TAB_SLOT_PX: f32 = 180.0;
/// Strip width not available to tabs: the pane's action buttons, the 「⋯ N」 chip, and what the active tab takes beyond one slot
/// (its longer title and its directory)
const STRIP_RESERVED_PX: f32 = 110.0 + 70.0 + 200.0;
/// Tab strip height. 32 = the titlebar height; the tab pills sit TAB_INSET inside it on every side (#348)
pub const TAB_BAR_H: f32 = 32.0;
/// Pane card texture: rim opacity (neutral / focused pane, accent) and the header strip's lift over the body colour.
const CARD_RIM: f32 = 0.06;
/// How much of the chrome colour is laid over a pane that does not have focus: focus is told by brightness, not by an outline.
const CARD_DIM: f32 = 0.38;
const CARD_HEADER_LIFT: f32 = 0.03;
/// Opacity of the pane action icons (new, split, maximize) while the pane is focused but not hovered.
const ACTIONS_REST: f32 = 0.5;
/// Panes are rounded cards on the chrome colour; this is the gap between two cards (and to the window chrome), PANE_RADIUS their corner radius (#348)
pub const PANE_GAP: f32 = 6.0;
pub const PANE_RADIUS: f32 = 8.0;
/// Split highlight (#348): opacity of the accent tint over the gap while hovering / dragging, and of the wash over the two sides
pub(crate) const SPLIT_LINE_W: f32 = 2.0;
pub(crate) const SPLIT_LINE_OPACITY: f32 = 0.9;
pub(crate) const SPLIT_TINT: f32 = 0.07;
/// Space between a tab pill and the strip's edges, and between neighbouring pills (the same number on purpose)
pub const TAB_INSET: f32 = 4.0;

struct Term {
    view: Entity<TerminalView>,
    _subs: Vec<Subscription>,
}

/// on_drag payload while dragging a divider (only there to put GPUI into drag state and keep the cursor)
#[derive(Clone)]
struct SplitDrag {
    id: String,
}

struct SplitDragStart {
    id: String,
    dir: Dir,
    start_pos: f32,
    start_ratio: f64,
}

struct Flash {
    container_id: String,
    icon: Option<&'static str>,
    name: String,
    /// Which pane this is (1–9, for ⌥⌘N); beyond 9 there is no digit key, so no hint is shown
    number: Option<usize>,
    seq: u64,
}

#[derive(Clone)]
enum MenuTarget {
    Pane { cid: String },
    Tab { cid: String, tid: String },
}

pub struct WorkspaceView {
    state: Entity<AppState>,
    terminals: HashMap<String, Term>,
    focus: FocusHandle,
    /// Which tab last got focus: only refocus when the current tab changes (don't steal focus from the sidebar / overlays)
    focused_tab: Option<String>,
    _observe: Subscription,
    activation_sub: Option<Subscription>,
    /// Actual workspace size (⌥⌘arrow computes geometry at real proportions, like TS reading `.workspace-view`'s clientWidth / Height)
    size: Rc<Cell<Size<Pixels>>>,
    split_drag: Option<SplitDragStart>,
    hover_split: Option<String>,
    /// Which side of which pane is being dragged over (drop overlay)
    hover_drop: Option<(String, Dir, Side)>,
    /// Which container and position a tab is being dragged to (insertion marker)
    tab_drop: Option<(String, usize)>,
    dragging_tab: Option<String>,
    flash: Option<Flash>,
    flash_seq: u64,
    /// Per container: tab strip scroll + the active tab last scrolled to (scroll only when active changes)
    tab_scroll: HashMap<String, (ScrollHandle, String)>,
    /// Pane / tab context menus use package D's shared component (`overlays::show_context_menu`), whose build closure
    /// only gets `&App`, with no `cx.entity()` available, so we keep our own weak reference
    self_weak: WeakEntity<Self>,
    /// Each pane's window-space rectangle from the last frame (the ⌘F search bar sticks to the current pane's top right)
    pane_bounds: Rc<RefCell<HashMap<String, gpui::Bounds<Pixels>>>>,
    /// Each tab whose start directory is missing gets its own recovery picker (#239), mounted at the bottom of that pane
    recover_pickers: HashMap<String, (Entity<crate::overlays::recover::RecoverPicker>, Subscription)>,
    /// Reflow views (#231): one per tab "bound to a session", torn down when the switch is turned off / the session is unbound
    hybrids: HashMap<String, Entity<crate::transcript_view::hybrid::HybridView>>,
    /// Whether the welcome card's 「查看全部快捷键」 (show all shortcuts) was expanded (#256 A4). Not persisted: starts collapsed each launch, better for new users
    shortcuts_expanded: bool,
}

impl WorkspaceView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        cx.on_app_quit(|this, cx| {
            this.shutdown_all(cx);
            async {}
        })
        .detach();
        cx.set_global(PaneResizing(false));
        Self {
            state,
            terminals: HashMap::new(),
            focus: cx.focus_handle(),
            focused_tab: None,
            _observe: observe,
            activation_sub: None,
            pane_bounds: Rc::default(),
            recover_pickers: HashMap::new(),
            hybrids: HashMap::new(),
            shortcuts_expanded: false,
            size: Rc::new(Cell::new(Size { width: px(1000.0), height: px(600.0) })),
            split_drag: None,
            hover_split: None,
            hover_drop: None,
            tab_drop: None,
            dragging_tab: None,
            flash: None,
            flash_seq: 0,
            tab_scroll: HashMap::new(),
            self_weak: cx.entity().downgrade(),
        }
    }

    fn update_ws(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut model::Workspace) -> Vec<String>) {
        let closed = self.state.update(cx, |s, cx| {
            let closed = f(&mut s.workspace);
            s.workspace_changed(cx);
            closed
        });
        self.shutdown_tabs(&closed, cx);
    }

    /// Kill these tabs' terminals (called after closing tabs / panes)
    pub fn shutdown_tabs(&mut self, ids: &[String], cx: &mut Context<Self>) {
        for id in ids {
            self.recover_pickers.remove(id);
            self.hybrids.remove(id);
            if let Some(t) = self.terminals.remove(id) {
                t.view.update(cx, |v, _| v.shutdown());
            }
        }
    }

    /// Start directory missing: show a recovery picker for this tab (#239). If the tab already has one, focus it
    pub fn show_recover(&mut self, tab_id: String, cwd: String, session_id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((p, _)) = self.recover_pickers.get(&tab_id) {
            window.focus(&p.read(cx).focus_handle());
            return;
        }
        let is_active = self.state.read(cx).workspace.active_tab().is_some_and(|t| t.id == tab_id);
        let state = self.state.clone();
        let tid = tab_id.clone();
        let picker = cx.new(|cx| crate::overlays::recover::RecoverPicker::new(state, tid, cwd, session_id, is_active, window, cx));
        let tid = tab_id.clone();
        let sub = cx.subscribe_in(&picker, window, move |this: &mut Self, _, ev: &crate::overlays::recover::RecoverEvent, _, cx| match ev {
            crate::overlays::recover::RecoverEvent::Close => {
                this.recover_pickers.remove(&tid);
                // Give focus back to the terminal: clear "who had it last" so sync_focus gives it again next frame
                this.focused_tab = None;
                cx.notify();
            }
        });
        self.recover_pickers.insert(tab_id, (picker, sub));
        cx.notify();
    }

    /// Decide from "global switch + whether this tab is bound to a session" whether it gets a reflow view (#231 TRD §17):
    /// switch on and bound to a session -> yes (rebuilt on session id change, reading the new session's file); otherwise torn down, terminal draws whole again
    fn sync_hybrid(&mut self, tab_id: &str, cx: &mut Context<Self>) {
        let want = {
            let s = self.state.read(cx);
            s.prefs.reflow_view.then(|| s.workspace.locate_tab(tab_id).and_then(|(_, t)| t.session_id.clone())).flatten()
        };
        let have = self.hybrids.get(tab_id).map(|h| h.read(cx).session_id.clone());
        if want == have {
            return;
        }
        if let Some(old) = self.hybrids.remove(tab_id) {
            let term = old.read(cx).terminal();
            term.update(cx, |t, _| {
                t.active_only = false;
                t.layout_h_override = None;
            });
        }
        if let (Some(sid), Some(t)) = (want, self.terminals.get(tab_id)) {
            let term = t.view.clone();
            let h = cx.new(|cx| crate::transcript_view::hybrid::HybridView::new(term, sid, cx));
            self.hybrids.insert(tab_id.to_string(), h);
        }
    }

    /// For self-test: this tab's recovery picker (option count, selected item, busy)
    /// Self-test: collapsed state of the welcome card's 「查看全部快捷键」 (show all shortcuts) (#256 A4)
    pub fn debug_shortcuts_expanded(&self) -> bool {
        self.shortcuts_expanded
    }

    /// Self-test: click 「查看全部快捷键」 (show all shortcuts) / 「收起快捷键」 (hide shortcuts)
    pub fn debug_toggle_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.shortcuts_expanded = !self.shortcuts_expanded;
        cx.notify();
    }

    pub fn debug_recover(&self, tab_id: &str, cx: &App) -> Option<(usize, usize, bool)> {
        self.recover_pickers.get(tab_id).map(|(p, _)| p.read(cx).debug_state())
    }

    /// App quit: kill every tree first, then sweep escaped processes once for all tabs (one `ps` scan instead of one
    /// per tab; see `TerminalView::kill_blocking`)
    fn shutdown_all(&mut self, cx: &mut Context<Self>) {
        let started = std::time::Instant::now();
        let mut pty_ids: Vec<String> = Vec::new();
        for t in self.terminals.values() {
            if let Some(id) = t.view.update(cx, |v, _| v.shutdown_for_quit()) {
                pty_ids.push(id);
            }
        }
        let refs: Vec<&str> = pty_ids.iter().map(String::as_str).collect();
        makit_core::process::kill_by_env_marker(&refs);
        log::info!(target: "workspace", "quit: shut down {} terminals in {} ms", refs.len(), started.elapsed().as_millis());
        self.terminals.clear();
        self.recover_pickers.clear();
        self.hybrids.clear();
    }

    fn active_container_id(&self, cx: &App) -> String {
        self.state.read(cx).workspace.state.active_container_id.clone()
    }

    fn pane_count(&self, cx: &App) -> usize {
        collect_containers(&self.state.read(cx).workspace.state.root).len()
    }

    // ---- Actions (the root view forwards global actions here) ----

    pub fn new_tab(&mut self, cx: &mut Context<Self>) {
        let cid = self.active_container_id(cx);
        self.new_shell_in(&cid, cx);
    }

    pub fn new_shell_in(&mut self, cid: &str, cx: &mut Context<Self>) {
        self.update_ws(cx, |w| {
            w.new_shell_in(cid);
            vec![]
        });
    }

    pub fn close_active_tab(&mut self, cx: &mut Context<Self>) {
        let Some((cid, tid)) = self.state.read(cx).workspace.active_container().map(|c| (c.id.clone(), c.active_tab_id.clone())) else { return };
        if tid.is_empty() {
            return;
        }
        self.close_tab(&cid, &tid, cx);
    }

    /// Sole entry for closing a tab (⌘W / × / menu 「关闭」 (Close) / terminal exit): first kill the session's recorded escaped-process-group children, then close (as #171)
    pub fn close_tab(&mut self, cid: &str, tid: &str, cx: &mut Context<Self>) {
        self.kill_escaped_children(tid, cx);
        self.update_ws(cx, |w| w.close_tab(cid, tid));
    }

    /// Kill the child processes the session recorded as having left the tab's process group (#171)
    fn kill_escaped_children(&self, tid: &str, cx: &App) {
        let pids: Vec<u32> = {
            let s = self.state.read(cx);
            s.workspace
                .locate_tab(tid)
                .and_then(|(_, t)| t.session_id.as_deref())
                .and_then(|sid| s.session(sid))
                .map(|m| m.child_processes.iter().map(|p| p.pid).collect())
                .unwrap_or_default()
        };
        if !pids.is_empty() {
            makit_core::process::kill_pids(&pids);
        }
    }

    /// Stop tabs (#287): kill their processes exactly like closing does, drop their terminals, keep the tabs where
    /// they are, marked stopped. Asks first when one of them is in the middle of something (busy / waiting)
    pub fn stop_tabs(&mut self, tids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let tids: Vec<String> = {
            let ws = &self.state.read(cx).workspace;
            tids.into_iter().filter(|t| ws.locate_tab(t).is_some_and(|(_, tab)| model::can_stop(tab))).collect()
        };
        if tids.is_empty() {
            return;
        }
        let active = {
            let s = self.state.read(cx);
            tids.iter()
                .filter(|t| {
                    s.workspace
                        .locate_tab(t)
                        .and_then(|(_, tab)| tab.session_id.as_deref())
                        .and_then(|sid| s.session(sid))
                        .is_some_and(|m| model::stop_needs_confirm(crate::sidebar::groups::run_state(m.running, &m.status, &m.waiting_for)))
                })
                .count()
        };
        if active == 0 {
            self.stop_tabs_now(&tids, cx);
            return;
        }
        let rx = window.prompt(
            gpui::PromptLevel::Warning,
            &ts!("workspace.stop.confirm_title", count = active),
            Some(&ts!("workspace.stop.confirm_detail")),
            &[gpui::PromptButton::ok(ts!("workspace.menu.stop")), gpui::PromptButton::cancel(ts!("common.cancel"))],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if rx.await.ok() == Some(0) {
                let _ = this.update(cx, |v, cx| v.stop_tabs_now(&tids, cx));
            }
        })
        .detach();
    }

    /// `pub(crate)`: the eviction queue (#D-2090, `overlays::session_ops::sleep_eviction_victim`) calls this
    /// directly instead of `stop_tabs`, since its victim is always idle (`capacity::evictable`'s precondition) and
    /// so never needs `stop_tabs`'s busy-confirm -- which would otherwise force threading a `Window` through an
    /// async continuation that has none to give it.
    pub(crate) fn stop_tabs_now(&mut self, tids: &[String], cx: &mut Context<Self>) {
        log::info!(target: "workspace", "stop {} tab(s): {}", tids.len(), tids.join(", "));
        for tid in tids {
            self.kill_escaped_children(tid, cx);
        }
        let list = tids.to_vec();
        self.update_ws(cx, |w| {
            for tid in &list {
                w.set_tab_stopped(tid, true);
            }
            list.clone()
        });
        // The stopped tab's terminal (and its focus handle) is gone: let sync_focus hand focus over again
        self.focused_tab = None;
        cx.notify();
    }

    /// Bring a tab back (#287): a stopped tab, or one whose process exited by itself. Its terminal is rebuilt on the
    /// next frame from the tab's own init command, the same way a tab starts after a restart
    /// What a `resume` should do with this tab (#338); see `makit_core::link::resume_plan`.
    pub fn tab_resume_plan(&self, tid: &str, cx: &App) -> makit_core::link::ResumePlan {
        let (exited, idle) = match self.terminals.get(tid) {
            Some(t) => {
                let v = t.view.read(cx);
                (Some(v.exited), v.shell_idle())
            }
            None => (None, false),
        };
        makit_core::link::resume_plan(exited, idle)
    }

    /// Types `text` into the tab's shell, as if typed by hand (#338). Does nothing without a live terminal.
    pub fn type_into_tab(&mut self, tid: &str, text: &str, cx: &mut Context<Self>) {
        if let Some(t) = self.terminals.get(tid) {
            let bytes = text.as_bytes().to_vec();
            t.view.update(cx, |v, _| v.write_remote(bytes));
        }
    }

    pub fn resume_tab(&mut self, tid: &str, cx: &mut Context<Self>) {
        let exited = self.terminals.get(tid).map(|t| t.view.read(cx).exited);
        if !crate::state::binding::needs_revival(exited) {
            return;
        }
        let was_stopped = self.state.read(cx).workspace.locate_tab(tid).is_some_and(|(_, t)| t.stopped);
        log::info!(target: "workspace", "resume tab {tid} (stopped: {was_stopped}, terminal exited: {exited:?})");
        let id = tid.to_string();
        self.update_ws(cx, |w| {
            // Resuming from the menu of a background tab also brings it to the front: that's where it runs
            if let Some(cid) = w.locate_tab(&id).map(|(c, _)| c.id.clone()) {
                w.tab_click(&cid, &id);
            }
            w.set_tab_stopped(&id, false);
            // Only an entry whose terminal actually exited needs tearing down before it is rebuilt; no entry at
            // all (cold start, or just stopped -- stopping already removes it) has nothing to tear down, and
            // `ensure_terminal` builds it fresh the moment this becomes the active, non-stopped tab (#D-2137).
            if exited == Some(true) { vec![id.clone()] } else { vec![] }
        });
        self.focused_tab = None;
        cx.notify();
    }

    /// Close in bulk (close others / close to the right): close in reverse order so active doesn't bounce between the remaining tabs midway
    fn close_tabs(&mut self, cid: &str, tids: &[String], cx: &mut Context<Self>) {
        for tid in tids.iter().rev() {
            self.close_tab(cid, tid, cx);
        }
    }

    pub fn split(&mut self, dir: Dir, cx: &mut Context<Self>) {
        let cid = self.active_container_id(cx);
        self.split_container(&cid, dir, cx);
    }

    pub fn split_container(&mut self, cid: &str, dir: Dir, cx: &mut Context<Self>) {
        self.update_ws(cx, |w| {
            w.split(cid, dir);
            vec![]
        });
    }

    pub fn cycle_tab(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.update_ws(cx, |w| {
            w.cycle_tab(delta);
            vec![]
        });
    }

    pub fn activate_nth_tab(&mut self, n: usize, cx: &mut Context<Self>) {
        self.update_ws(cx, |w| {
            w.activate_nth_tab(n);
            vec![]
        });
    }

    /// ⌥⌘1–9: the n-th pane, with a flash
    pub fn focus_nth_pane(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(id) = self.state.read(cx).workspace.nth_container(n) else { return };
        self.update_ws(cx, |w| {
            w.set_active(&id);
            vec![]
        });
        self.flash_container(&id, cx);
    }

    /// ⌥⌘arrow: switch pane by geometric direction (using the real workspace size), with a flash; does nothing with only 1 pane
    pub fn focus_pane_dir(&mut self, dir: Direction, cx: &mut Context<Self>) {
        if self.pane_count(cx) <= 1 {
            return;
        }
        let sz = self.size.get();
        let target = {
            let w = &self.state.read(cx).workspace.state;
            let l = layout_tree(&w.root, Rect { x: 0.0, y: 0.0, width: f64::from(sz.width).max(1.0), height: f64::from(sz.height).max(1.0) });
            find_nearest_container(&l, &w.active_container_id, dir)
        };
        if let Some(id) = target {
            self.update_ws(cx, |w| {
                w.set_active(&id);
                vec![]
            });
            self.flash_container(&id, cx);
        }
    }

    pub fn toggle_maximize(&mut self, cx: &mut Context<Self>) {
        let cid = self.active_container_id(cx);
        self.toggle_maximize_container(&cid, cx);
    }

    fn toggle_maximize_container(&mut self, cid: &str, cx: &mut Context<Self>) {
        self.update_ws(cx, |w| {
            w.toggle_maximize(cid);
            vec![]
        });
    }

    fn set_active(&mut self, cid: &str, cx: &mut Context<Self>) {
        if self.active_container_id(cx) != cid {
            self.update_ws(cx, |w| {
                w.set_active(cid);
                vec![]
            });
        }
    }

    /// An "icon + name" card pops up mid-pane, fading out over `FLASH_MS` (0.85s); repeated triggers replace it. Also called by notification package E's "jump from notification"
    pub fn flash_container(&mut self, cid: &str, cx: &mut Context<Self>) {
        let (icon, name, number) = {
            let s = self.state.read(cx);
            let cs = collect_containers(&s.workspace.state.root);
            let Some(idx) = cs.iter().position(|c| c.id == cid) else { return };
            let c = cs[idx];
            let title = c.tabs.iter().find(|t| t.id == c.active_tab_id).map(|t| {
                let meta = t.session_id.as_deref().and_then(|id| s.session(id));
                tab_title(t, meta)
            });
            (flash::flash_icon(&s.prefs.pane_icons, idx), flash::flash_name(title.as_deref()), (idx < 9).then_some(idx + 1))
        };
        self.flash_seq += 1;
        let seq = self.flash_seq;
        self.flash = Some(Flash { container_id: cid.to_string(), icon, name, number, seq });
        cx.notify();
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            cx.background_executor().timer(Duration::from_millis(flash::FLASH_MS)).await;
            let _ = this.update(cx, |v, cx| {
                if v.flash.as_ref().map(|f| f.seq) == Some(seq) {
                    v.flash = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ---- Terminals ----

    fn ensure_terminal(&mut self, c: &ContainerNode, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = c.tabs.iter().find(|t| t.id == c.active_tab_id) else { return };
        if tab.stopped || self.terminals.contains_key(&tab.id) {
            return;
        }
        let spec = SpawnSpec {
            pty_id: Some(tab.id.clone()),
            cwd: Some(tab.cwd.clone()).filter(|c| !c.is_empty()),
            init_command: tab.init_command.clone(),
            session_id: tab.session_id.clone(),
            kind: match tab.kind {
                TabKind::Resume => "resume",
                TabKind::New => "new",
                TabKind::Shell => "shell",
            },
            clicked_at: Instant::now(),
        };
        let tab_id = tab.id.clone();
        let view = cx.new(|cx| TerminalView::new(spec, window, cx));
        let tid = tab_id.clone();
        let tid_input = tab_id.clone();
        let tid_resume = tab_id.clone();
        let sub = cx.subscribe_in(&view, window, move |_: &mut Self, _, ev: &TerminalEvent, window, cx| match ev {
            // Exit doesn't close the tab (as Tauri): the terminal shows 「[进程已退出]」 ([process exited]); claude's last output stays readable, user closes with ⌘W
            TerminalEvent::Exited => cx.notify(),
            TerminalEvent::TitleChanged => cx.notify(),
            // Enter in a terminal whose process has exited: run it again in place (#287). Capacity-checked like a
            // fresh open (#D-2106): needs `window` for the confirm dialog, hence `subscribe_in` and not `subscribe`
            TerminalEvent::ResumeRequested => crate::overlays::session_ops::resume_known_tab(&tid_resume, window, cx),
        });
        // Start directory: missing -> package D's recovery dialog; corrected from the session's start directory -> write it back to the tab's cwd
        let spawn_sub = cx.subscribe_in(&view, window, move |this: &mut Self, _, ev: &TerminalSpawnEvent, window, cx| match ev {
            TerminalSpawnEvent::CwdMissing(dir) => crate::overlays::recover::cwd_missing(&tid, dir, window, cx),
            TerminalSpawnEvent::CwdCorrected(dir) => this.state.update(cx, |s, cx| {
                s.workspace.update_tab_cwd(&tid, dir);
                s.workspace_changed(cx);
            }),
        });
        // Typing in a session's terminal = having seen its notifications (E). The session id is looked up from the tab's **current** binding:
        // a claude started by hand in a shell / new tab is bound later and is not in the spec the terminal started with
        let input_sub = cx.subscribe(&view, move |this: &mut Self, _, ev: &UserInput, cx| {
            let bound = this.state.read(cx).workspace.locate_tab(&tid_input).and_then(|(_, t)| t.session_id.clone());
            if let Some(sid) = bound.or_else(|| ev.session_id.clone()) {
                crate::notify::Notifier::global(cx).update(cx, |n, cx| n.mark_session_read(&sid, cx));
            }
        });
        // Search progress -> package D's search bar count
        let search_sub = cx.subscribe(&view, |_, _, ev: &SearchResults, cx| {
            crate::overlays::search_bar::report_progress(Some(crate::overlays::search_count::SearchProgress { index: ev.index, count: ev.count }), cx);
        });
        self.terminals.insert(tab.id.clone(), Term { view, _subs: vec![sub, spawn_sub, input_sub, search_sub] });
    }

    /// Builds `tab_id`'s terminal and forces its PTY to actually spawn right now, instead of waiting for the next
    /// render pass to lay it out (local-session link `open` / `resume`, #D-2118: replying `ok` before this happened
    /// let a fast follow-up `screen` / `input` from the other side see "session not open in makit"). `tab_id` must
    /// already be its container's active tab (true right after `open_session` / `resume_tab`, both of which make
    /// their tab active). Returns whether a process is actually running.
    pub fn force_spawn_now(&mut self, tab_id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let ws = self.state.read(cx).workspace.state.clone();
        if let Some(c) = collect_containers(&ws.root).into_iter().find(|c| c.active_tab_id == tab_id) {
            self.ensure_terminal(c, window, cx);
        }
        let Some(t) = self.terminals.get(tab_id) else { return false };
        t.view.update(cx, |v, cx| v.spawn_hidden_fallback(window, cx));
        t.view.read(cx).child_pid().is_some()
    }

    fn title_of(&self, tab: &model::PaneTab, cx: &App) -> String {
        let s = self.state.read(cx);
        tab_title(tab, tab.session_id.as_deref().and_then(|id| s.session(id)))
    }

    // ---- Drag and drop ----

    fn on_tab_bar_drop(&mut self, cid: &str, d: &TabDrag, cx: &mut Context<Self>) {
        let idx = self.tab_drop.take().filter(|(c, _)| c == cid).map(|(_, i)| i);
        if d.container_id == cid {
            // Reorder within the same container; if not dropped on a tab (idx is None), do nothing
            if let Some(i) = idx {
                let tid = d.tab_id.clone();
                self.update_ws(cx, |w| {
                    w.reorder_tab(cid, &tid, i);
                    vec![]
                });
            }
        } else {
            let (src, tid) = (d.container_id.clone(), d.tab_id.clone());
            self.update_ws(cx, |w| {
                w.move_tab(&src, &tid, cid, idx);
                vec![]
            });
        }
    }

    fn on_pane_drag_move(&mut self, cid: &str, kind: DragKind, bounds: gpui::Bounds<Pixels>, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if !accepts_pane_drop(kind) {
            return;
        }
        let next = if bounds.contains(&pos) {
            let (dir, side) = drop::drop_zone(
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
                f32::from(pos.x - bounds.origin.x),
                f32::from(pos.y - bounds.origin.y),
            );
            Some((cid.to_string(), dir, side))
        } else if self.hover_drop.as_ref().is_some_and(|(c, _, _)| c == cid) {
            None
        } else {
            return;
        };
        if next != self.hover_drop {
            self.hover_drop = next;
            cx.notify();
        }
    }

    fn drop_zone_of(&mut self, cid: &str) -> Option<(Dir, Side)> {
        self.hover_drop.take().filter(|(c, _, _)| c == cid).map(|(_, d, s)| (d, s))
    }

    /// Files dragged in from Finder: insert the paths into the command line of this pane's current tab (no split), then move focus there.
    /// Goes through `insert_paths` (= paste semantics, bracketed paste depending on program state), not the IME commit path:
    /// file names can contain newlines, and written raw into the PTY a newline is Enter, running a half-typed command (#226 fix)
    fn on_files_drop(&mut self, cid: &str, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if paths.paths().is_empty() {
            return;
        }
        let tid = find_container(&self.state.read(cx).workspace.state.root, cid).map(|c| c.active_tab_id.clone());
        let Some(view) = tid.and_then(|t| self.terminals.get(&t)).map(|t| t.view.clone()) else { return };
        let list = paths.paths().to_vec();
        view.update(cx, |v, cx| v.insert_paths(&list, cx));
        self.set_active(cid, cx);
        view.read(cx).focus_handle(cx).focus(window);
    }

    // ---- Context menus ----

    /// Package D's shared context menu component (closing on Esc, closing on outside click, returning focus afterwards are all its job).
    /// Each time a menu opens the build closure only gets `&App`, with no `cx.entity()`, so `self_weak` stands in
    fn menu_items(&self, target: &MenuTarget, cx: &App) -> Vec<crate::overlays::MenuItem> {
        use crate::overlays::{show_toast, toast, MenuItem as OM};
        let w = self.self_weak.clone();
        let s = self.state.read(cx);
        match target {
            MenuTarget::Pane { cid } => {
                let Some(c) = find_container(&s.workspace.state.root, cid) else { return vec![] };
                let (c1, c2, c3, c4, tid) = (cid.clone(), cid.clone(), cid.clone(), cid.clone(), c.active_tab_id.clone());
                let (w1, w2, w3, w4) = (w.clone(), w.clone(), w.clone(), w);
                let tid_empty = tid.is_empty();
                vec![
                    OM::action(tr!("workspace.menu.split_right"), move |_, cx| drop(w1.update(cx, |v, cx| v.split_container(&c1, Dir::V, cx)))),
                    OM::action(tr!("workspace.menu.split_down"), move |_, cx| drop(w2.update(cx, |v, cx| v.split_container(&c2, Dir::H, cx)))),
                    OM::action(tr!("workspace.menu.new_terminal"), move |_, cx| drop(w3.update(cx, |v, cx| v.new_shell_in(&c3, cx)))),
                    OM::separator(),
                    // Say 「当前」 (current) explicitly: this menu comes from a right-click on the pane, so there is no particular tab to point at
                    OM::action(tr!("workspace.menu.close_current"), move |_, cx| drop(w4.update(cx, |v, cx| v.close_tab(&c4, &tid, cx)))).disabled(tid_empty),
                ]
            }
            MenuTarget::Tab { cid, tid } => {
                let Some(c) = find_container(&s.workspace.state.root, cid) else { return vec![] };
                let Some(tab) = c.tabs.iter().find(|t| &t.id == tid) else { return vec![] };
                let others = tabs_to_close(&c.tabs, tid, CloseScope::Others);
                let right = tabs_to_close(&c.tabs, tid, CloseScope::Right);
                let meta = tab.session_id.as_deref().and_then(|id| s.session(id));
                // Prefer the session's real cwd: the user may have cd'd elsewhere in the terminal
                let cwd = meta
                    .map(|m| if !m.last_cwd.is_empty() { m.last_cwd.clone() } else { m.cwd.clone() })
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| tab.cwd.clone());
                let resume = tab.session_id.as_deref().map(|sid| format!("cd {cwd} && {}", resume_cmd(sid, meta.map(|m| m.tool.as_str()).filter(|t| !t.is_empty()), None)));
                let single = c.tabs.len() <= 1;
                let (a, b) = (cid.clone(), tid.clone());
                let w1 = w.clone();
                let close_one = move |_: &mut Window, cx: &mut App| drop(w1.update(cx, |v, cx| v.close_tab(&a, &b, cx)));
                let (a, w2, oth) = (cid.clone(), w.clone(), others.clone());
                let close_others = move |_: &mut Window, cx: &mut App| drop(w2.update(cx, |v, cx| v.close_tabs(&a, &oth, cx)));
                let (a, w3, rt) = (cid.clone(), w.clone(), right.clone());
                let close_right = move |_: &mut Window, cx: &mut App| drop(w3.update(cx, |v, cx| v.close_tabs(&a, &rt, cx)));
                let mv = |dir: Dir| {
                    let (a, b, w) = (cid.clone(), tid.clone(), w.clone());
                    move |_: &mut Window, cx: &mut App| {
                        drop(w.update(cx, |v, cx| {
                            v.update_ws(cx, |ws| {
                                ws.split_with_tab(&a, &b, &a, dir, Side::After);
                                vec![]
                            })
                        }))
                    }
                };
                let (p1, p2) = (cwd.clone(), cwd.clone());
                let resume_has = resume.is_some();
                // #287: a stopped tab, or one whose process exited by itself, offers "Resume"; a live one "Stop"
                let exited = self.terminals.get(tid).is_some_and(|t| t.view.read(cx).exited);
                let stop_others = model::tabs_to_stop(&c.tabs, tid);
                let run_item = if tab.stopped || exited {
                    let b = tid.clone();
                    OM::action(tr!("workspace.menu.resume"), move |window, cx| crate::overlays::session_ops::resume_known_tab(&b, window, cx))
                } else {
                    let (b, w) = (tid.clone(), w.clone());
                    OM::action(tr!("workspace.menu.stop"), move |window, cx| drop(w.update(cx, |v, cx| v.stop_tabs(vec![b.clone()], window, cx))))
                        .disabled(!model::can_stop(tab))
                };
                let (w5, so) = (w.clone(), stop_others.clone());
                let stop_others_item =
                    OM::action(tr!("workspace.menu.stop_others"), move |window, cx| drop(w5.update(cx, |v, cx| v.stop_tabs(so.clone(), window, cx))))
                        .disabled(stop_others.is_empty());
                let (b, w6, pin) = (tid.clone(), w.clone(), !tab.pinned);
                let pin_item = OM::action(if tab.pinned { tr!("workspace.menu.unpin_tab") } else { tr!("workspace.menu.pin_tab") }, move |_, cx| {
                    drop(w6.update(cx, |v, cx| {
                        v.update_ws(cx, |ws| {
                            ws.set_tab_pinned(&b, pin);
                            vec![]
                        })
                    }))
                });
                vec![
                    pin_item,
                    OM::separator(),
                    run_item,
                    stop_others_item,
                    OM::separator(),
                    OM::action(tr!("workspace.menu.close"), close_one),
                    OM::action(tr!("workspace.menu.close_others"), close_others).disabled(others.is_empty()),
                    OM::action(tr!("workspace.menu.close_right"), close_right).disabled(right.is_empty()),
                    OM::separator(),
                    // Disabled with only one tab: moving it out still gives "one pane, one tab", and the source container would be removed first
                    OM::action(tr!("workspace.menu.move_right"), mv(Dir::V)).disabled(single),
                    OM::action(tr!("workspace.menu.move_down"), mv(Dir::H)).disabled(single),
                    OM::separator(),
                    OM::action(tr!("sidebar.menu.reveal"), move |_, _| {
                        let _ = makit_core::paths::open_path(p1.clone(), true);
                    }),
                    OM::action(tr!("sidebar.menu.copy_path"), move |_, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(p2.clone()));
                        show_toast(tr!("common.copied"), toast::COPY_OK, cx);
                    }),
                    OM::action(tr!("sidebar.menu.copy_resume"), move |_, cx| {
                        if let Some(r) = &resume {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(r.clone()));
                            show_toast(tr!("common.copied"), toast::COPY_OK, cx);
                        }
                    })
                    .disabled(!resume_has),
                ]
            }
        }
    }

    // ---- Rendering ----

    fn render_node(&mut self, node: &LayoutNode, maximized: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match node {
            LayoutNode::Container(c) => self.render_container(c, window, cx),
            LayoutNode::Split(s) => self.render_split(s, maximized, window, cx),
        }
    }

    fn render_split(&mut self, s: &SplitNode, maximized: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let a = self.render_node(&s.a, maximized, window, cx);
        let b = self.render_node(&s.b, maximized, window, cx);
        let theme = cx.theme().clone();
        let id = split_id(s);
        let (ra, rb) = (s.ratio as f32, 1.0 - s.ratio as f32);
        let hot = self.hover_split.as_deref() == Some(id.as_str()) || self.split_drag.as_ref().is_some_and(|d| d.id == id);
        let dir = s.dir;
        // The gap between two cards is the divider (#348). The drag feedback is one crisp accent line centred in the gap (the look of a
        // native resize: a clear line next to the system's resize pointer). While dragging, the line gets a faint glow and the two sides
        // are washed with a light accent tint, like picked-up cards.
        let dragging = self.split_drag.as_ref().is_some_and(|d| d.id == id);
        let band = match dir {
            Dir::V => div().absolute().top(px(PANE_GAP / 2.0)).bottom(px(PANE_GAP / 2.0)).left(relative(ra)).ml(px(-SPLIT_LINE_W / 2.0)).w(px(SPLIT_LINE_W)),
            Dir::H => div().absolute().left(px(PANE_GAP / 2.0)).right(px(PANE_GAP / 2.0)).top(relative(ra)).mt(px(-SPLIT_LINE_W / 2.0)).h(px(SPLIT_LINE_W)),
        }
        .rounded_full()
        .when(hot, |d| d.bg(theme.accent.opacity(SPLIT_LINE_OPACITY)))
        .when(dragging, |d| {
            d.shadow(vec![BoxShadow { color: theme.accent.opacity(0.4), offset: point(px(0.0), px(0.0)), blur_radius: px(8.0), spread_radius: px(0.0) }])
        });
        // A wash over one side of the split (a card, or a whole group of cards), flush with the card edges
        let wash = |wrap: gpui::Div| wrap.p(px(PANE_GAP / 2.0)).child(div().size_full().rounded(px(PANE_RADIUS)).bg(theme.accent.opacity(SPLIT_TINT)));
        let outlines = dragging.then(|| match dir {
            Dir::V => (wash(div().absolute().top_0().left_0().h_full().w(relative(ra))), wash(div().absolute().top_0().right_0().h_full().w(relative(rb)))),
            Dir::H => (wash(div().absolute().top_0().left_0().w_full().h(relative(ra))), wash(div().absolute().bottom_0().left_0().w_full().h(relative(rb)))),
        });
        // Grab box: for a left/right split, 10px wide, starting below the tab strip (in TS the tab strip's z-index is above the divider, so that stretch can't be grabbed);
        // for a top/bottom split, only the 5px above the boundary (the 5px below is covered by the lower pane's tab strip, as in TS)
        let half = (HIT_PX / 2.0) as f32;
        let handle = match dir {
            Dir::V => div().absolute().top(px(TAB_BAR_H + PANE_GAP / 2.0)).bottom_0().left(relative(ra)).ml(px(-half)).w(px(HIT_PX as f32)).cursor_ew_resize(),
            Dir::H => div().absolute().left_0().right_0().top(relative(ra)).mt(px(-half)).h(px(half)).cursor_ns_resize(),
        };
        let (id1, id2, id3) = (id.clone(), id.clone(), id.clone());
        let ratio = s.ratio;
        let handle = handle
            .id(SharedString::from(format!("resizer-{id}")))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let next = if *hovered { Some(id1.clone()) } else { None };
                if *hovered || this.hover_split.as_deref() == Some(id1.as_str()) {
                    this.hover_split = next;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let pos = if dir == Dir::V { ev.position.x } else { ev.position.y };
                    this.split_drag = Some(SplitDragStart { id: id2.clone(), dir, start_pos: f32::from(pos), start_ratio: ratio });
                    cx.set_global(PaneResizing(true));
                    cx.notify();
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_split_drag(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_split_drag(cx)))
            .on_drag(SplitDrag { id: id3 }, |_, _, _, cx| cx.new(|_| gpui::EmptyView));
        let id4 = id.clone();
        let base = div()
            .id(SharedString::from(format!("split-{id}")))
            .relative()
            .flex()
            .size_full()
            .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<SplitDrag>, _, cx| {
                if ev.drag(cx).id != id4 {
                    return;
                }
                let Some(d) = this.split_drag.as_ref().filter(|d| d.id == id4) else { return };
                let (cur, outer) = match d.dir {
                    Dir::V => (ev.event.position.x, ev.bounds.size.width),
                    Dir::H => (ev.event.position.y, ev.bounds.size.height),
                };
                let r = drag_ratio(d.start_ratio, d.start_pos as f64, f64::from(cur), f64::from(outer));
                let id = d.id.clone();
                this.state.update(cx, |s, cx| {
                    s.workspace.set_split_ratio(&id, r);
                    s.workspace_changed(cx);
                });
            }));
        match dir {
            Dir::V => base
                .flex_row()
                .child(div().h_full().w(relative(ra)).min_w_0().overflow_hidden().child(a))
                .child(div().h_full().w(relative(rb)).min_w_0().overflow_hidden().child(b)),
            Dir::H => base
                .flex_col()
                .child(div().w_full().h(relative(ra)).min_h_0().overflow_hidden().child(a))
                .child(div().w_full().h(relative(rb)).min_h_0().overflow_hidden().child(b)),
        }
        .when(!maximized, |d| d.child(band).child(handle))
        .when_some(outlines, |d, (a, b)| d.child(a).child(b))
        .into_any_element()
    }

    fn end_split_drag(&mut self, cx: &mut Context<Self>) {
        if self.split_drag.take().is_some() {
            // Released: terminals run their deferred column reflow right away (#203, see splitter::PaneResizing)
            cx.set_global(PaneResizing(false));
            for t in self.terminals.values() {
                t.view.update(cx, |v, cx| v.flush_resize(cx));
            }
            cx.refresh_windows();
            cx.notify();
        }
    }

    fn render_container(&mut self, c: &ContainerNode, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_terminal(c, window, cx);
        let theme = cx.theme().clone();
        let (is_active, is_max) = {
            let ws = &self.state.read(cx).workspace.state;
            (ws.active_container_id == c.id, ws.maximized_container_id.as_deref() == Some(c.id.as_str()))
        };
        let focused = window.is_window_active();
        let tab_bar = self.render_tab_bar(c, is_active, is_max, focused, &theme, cx);
        let body = self.render_body(c, &theme, window, cx);
        let cid = c.id.clone();
        let (rects, rect_id) = (self.pane_bounds.clone(), c.id.clone());
        // The visible pane is a rounded card (tab strip + body) inside a padded box: the padding of two neighbours adds up to the
        // gap. GPUI cannot clip children to a rounded rect, so the four corners are covered by small gap-coloured shapes.
        let gap_color = theme.bg_soft;
        let corner = move |rot: f32, d: gpui::Div| {
            d.child(
                svg()
                    .path("icons/pane-corner.svg")
                    .size(px(PANE_RADIUS))
                    .text_color(gap_color)
                    .with_transformation(Transformation::rotate(gpui::radians(rot * std::f32::consts::FRAC_PI_2))),
            )
        };
        let card = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .rounded(px(PANE_RADIUS))
            .bg(theme.bg)
            .child(canvas(move |b, _, _| { rects.borrow_mut().insert(rect_id, b); }, |_, _, _, _| {}).absolute().size_full())
            .child(tab_bar)
            .child(body)
            .when(!is_active, |d| d.child(div().absolute().top_0().left_0().size_full().bg(theme.bg_soft.opacity(CARD_DIM))))
            .when_some(self.flash.as_ref().filter(|f| f.container_id == c.id), |d, f| d.child(render_flash(f, &theme)))
            .child(corner(0.0, div().absolute().top_0().left_0()))
            .child(corner(1.0, div().absolute().top_0().right_0()))
            .child(corner(2.0, div().absolute().bottom_0().right_0()))
            .child(corner(3.0, div().absolute().bottom_0().left_0()))
            // A hairline rim over everything, corners included (it is a rounded border quad, drawn after the corner covers): it
            // separates the card from the gap and from its neighbours. It is the same on every pane; focus shows as brightness.
            .child(div().absolute().top_0().left_0().size_full().rounded(px(PANE_RADIUS)).border_1().border_color(theme.fg.opacity(CARD_RIM)));
        div()
            .id(SharedString::from(format!("pane-{}", c.id)))
            .size_full()
            .p(px(PANE_GAP / 2.0))
            .group(SharedString::from(format!("pane-{}", c.id)))
            .child(card)
            .capture_any_mouse_down(cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                this.set_active(&cid, cx);
            }))
            .into_any_element()
    }

    fn render_tab_bar(&mut self, c: &ContainerNode, is_active: bool, is_max: bool, focused: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        // Sidebar collapsed: the top-left pane's tabs start after the corner block (traffic lights + titlebar buttons) that sits over
        // the left end of its strip (#365). Both widths are window px; the card's own left edge is taken off
        let corner_pad = {
            let s = self.state.read(cx);
            if s.prefs.sidebar.collapsed && model::corner_container(&s.workspace.state) == c.id {
                let inset = cx.try_global::<titlebar::CornerInset>().map(|i| i.0).unwrap_or(0.0);
                let left = self.pane_bounds.borrow().get(&c.id).map(|b| f32::from(b.origin.x)).unwrap_or(0.0);
                (inset - left).max(0.0)
            } else {
                0.0
            }
        };
        // The strip holds the pane's working set (#366 §9.2): as many tabs as its width fits (active, pinned and waiting ones always),
        // the rest behind a chip at its end. Drops and the scroll position are worked out among the tabs actually drawn
        let (shown, tucked) = {
            let s = self.state.read(cx);
            let width = self.pane_bounds.borrow().get(&c.id).map(|b| f32::from(b.size.width)).unwrap_or(f32::NAN);
            let avail = width - corner_pad - STRIP_RESERVED_PX;
            let waiting = |t: &model::PaneTab| tab_status(t, t.session_id.as_deref().and_then(|id| s.session(id))) == Some(crate::sidebar::groups::RunState::Waiting);
            tab_strip::working_set(&c.tabs, &c.active_tab_id, &c.tab_history, &waiting, tab_strip::capacity(avail, TAB_SLOT_PX))
        };
        let shown = std::rc::Rc::new(shown);
        let active_pos = shown.iter().position(|&i| c.tabs[i].id == c.active_tab_id);
        // The title is part of the key: it often changes right after a tab opens (the session name arrives), which
        // widens the tab and would leave it half under the actions zone until the user scrolled by hand.
        let scroll_key = match active_pos {
            Some(p) => format!("{}\u{1}{}", c.active_tab_id, self.title_of(&c.tabs[shown[p]], cx)),
            None => c.active_tab_id.clone(),
        };
        let (handle, last) = self.tab_scroll.entry(c.id.clone()).or_insert_with(|| (ScrollHandle::new(), String::new()));
        // Scroll the active tab back into view when it overflows (only when active or its title changes, so we don't fight the user's manual horizontal scroll)
        if *last != scroll_key {
            if let Some(p) = active_pos {
                handle.scroll_to_item(p);
            }
            *last = scroll_key;
        }
        let handle = handle.clone();
        let drop_idx = self.tab_drop.as_ref().filter(|(cid, _)| *cid == c.id).map(|(_, i)| *i);
        let len = c.tabs.len();
        let mut tabs: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(pos, &idx)| {
                let t = &c.tabs[idx];
                let active = t.id == c.active_tab_id;
                let title = self.title_of(t, cx);
                let status = {
                    let s = self.state.read(cx);
                    tab_status(t, t.session_id.as_deref().and_then(|id| s.session(id)))
                };
                // The active tab also names its directory, in a quieter tone (the live one reported by the shell, else the start dir).
                let dir = active.then(|| {
                    let live = self.terminals.get(&t.id).map(|x| x.view.read(cx).cwd()).filter(|d| !d.is_empty());
                    pane_dir_label(&live.unwrap_or_else(|| t.cwd.clone()), &std::env::var("HOME").unwrap_or_default())
                });
                let (before, after) = tab_strip::drop_marker(drop_idx, &shown, pos, len);
                let shown_here = shown.clone();
                let dragging = self.dragging_tab.as_deref() == Some(t.id.as_str());
                let accent_top = active && is_active && focused;
                let (cid, tid) = (c.id.clone(), t.id.clone());
                let this = cx.entity().downgrade();
                let drag = TabDrag { container_id: c.id.clone(), tab_id: t.id.clone(), title: title.clone() };
                let marker = |d: gpui::Div| d.absolute().top(px(2.0)).bottom(px(2.0)).w(px(2.0)).rounded(px(1.0)).bg(theme.accent);
                // Outer box = the hit target (full bar height, also carries the drop markers); the visible tab is the rounded
                // pill inside it, inset 3px top and bottom (#348)
                let pill_group = SharedString::from(format!("tab-pill-{}", t.id));
                div()
                    .id(SharedString::from(format!("tab-{}", t.id)))
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h_full()
                    .px(px(TAB_INSET / 2.0))
                    .py(px(TAB_INSET))
                    .cursor_pointer()
                    .when(dragging, |d| d.opacity(0.4))
                    .when(before, |d| d.child(marker(div()).left(px(-1.0))))
                    .when(after, |d| d.child(marker(div()).right(px(-1.0))))
                    .child(
                        div()
                            .group(pill_group.clone())
                            .relative()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .px(px(10.0))
                            .h_full()
                            .rounded(px(8.0))
                            .text_size(px(12.0))
                            .whitespace_nowrap()
                            // Active = a raised pill: a soft card with a shadow on light themes, a lifted tint on dark ones
                            // (same recipe as the open session in the sidebar). Inactive tabs are plain until hovered.
                            .when(active, |d| {
                                let d = d.text_color(if accent_top { theme.fg } else { theme.fg_muted }).font_weight(FontWeight::MEDIUM);
                                // Focus is shown by colour, not a line: the active tab of the focused pane gets a soft accent tint,
                                // the active tab of any other pane stays neutral.
                                if accent_top {
                                    d.bg(theme.accent.opacity(if theme.light { 0.16 } else { 0.22 }))
                                } else {
                                    d.bg(theme.bg_soft)
                                }
                            })
                            .when(!active, |d| d.text_color(theme.fg_muted).hover(|s| s.bg(theme.fg.opacity(0.07)).text_color(theme.fg)))
                            .child({
                                let (cid, tid) = (cid.clone(), tid.clone());
                                div()
                                    .id(SharedString::from(format!("tab-icon-{}", t.id)))
                                    .text_size(px(9.0))
                                    .opacity(0.7)
                                    .child(kind_icon(t.kind))
                                    .tooltip(crate::tooltip::tip(tr!("workspace.tooltip.locate")))
                                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        cx.stop_propagation();
                                        // Switch to this tab first, then have the sidebar reveal the current session (package B's RevealActive)
                                        this.update_ws(cx, |w| {
                                            w.tab_click(&cid, &tid);
                                            vec![]
                                        });
                                        window.dispatch_action(Box::new(crate::actions::sidebar::RevealActive), cx);
                                    }))
                            })
                            // Pinned tab (#295): a small pin in front of the title
                            .when(t.pinned, |d| {
                                d.child(svg().path("icons/tab-pin.svg").size(px(11.0)).flex_none().text_color(theme.fg_muted))
                            })
                            .child(div().min_w(px(20.0)).max_w(px(if active { 220.0 } else { INACTIVE_TITLE_MAX_PX })).truncate().child(title))
                            .when_some(dir.filter(|d| !d.is_empty()), |d, dir| {
                                d.child(
                                    div()
                                        .max_w(px(150.0))
                                        .truncate()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(theme.fg_muted.opacity(0.75))
                                        .child(dir),
                                )
                            })
                            .when_some(status.filter(|st| crate::sidebar::status_icon::shown(*st)), |d, st| d.child(render_status_icon(st, theme)))
                            .child({
                                let (cid, tid) = (cid.clone(), tid.clone());
                                // The close button is a small round target. Inactive tabs show it only while hovered, which keeps
                                // a row of tabs calm; the space is always reserved so hovering never shifts the title.
                                let hover_bg = theme.fg.opacity(0.12);
                                div()
                                    .id(SharedString::from(format!("tab-close-{}", t.id)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(15.0))
                                    .rounded_full()
                                    .text_size(px(13.0))
                                    .line_height(px(13.0))
                                    .opacity(if active { 0.55 } else { 0.0 })
                                    .when(!active, |d| d.group_hover(pill_group.clone(), |s| s.opacity(0.55)))
                                    .hover(move |s| s.opacity(1.0).bg(hover_bg))
                                    .child("×")
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.close_tab(&cid, &tid, cx);
                                    }))
                            }),
                    )
                    .on_click({
                        let (cid, tid) = (cid.clone(), tid.clone());
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.update_ws(cx, |w| {
                                w.tab_click(&cid, &tid);
                                vec![]
                            });
                        })
                    })
                    // A press on a tab must not arm the strip's window drag (#371); the tab's own drag reorders / splits
                    .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, {
                        let (cid, tid) = (cid.clone(), tid.clone());
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            // Stop here: bubbling to the pane would open the pane menu, whose 「关闭」 (Close) closes the active tab
                            cx.stop_propagation();
                            let (weak, target) = (this.self_weak.clone(), MenuTarget::Tab { cid: cid.clone(), tid: tid.clone() });
                            crate::overlays::show_context_menu(ev.position, window, cx, move |cx| {
                                weak.upgrade().map(|w| w.read(cx).menu_items(&target, cx)).unwrap_or_default()
                            });
                        })
                    })
                    .on_drag(drag, move |d: &TabDrag, _, _, cx| {
                        let id = d.tab_id.clone();
                        let _ = this.update(cx, |v, cx| {
                            v.dragging_tab = Some(id);
                            cx.notify();
                        });
                        dnd::ghost(&d.title, cx)
                    })
                    .on_drag_move({
                        let cid = cid.clone();
                        cx.listener(move |this, ev: &DragMoveEvent<TabDrag>, _, cx| {
                            if !is_tab_drag(DragKind::Tab) || !ev.bounds.contains(&ev.event.position) {
                                return;
                            }
                            let right_half = tab_insert_index(idx, f32::from(ev.event.position.x), f32::from(ev.bounds.origin.x), f32::from(ev.bounds.size.width)) > idx;
                            let i = tab_strip::drop_index(&shown_here, pos, right_half, len);
                            let next = Some((cid.clone(), i));
                            if this.tab_drop != next {
                                this.tab_drop = next;
                                cx.notify();
                            }
                        })
                    })
                    .into_any_element()
            })
            .collect();
        // The tucked tabs: one quiet chip at the end of the strip; its menu lists them by state and switching to one brings it back
        if !tucked.is_empty() {
            use crate::sidebar::groups::{status_label, RunState};
            // 0 running, 1 idle / no process yet, 2 stopped (waiting tabs are never tucked)
            let mut items: Vec<(u8, String, SharedString)> = {
                let s = self.state.read(cx);
                tucked
                    .iter()
                    .map(|&i| {
                        let t = &c.tabs[i];
                        let section = if t.stopped {
                            2
                        } else if tab_status(t, t.session_id.as_deref().and_then(|id| s.session(id))) == Some(RunState::Busy) {
                            0
                        } else {
                            1
                        };
                        (section, t.id.clone(), SharedString::default())
                    })
                    .collect()
            };
            for (k, &i) in tucked.iter().enumerate() {
                items[k].2 = SharedString::from(self.title_of(&c.tabs[i], cx));
            }
            items.sort_by_key(|it| it.0);
            let n = items.len();
            let only_stopped = items.iter().all(|it| it.0 == 2);
            let (chip, tip) = if only_stopped {
                (tr!("workspace.stopped_chip", n = n), tr!("workspace.tooltip.stopped_chip"))
            } else {
                (tr!("workspace.more_chip", n = n), tr!("workspace.tooltip.more_chip"))
            };
            let (cid, weak) = (c.id.clone(), self.self_weak.clone());
            tabs.push(
                div()
                    .id(SharedString::from(format!("tab-tucked-{}", c.id)))
                    .flex()
                    .flex_none()
                    .items_center()
                    .h_full()
                    .px(px(TAB_INSET / 2.0))
                    .py(px(TAB_INSET))
                    .cursor_pointer()
                    .tooltip(crate::tooltip::tip(tip))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .px(px(8.0))
                            .h_full()
                            .rounded(px(8.0))
                            .text_size(px(11.0))
                            .whitespace_nowrap()
                            .text_color(theme.fg_muted)
                            .hover(|s| s.bg(theme.fg.opacity(0.07)).text_color(theme.fg))
                            .child(chip),
                    )
                    // A press here must not arm the strip's window drag (#371), and opens the list instead
                    .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let (items, cid, weak) = (items.clone(), cid.clone(), weak.clone());
                        crate::overlays::show_context_menu(ev.position, window, cx, move |_| {
                            let mut out = Vec::new();
                            let mut section = None;
                            for (sec, tid, title) in items.iter() {
                                if section != Some(*sec) {
                                    section = Some(*sec);
                                    let label = match sec {
                                        0 => status_label::busy(),
                                        1 => status_label::idle(),
                                        _ => status_label::stopped(),
                                    };
                                    out.push(crate::overlays::MenuItem::Header(label.into()));
                                }
                                let (cid, tid, w) = (cid.clone(), tid.clone(), weak.clone());
                                out.push(crate::overlays::MenuItem::action(title.clone(), move |_, cx| {
                                    let _ = w.update(cx, |v, cx| {
                                        v.update_ws(cx, |ws| {
                                            ws.tab_click(&cid, &tid);
                                            vec![]
                                        })
                                    });
                                }));
                            }
                            out
                        });
                    })
                    .into_any_element(),
            );
        }

        let btn = |id: String, icon: &'static str, on: bool, tip: SharedString| {
            let gid = SharedString::from(id.clone());
            div()
                .id(SharedString::from(id))
                .group(gid.clone())
                .flex()
                .items_center()
                .justify_center()
                .px(px(2.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .cursor_pointer()
                // Same as a tab: a press on a button never starts the strip's window drag (#371)
                .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| cx.stop_propagation())
                .hover(|s| s.bg(theme.bg_hover))
                .tooltip(crate::tooltip::tip(tip))
                .child(
                    svg()
                        .path(icon)
                        .size(px(14.0))
                        .text_color(if on { theme.accent } else { theme.fg_muted })
                        .when(!on, |s| s.group_hover(gid, |s| s.text_color(theme.fg))),
                )
        };
        let (c1, c2, c3, c4, c5, c6) = (c.id.clone(), c.id.clone(), c.id.clone(), c.id.clone(), c.id.clone(), c.id.clone());
        let pane_group = SharedString::from(format!("pane-{}", c.id));
        let actions = div()
            .flex()
            .flex_none()
            .gap(px(2.0))
            .ml_auto()
            .items_center()
            // The row is quiet at rest and lights up while the pane is hovered; on a pane without focus it is hidden until then.
            .opacity(if is_active { ACTIONS_REST } else { 0.0 })
            .group_hover(pane_group, |s| s.opacity(1.0))
            .child(btn(format!("btn-new-{}", c.id), "icons/container-new-terminal.svg", false, tr!("workspace.tooltip.new_terminal")).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.new_shell_in(&c1, cx)
                },
            )))
            .child(btn(format!("btn-splitv-{}", c.id), "icons/container-split-v.svg", false, tr!("workspace.tooltip.split_right")).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.split_container(&c2, Dir::V, cx)
                },
            )))
            .child(btn(format!("btn-splith-{}", c.id), "icons/container-split-h.svg", false, tr!("workspace.tooltip.split_down")).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.split_container(&c3, Dir::H, cx)
                },
            )))
            .child(
                btn(
                    format!("btn-max-{}", c.id),
                    if is_max { "icons/container-restore.svg" } else { "icons/container-maximize.svg" },
                    is_max,
                    if is_max { tr!("workspace.tooltip.restore") } else { tr!("workspace.tooltip.maximize") },
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.toggle_maximize_container(&c4, cx)
                })),
            );

        div()
            .id(SharedString::from(format!("tabbar-{}", c.id)))
            .flex()
            .flex_none()
            .gap(px(6.0))
            .h(px(TAB_BAR_H))
            .pr(px(TAB_INSET))
            .overflow_hidden()
            .bg(theme.bg)
            // The strip reads as the card's header: a faint lift over the body colour.
            .child(div().absolute().top_0().left_0().size_full().bg(theme.fg.opacity(CARD_HEADER_LIFT)))
            .child(
                div()
                    .id(SharedString::from(format!("tabs-{}", c.id)))
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .map(|d| if corner_pad > 0.0 { d.pl(gpui::px(corner_pad)) } else { d.pl(px(TAB_INSET / 2.0)) })
                    .overflow_x_scroll()
                    .track_scroll(&handle)
                    .children(tabs),
            )
            .child(actions)
            // Any empty part of the strip (after the last tab, around and between the buttons, the padding) drags the window (#371):
            // the window is not natively movable on macOS (#350), so without this the top row of panes could not move it. Tabs and
            // buttons stop the press themselves, so only a press on bare strip arms the drag.
            .on_mouse_down(MouseButton::Left, |ev: &MouseDownEvent, _, cx| titlebar::arm_window_drag(ev, cx))
            .on_mouse_move(|ev: &MouseMoveEvent, _, cx| titlebar::track_window_drag(ev, cx))
            .on_mouse_up(MouseButton::Left, |_: &MouseUpEvent, _, cx| titlebar::disarm_window_drag(cx))
            // Double-click on empty space opens a new shell (clicks on tabs / buttons already stop_propagation)
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.click_count() == 2 {
                    this.new_shell_in(&c5, cx);
                }
            }))
            .on_mouse_down(MouseButton::Right, {
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let (weak, target) = (this.self_weak.clone(), MenuTarget::Pane { cid: c6.clone() });
                    crate::overlays::show_context_menu(ev.position, window, cx, move |cx| {
                        weak.upgrade().map(|w| w.read(cx).menu_items(&target, cx)).unwrap_or_default()
                    });
                })
            })
            .on_drag_move({
                let cid = c.id.clone();
                cx.listener(move |this, ev: &DragMoveEvent<TabDrag>, _, cx| {
                    // Dragged out of the tab strip: remove the insertion marker
                    if !ev.bounds.contains(&ev.event.position) && this.tab_drop.as_ref().is_some_and(|(c, _)| *c == cid) {
                        this.tab_drop = None;
                        cx.notify();
                    }
                })
            })
            .on_drop({
                let cid = c.id.clone();
                cx.listener(move |this, d: &TabDrag, _, cx| this.on_tab_bar_drop(&cid, d, cx))
            })
            .into_any_element()
    }

    /// What a stopped tab shows (#287): one line and a button. Enter does the same as the button; that key is caught
    /// on the workspace root, which holds focus (`sync_focus`) whenever the active tab has no terminal
    fn render_stopped(&self, tid: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let t2 = tid.to_string();
        div()
            .id(SharedString::from(format!("stopped-{tid}")))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(div().text_color(theme.fg_muted).child(tr!("workspace.stopped.title")))
            .child(
                div()
                    .id(SharedString::from(format!("stopped-resume-{tid}")))
                    .px(px(12.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(theme.border)
                    .text_color(theme.fg)
                    .cursor_pointer()
                    .hover(|d| d.bg(theme.bg_hover))
                    .child(tr!("workspace.stopped.resume"))
                    .on_click(cx.listener(move |_, _: &ClickEvent, window, cx| crate::overlays::session_ops::resume_known_tab(&t2, window, cx))),
            )
            .into_any_element()
    }

    fn render_body(&mut self, c: &ContainerNode, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let _ = window;
        let overlay = self.hover_drop.as_ref().filter(|(cid, _, _)| *cid == c.id).map(|(_, d, s)| overlay_fraction(*d, *s));
        let content: AnyElement = if c.tabs.is_empty() {
            let hint = {
                let s = self.state.read(cx);
                empty_hint::empty_hint(&s.tools, s.sessions.len(), s.loaded, &welcome::key_label("cmd-t"))
            };
            let expanded = self.shortcuts_expanded;
            let on_toggle = cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.shortcuts_expanded = !this.shortcuts_expanded;
                cx.notify();
            });
            welcome::render_welcome(theme, hint, expanded, on_toggle)
        } else {
            self.sync_hybrid(&c.active_tab_id, cx);
            match (self.hybrids.get(&c.active_tab_id), self.terminals.get(&c.active_tab_id)) {
                (Some(h), _) => div().size_full().child(h.clone()).into_any_element(),
                (None, Some(t)) => div().size_full().child(t.view.clone()).into_any_element(),
                (None, None) => match c.tabs.iter().find(|t| t.id == c.active_tab_id).filter(|t| t.stopped) {
                    Some(t) => self.render_stopped(&t.id, theme, cx),
                    None => Empty.into_any_element(),
                },
            }
        };
        let (c1, c2, c3, c4, c5, c6) = (c.id.clone(), c.id.clone(), c.id.clone(), c.id.clone(), c.id.clone(), c.id.clone());
        div()
            .id(SharedString::from(format!("pane-body-{}", c.id)))
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(theme.bg)
            .child(content)
            .children(if c.tabs.is_empty() { None } else { self.recover_pickers.get(&c.active_tab_id).map(|(p, _)| p.clone()) })
            .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<TabDrag>, _, cx| {
                this.on_pane_drag_move(&c1, DragKind::Tab, ev.bounds, ev.event.position, cx)
            }))
            .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<SessionDrag>, _, cx| {
                this.on_pane_drag_move(&c2, DragKind::Session, ev.bounds, ev.event.position, cx)
            }))
            .on_drop(cx.listener(move |this, d: &TabDrag, _, cx| {
                if let Some((dir, side)) = this.drop_zone_of(&c3) {
                    let (src, tid) = (d.container_id.clone(), d.tab_id.clone());
                    let target = c3.clone();
                    this.update_ws(cx, |w| {
                        w.split_with_tab(&src, &tid, &target, dir, side);
                        vec![]
                    });
                }
            }))
            .on_drop(cx.listener(move |this, d: &SessionDrag, window, cx| {
                if let Some((dir, side)) = this.drop_zone_of(&c4) {
                    // #374: dropping a session that is already open (or running in another terminal) must not start a second process for it; go to the open one
                    if let Some(sid) = d.spec.session_id.clone().filter(|sid| !crate::overlays::session_ops::session_is_free_to_open(sid, cx)) {
                        log::info!(target: "session", "drop session {sid}: already open or running, not opening a second tab");
                        window.defer(cx, move |window, cx| crate::overlays::session_ops::open_session(&sid, window, cx));
                        return;
                    }
                    let (target, spec) = (c4.clone(), d.spec.clone());
                    this.update_ws(cx, |w| {
                        w.split_with_session(&target, dir, side, &spec);
                        vec![]
                    });
                }
            }))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| this.on_files_drop(&c5, paths, window, cx)))
            // Right-click: inside a terminal it's the terminal menu's job (packages A / D); here we only handle an empty pane with no terminal (welcome card)
            .when(c.tabs.is_empty(), |d| {
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        let (weak, target) = (this.self_weak.clone(), MenuTarget::Pane { cid: c6.clone() });
                        crate::overlays::show_context_menu(ev.position, window, cx, move |cx| {
                            weak.upgrade().map(|w| w.read(cx).menu_items(&target, cx)).unwrap_or_default()
                        });
                    }),
                )
            })
            .when_some(overlay, |d, (x, y, w, h)| {
                d.child(
                    div()
                        .absolute()
                        .left(relative(x))
                        .top(relative(y))
                        .w(relative(w))
                        .h(relative(h))
                        .opacity(0.18)
                        .bg(theme.accent)
                        .border_2()
                        .border_dashed()
                        .border_color(theme.accent)
                        .rounded(px(2.0)),
                )
            })
            .into_any_element()
    }

    /// Give focus back to the current tab's terminal (used by sidebar Esc; added by sidebar package B): clear "who had it last" so sync_focus gives it again next frame
    /// The current tab's terminal (None if never opened / empty workspace)
    pub fn active_terminal(&self, cx: &App) -> Option<Entity<TerminalView>> {
        let id = self.state.read(cx).workspace.active_tab()?.id.clone();
        self.terminals.get(&id).map(|t| t.view.clone())
    }

    /// The terminal of any tab (not necessarily the active one). A missing-directory notice must be written into **that** panel, not the current pane
    pub fn terminal_for_tab(&self, tab_id: &str) -> Option<Entity<TerminalView>> {
        self.terminals.get(tab_id).map(|t| t.view.clone())
    }

    /// Write into the terminal bound to this session (local session interface, #299). Errors if the session isn't open in a makit tab; never writes elsewhere
    pub fn write_to_session(&self, session_id: &str, bytes: Vec<u8>, cx: &mut Context<Self>) -> Result<(), String> {
        let tab_id = self.state.read(cx).workspace.tab_of_session(session_id).ok_or("session not open in makit")?;
        let view = self.terminals.get(&tab_id).map(|t| t.view.clone()).ok_or("session not open in makit")?;
        view.update(cx, |v, _| v.write_remote(bytes));
        // Make it visible which input was not typed on this keyboard
        crate::overlays::show_toast(ts!("link.toast.remote_input"), crate::overlays::toast::REMOTE_INPUT, cx);
        Ok(())
    }

    /// Screen snapshot of the terminal bound to this session (local session interface, #299)
    pub fn screen_of_session(&self, session_id: &str, cx: &mut Context<Self>) -> Result<makit_core::link::Screen, String> {
        let tab_id = self.state.read(cx).workspace.tab_of_session(session_id).ok_or("session not open in makit")?;
        let view = self.terminals.get(&tab_id).map(|t| t.view.clone()).ok_or("session not open in makit")?;
        Ok(view.read(cx).screen_snapshot())
    }

    /// The current pane's window-space rectangle from the last frame
    pub fn active_pane_bounds(&self, cx: &App) -> Option<gpui::Bounds<Pixels>> {
        let cid = self.state.read(cx).workspace.state.active_container_id.clone();
        self.pane_bounds.borrow().get(&cid).copied()
    }

    pub fn refocus(&mut self, cx: &mut Context<Self>) {
        self.focused_tab = None;
        cx.notify();
    }

    /// When the current tab changes, focus its terminal; also do so when nothing in the window has focus (otherwise all shortcuts break, see below)
    fn sync_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.state.read(cx).workspace.active_tab().map(|t| t.id.clone());
        // "Nothing has focus" must be handled: with no focus GPUI dispatches keys / actions to the root of the dispatch tree, but the root view's
        // on_action sits on a div one level below, out of bubbling reach; on an empty-workspace start (active None, same as the initial value) ⌘T ⌘D did nothing.
        // Don't steal focus when something has it (sidebar / overlay)
        if active == self.focused_tab && window.focused(cx).is_some() {
            return;
        }
        match active.as_ref().and_then(|id| self.terminals.get(id)) {
            Some(t) => t.view.read(cx).focus_handle(cx).focus(window),
            None => self.focus.focus(window),
        }
        // Tab switch: if the ⌘F search bar is still open, its count must not stay on the previous terminal (same as Tauri: switching tabs clears search state)
        if active != self.focused_tab && self.focused_tab.is_some() {
            crate::overlays::search_bar::report_progress(None, cx);
        }
        self.focused_tab = active;
    }
}

/// Tab status icon: same look as the sidebar rows (#245, #290) — one silhouette per state
fn render_status_icon(st: crate::sidebar::groups::RunState, theme: &Theme) -> AnyElement {
    use crate::sidebar::status_icon;
    div().ml(px(2.0)).flex().items_center().child(status_icon::render(st, 11., theme)).into_any_element()
}

/// Flash (#201, enhanced): the target pane's whole border flashes the accent colour, with a card in the middle: a big icon that "pops" (overshoots then
/// bounces back), a halo spreading out and fading, a ⌥⌘N hint at the bottom right. One-shot animations, redrawn per frame only within `FLASH_MS`, zero cost after.
/// The icon sits in a fixed-size cell and only its font size changes while popping, so the card size doesn't jitter
fn render_flash(f: &Flash, theme: &Theme) -> AnyElement {
    const ICON_PX: f32 = 30.0;
    const TILE: f32 = 56.0;
    let ms = Duration::from_millis(flash::FLASH_MS);
    let key = |what: &str| SharedString::from(format!("flash-{what}-{}", f.seq));
    let (accent, shadow_c) = (theme.accent, theme.var("--shadow-strong"));
    // The drop-point card (#349): a soft card on the chrome colour with a tinted icon tile on the left, the pane's name and its
    // shortcut on the right. It used to be a solid accent pill; the accent now only lives in the glow and the pane outline.
    let tint = theme.ansi[flash::GLYPH_ANSI[f.number.unwrap_or(1).clamp(1, 9) - 1]];

    let label = div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(div().truncate().text_size(px(15.0)).line_height(px(20.0)).font_weight(FontWeight::SEMIBOLD).child(f.name.clone()))
        .when_some(f.number, |d, n| d.child(div().text_size(px(11.0)).line_height(px(14.0)).text_color(theme.fg_muted).child(format!("⌥⌘{n}"))));

    let card = div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .max_w(relative(0.8))
        .pl(px(10.0))
        .pr(px(20.0))
        .py(px(10.0))
        .rounded(px(22.0))
        .bg(theme.bg_soft)
        .border_1()
        .border_color(theme.border_strong)
        .text_color(theme.fg)
        .when_some(f.icon, |d, icon| {
            // Every token kind (line icon, text badge, plain text) sits in the same tinted tile
            let icon_el = match flash::icon_kind(icon) {
                flash::IconKind::Glyph(path) => div()
                    .child(svg().path(path).size_full().text_color(tint))
                    .with_animation(key("icon"), Animation::new(ms), |d, t| d.size(px(ICON_PX * flash::punch_scale(t))).opacity((t / 0.12).min(1.0)))
                    .into_any_element(),
                flash::IconKind::Text(txt) => {
                    let base = flash::text_badge_px(flash::badge_units(&txt));
                    div()
                        .font(crate::overlays::style::mono_font())
                        .font_weight(FontWeight::BOLD)
                        .text_color(tint)
                        .child(txt)
                        .with_animation(key("icon"), Animation::new(ms), move |d, t| {
                            let px_size = base * flash::punch_scale(t);
                            d.text_size(px(px_size)).line_height(px(px_size * 1.1)).opacity((t / 0.12).min(1.0))
                        })
                        .into_any_element()
                }
                flash::IconKind::Plain(txt) => div()
                    .child(txt)
                    .with_animation(key("icon"), Animation::new(ms), |d, t| {
                        let px_size = (ICON_PX + 10.0) * flash::punch_scale(t);
                        d.text_size(px(px_size)).line_height(px(px_size)).opacity((t / 0.12).min(1.0))
                    })
                    .into_any_element(),
            };
            d.child(div().flex_none().size(px(TILE)).rounded(px(16.0)).bg(tint.opacity(0.18)).flex().items_center().justify_center().child(icon_el))
        })
        .child(label)
        .with_animation(key("card"), Animation::new(ms), move |d, t| {
            let (spread, alpha) = flash::halo(t);
            let glow = BoxShadow { color: gpui::Hsla { a: alpha, ..accent }, offset: point(px(0.0), px(0.0)), blur_radius: px(spread * 1.4), spread_radius: px(spread) };
            let drop = BoxShadow { color: shadow_c, offset: point(px(0.0), px(6.0)), blur_radius: px(18.0), spread_radius: px(0.0) };
            d.opacity(flash::card_opacity(t)).shadow(vec![glow, drop])
        });

    let ring = div().absolute().inset_0().border_2().border_color(accent).with_animation(key("ring"), Animation::new(ms), |d, t| d.opacity(flash::ring_opacity(t)));
    div()
        .absolute()
        .inset_0()
        .child(ring)
        .child(div().absolute().inset_0().flex().items_center().justify_center().child(card))
        .into_any_element()
}

impl Focusable for WorkspaceView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _stall = crate::stall::section("workspace-render");
        if self.activation_sub.is_none() {
            // Window focus decides whether the active tab's top line is accent (TS's body.window-focused)
            self.activation_sub = Some(cx.observe_window_activation(window, |_, _, cx| cx.notify()));
        }
        // After a drag ends (dropped / cancelled / dragged out of the window), clear all in-drag state: external drags don't always send a clear end event (#175)
        if !cx.has_active_drag() && (self.hover_drop.is_some() || self.tab_drop.is_some() || self.dragging_tab.is_some()) {
            self.hover_drop = None;
            self.tab_drop = None;
            self.dragging_tab = None;
        }
        let ws = self.state.read(cx).workspace.state.clone();
        // When maximized only that one container is drawn (saving layout / paint for hidden panes), but the other panes' current-tab terminals must still run:
        // otherwise after a restart only the maximized pane resumes, and resume tabs in other panes start no process, have no status and no notifications (#226 fix).
        // Those not actually drawn (they won't go through TerminalElement::prepaint -> layout() this frame) fall back to spawning at a default size;
        // the first layout once they're really visible corrects it right away
        for c in collect_containers(&ws.root) {
            self.ensure_terminal(c, window, cx);
            let hidden = ws.maximized_container_id.as_deref().is_some_and(|max_id| max_id != c.id);
            if hidden {
                if let Some(t) = self.terminals.get(&c.active_tab_id) {
                    t.view.update(cx, |v, cx| v.spawn_hidden_fallback(window, cx));
                }
            }
        }
        let content = match ws.maximized_container_id.as_deref().and_then(|id| model::find_container(&ws.root, id)) {
            Some(c) => self.render_container(c, window, cx),
            None => self.render_node(&ws.root, false, window, cx),
        };
        // Also clean up terminals of tabs that were closed / are no longer in the tree (e.g. the tree was changed elsewhere)
        let alive = model::collect_all_tab_ids(&ws.root);
        let dead: Vec<String> = self.terminals.keys().filter(|k| !alive.contains(k)).cloned().collect();
        self.shutdown_tabs(&dead, cx);
        self.tab_scroll.retain(|cid, _| find_container(&ws.root, cid).is_some());
        self.sync_focus(window, cx);
        let size = self.size.clone();
        div()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                // Enter on a stopped tab's page resumes it (#287). Only when the root itself is focused: a terminal
                // or an overlay with focus handles its own keys
                let stopped = this.state.read(cx).workspace.active_tab().filter(|t| t.stopped).map(|t| t.id.clone());
                if let Some(tid) = stopped.filter(|_| ev.keystroke.key == "enter") {
                    crate::overlays::session_ops::resume_known_tab(&tid, window, cx);
                    cx.stop_propagation();
                }
            }))
            .relative()
            .size_full()
            .p(px(PANE_GAP / 2.0))
            .bg(cx.theme().bg_soft)
            .child(canvas(move |b, _, _| size.set(b.size), |_, _, _, _| {}).absolute().size_full())
            .child(content)
    }
}

/// The root view forwards all workspace actions here (the actions are declared in actions::workspace)
pub fn register_actions<V: 'static>(el: gpui::Stateful<gpui::Div>, ws: Entity<WorkspaceView>, cx: &mut Context<V>) -> gpui::Stateful<gpui::Div> {
    let _ = cx;
    macro_rules! fwd {
        ($el:expr, $action:ty, |$w:ident, $cx:ident| $body:expr) => {{
            let ws = ws.clone();
            $el.on_action(move |_: &$action, _window, app| ws.update(app, |$w, $cx| $body))
        }};
    }
    let el = fwd!(el, act::NewTab, |w, cx| w.new_tab(cx));
    let el = fwd!(el, act::CloseTab, |w, cx| w.close_active_tab(cx));
    let el = fwd!(el, act::SplitRight, |w, cx| w.split(Dir::V, cx));
    let el = fwd!(el, act::SplitDown, |w, cx| w.split(Dir::H, cx));
    let el = fwd!(el, act::NextTab, |w, cx| w.cycle_tab(1, cx));
    let el = fwd!(el, act::PrevTab, |w, cx| w.cycle_tab(-1, cx));
    let el = fwd!(el, act::ToggleMaximize, |w, cx| w.toggle_maximize(cx));
    let el = fwd!(el, act::ActivateTab1, |w, cx| w.activate_nth_tab(0, cx));
    let el = fwd!(el, act::ActivateTab2, |w, cx| w.activate_nth_tab(1, cx));
    let el = fwd!(el, act::ActivateTab3, |w, cx| w.activate_nth_tab(2, cx));
    let el = fwd!(el, act::ActivateTab4, |w, cx| w.activate_nth_tab(3, cx));
    let el = fwd!(el, act::ActivateTab5, |w, cx| w.activate_nth_tab(4, cx));
    let el = fwd!(el, act::ActivateTab6, |w, cx| w.activate_nth_tab(5, cx));
    let el = fwd!(el, act::ActivateTab7, |w, cx| w.activate_nth_tab(6, cx));
    let el = fwd!(el, act::ActivateTab8, |w, cx| w.activate_nth_tab(7, cx));
    let el = fwd!(el, act::ActivateTab9, |w, cx| w.activate_nth_tab(8, cx));
    let el = fwd!(el, act::FocusPane1, |w, cx| w.focus_nth_pane(0, cx));
    let el = fwd!(el, act::FocusPane2, |w, cx| w.focus_nth_pane(1, cx));
    let el = fwd!(el, act::FocusPane3, |w, cx| w.focus_nth_pane(2, cx));
    let el = fwd!(el, act::FocusPane4, |w, cx| w.focus_nth_pane(3, cx));
    let el = fwd!(el, act::FocusPane5, |w, cx| w.focus_nth_pane(4, cx));
    let el = fwd!(el, act::FocusPane6, |w, cx| w.focus_nth_pane(5, cx));
    let el = fwd!(el, act::FocusPane7, |w, cx| w.focus_nth_pane(6, cx));
    let el = fwd!(el, act::FocusPane8, |w, cx| w.focus_nth_pane(7, cx));
    let el = fwd!(el, act::FocusPane9, |w, cx| w.focus_nth_pane(8, cx));
    let el = fwd!(el, act::FocusPaneLeft, |w, cx| w.focus_pane_dir(Direction::Left, cx));
    let el = fwd!(el, act::FocusPaneRight, |w, cx| w.focus_pane_dir(Direction::Right, cx));
    let el = fwd!(el, act::FocusPaneUp, |w, cx| w.focus_pane_dir(Direction::Up, cx));
    fwd!(el, act::FocusPaneDown, |w, cx| w.focus_pane_dir(Direction::Down, cx))
}
