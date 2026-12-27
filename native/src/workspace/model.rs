//! Workspace model: a recursive split tree (ported from `src/workspace-types.ts` + `src/useWorkspace.ts`).
//!
//! - The data shape matches the TS version; the serde JSON is the localStorage `makit-workspace` format,
//!   so layouts saved by the Tauri version import as is.
//! - Tree operations are pure functions (`find_container` / `close_tab` / `layout_tree` / `find_nearest_container` ...);
//!   `Workspace` turns the useWorkspace handlers into methods, and every change goes through `normalize` and maintains the activation stack --
//!   the same reason the TS version funneled everything through the setWorkspace exit (see the comment on `normalize`).
//! - Doesn't touch terminals: closing a tab returns the closed tab id; the caller (workspace view) kills the matching PTY.
//!
//! Why test separately: the maximize state, activation stack and tabHistory invariants were each broken by 4 paths in the TS version;
//! wrong in the UI means "keyboard input goes into an invisible pane" and "after closing a tab focus jumps somewhere odd".
//! The cases in `scripts/test-workspace-invariant.ts` / `test-resume-tab.ts` / `test-context-menu.ts` (tabsToClose) /
//! `test-tree-nav.ts` (openedOrder) are ported one by one into the tests below.

use crate::ts;
use serde::{Deserialize, Serialize};

// ---------- Data shape ----------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TabKind {
    Resume,
    New,
    Shell,
}

/// A tab. `id` is the PTY id (env var `MAKIT_PTY_ID`) and stays the same once persisted.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaneTab {
    pub id: String,
    pub kind: TabKind,
    pub cwd: String,
    /// Command typed into the shell after startup. Spawning the PTY looks **only at this**, not at kind
    pub init_command: Option<String>,
    pub session_id: Option<String>,
    pub session_short_id: Option<String>,
    pub label: String,
    /// Stopped by the user (#287): the process is gone but the tab keeps its place; it starts again only when the
    /// user resumes it. Stored, so a restart keeps it stopped. Old saves don't have it (= running).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    /// Pinned to the front of its pane's tab bar (#295). Pinned tabs always come first, in the order they were pinned
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ContainerNode {
    pub id: String,
    pub tabs: Vec<PaneTab>,
    pub active_tab_id: String,
    #[serde(default)]
    pub tab_history: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// Top/bottom split (a on top)
    #[serde(rename = "h")]
    H,
    /// Left/right split (a on the left)
    #[serde(rename = "v")]
    V,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SplitNode {
    pub dir: Dir,
    pub ratio: f64,
    pub a: Box<LayoutNode>,
    pub b: Box<LayoutNode>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LayoutNode {
    Container(ContainerNode),
    Split(SplitNode),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceState {
    pub root: LayoutNode,
    pub active_container_id: String,
    /// When set, that container fills the workspace and the others are hidden; cleared automatically if the container disappears
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximized_container_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseScope {
    Others,
    Right,
}

/// Tab spec for opening a session from the sidebar / ⌘K (the spec of `handleSplitWithSession` / `handleDropSession`)
#[derive(Clone, Debug, PartialEq)]
pub struct TabSpec {
    pub kind: TabKind,
    pub cwd: String,
    pub init_command: Option<String>,
    pub session_id: Option<String>,
    pub session_short_id: Option<String>,
}

// ---------- ID generation: `c_` / `t_` + base36 millisecond timestamp + 4 random chars ----------

fn base36(mut n: u64) -> String {
    const D: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while n > 0 {
        out.push(D[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

fn make_id(prefix: &str) -> String {
    use std::sync::Mutex;
    // (last millisecond, start point for this millisecond, how many made in this millisecond so far)
    static LAST: Mutex<(u64, u64, u64)> = Mutex::new((u64::MAX, 0, 0));
    const SPACE: u64 = 36 * 36 * 36 * 36;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    // The 4 "random" chars = a random start point per millisecond + the sequence number within it (mod 36⁴).
    // It used to be (time ^ seq) through xorshift, then mod 36 per byte: not injective, so 500 ids in one millisecond in a 36⁴ space
    // had about a 7% birthday collision (parallel tests squeeze more ids into one millisecond; that's where the flaky failures came from).
    // Start + seq never repeats within a millisecond (unless all 36⁴ are used); across processes the random start and pid spread them.
    // The timestamp must be read inside the lock and must not go backwards: read outside, thread A gets 100ms, thread B gets 101ms and takes the lock first,
    // then A comes in and restarts the 100ms sequence at 0 -- colliding with ids A made earlier at 100ms (the second cause of the flaky parallel failures)
    let (ms, n) = {
        let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let ms = if g.0 != u64::MAX && now < g.0 { g.0 } else { now };
        if g.0 != ms {
            let mut x = ms ^ (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (&now as *const _ as u64);
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *g = (ms, x % SPACE, 0);
        }
        let n = (g.1 + g.2) % SPACE;
        g.2 += 1;
        (ms, n)
    };
    let rand4: String = (0..4).rev().map(|i| base36((n / 36u64.pow(i)) % 36)).collect();
    format!("{prefix}{}{rand4}", base36(ms))
}

pub fn make_container_id() -> String {
    make_id("c_")
}

pub fn make_tab_id() -> String {
    make_id("t_")
}

// ---------- Tree operations ----------

pub fn empty_container(id: String) -> ContainerNode {
    ContainerNode { id, tabs: Vec::new(), active_tab_id: String::new(), tab_history: Vec::new() }
}

pub fn default_workspace() -> WorkspaceState {
    let id = make_container_id();
    WorkspaceState {
        root: LayoutNode::Container(empty_container(id.clone())),
        active_container_id: id,
        maximized_container_id: None,
    }
}

pub fn find_container<'a>(node: &'a LayoutNode, id: &str) -> Option<&'a ContainerNode> {
    match node {
        LayoutNode::Container(c) => (c.id == id).then_some(c),
        LayoutNode::Split(s) => find_container(&s.a, id).or_else(|| find_container(&s.b, id)),
    }
}

pub fn find_container_mut<'a>(node: &'a mut LayoutNode, id: &str) -> Option<&'a mut ContainerNode> {
    match node {
        LayoutNode::Container(c) => (c.id == id).then_some(c),
        LayoutNode::Split(s) => {
            if find_container(&s.a, id).is_some() {
                find_container_mut(&mut s.a, id)
            } else {
                find_container_mut(&mut s.b, id)
            }
        }
    }
}

/// All containers, a before b (= left/top before right/bottom on screen)
pub fn collect_containers(node: &LayoutNode) -> Vec<&ContainerNode> {
    fn walk<'a>(n: &'a LayoutNode, out: &mut Vec<&'a ContainerNode>) {
        match n {
            LayoutNode::Container(c) => out.push(c),
            LayoutNode::Split(s) => {
                walk(&s.a, out);
                walk(&s.b, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(node, &mut out);
    out
}

pub fn collect_all_tab_ids(node: &LayoutNode) -> Vec<String> {
    collect_containers(node).iter().flat_map(|c| c.tabs.iter().map(|t| t.id.clone())).collect()
}

/// The one invariant of the maximize state: **"what I'm looking at" must equal "where keyboard input goes"**.
///
/// maximized decides who fills the view (the rest hidden); active decides who gets keyboard input -- when they differ you get "operating an
/// invisible pane". The TS version had 4 paths each breaking this, so it is enforced at the exit (every `Workspace` method ends here).
///
/// The two steps must not be swapped: closing "the last tab of the maximized container" removes the container and
/// moves active to another container at once; the right behavior then is to leave maximize (1), not maximize where focus landed (2).
pub fn normalize(ws: &mut WorkspaceState) {
    let Some(max_id) = ws.maximized_container_id.clone() else { return };
    // (1) The maximized container no longer exists -> leave maximize
    if find_container(&ws.root, &max_id).is_none() {
        ws.maximized_container_id = None;
        return;
    }
    // (2) Focus moved to another container -> maximize follows focus; if focus is on a nonexistent id, leave maximize
    if max_id != ws.active_container_id {
        ws.maximized_container_id =
            find_container(&ws.root, &ws.active_container_id).map(|_| ws.active_container_id.clone());
    }
}

/// The command typed to resume an existing session. **Built only here** (a test scans the sources; building it elsewhere fails). `permission_mode` (#D-2168, claude
/// only; callers pass it only after checking the tool is claude) is **appended after the session id** -- when `pty_prep.rs` parses
/// `init_command` it takes the word after `"claude -r "` up to the first space as the id, so options must come after the id, not before
pub fn resume_cmd(session_id: &str, tool: Option<&str>, permission_mode: Option<&str>) -> String {
    match tool {
        Some("codex") => format!("codex resume {session_id}"),
        Some("opencode") => makit_core::opencode::resume_command(session_id),
        _ => match permission_mode {
            Some(mode) => format!("claude -r {session_id} --permission-mode {mode}"),
            None => format!("claude -r {session_id}"),
        },
    }
}

/// initCommand of a resume tab. The leading clear keeps the shell's own banner from staying above the session
pub fn resume_init_command(session_id: &str, tool: Option<&str>, permission_mode: Option<&str>) -> String {
    format!("clear && {}", resume_cmd(session_id, tool, permission_mode))
}

/// initCommand for a new AI session (`openNewSession`). With a first message it becomes `claude '<text>'` (single-quote escaped,
/// same [`crate::terminal::drop_paths::quote_for_shell`] as dropped paths): the session is written to disk at once, no waiting for a first message (#299).
/// `permission_mode` (#D-2168, claude only; callers pass it only after checking the tool is claude) goes before the first message, matching
/// "options first, positional args last" in the `claude --help` examples
pub fn new_session_command(tool: Option<&str>, text: Option<&str>, permission_mode: Option<&str>) -> String {
    new_session_command_with_id(tool, text, permission_mode, None)
}

/// Whether `s` is a uuid in the lower-case hyphenated form (8-4-4-4-12). The id of a session started for the brain is typed into a
/// shell, so only this shape is let through.
pub fn is_session_uuid(s: &str) -> bool {
    s.len() == 36 && s.split('-').map(str::len).eq([8, 4, 4, 4, 12]) && s.chars().all(|c| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// [`new_session_command`] for a claude session that must take the given id (`claude --session-id <uuid>`, #344), so whoever asked
/// for it knows the id before the tool has written anything. Ignored for other tools and for anything that is not a uuid.
pub fn new_session_command_with_id(tool: Option<&str>, text: Option<&str>, permission_mode: Option<&str>, session_id: Option<&str>) -> String {
    let tool = tool.unwrap_or("claude");
    let tool = match session_id.filter(|id| tool == "claude" && is_session_uuid(id)) {
        Some(id) => format!("{tool} --session-id {id}"),
        None => tool.into(),
    };
    let tool = match permission_mode {
        Some(mode) => format!("{tool} --permission-mode {mode}"),
        None => tool,
    };
    match text {
        Some(t) => format!("{tool} {}", crate::terminal::drop_paths::quote_for_shell(t)),
        None => tool,
    }
}

/// Upgrade a shell / new tab to a resume tab (the user typed claude in a plain shell and the backend recognized the session from the pid file).
/// **initCommand must be written along with it** (see the comment on the same-named function in workspace-types.ts); when the session's start directory is known, cwd uses it (#190).
pub fn bind_session_to_pane_tab(t: &PaneTab, session_id: &str, short_id: &str, label: Option<&str>, session_cwd: Option<&str>) -> PaneTab {
    PaneTab {
        kind: TabKind::Resume,
        session_id: Some(session_id.into()),
        session_short_id: Some(short_id.into()),
        cwd: session_cwd.filter(|c| !c.is_empty()).map(String::from).unwrap_or_else(|| t.cwd.clone()),
        init_command: Some(resume_init_command(session_id, None, None)),
        label: match label {
            Some(l) if !l.trim().is_empty() => l.to_string(),
            _ => format!("[{short_id}]"),
        },
        ..t.clone()
    }
}

/// Fix bad tabs in saved state: kind=resume with a sessionId but no initCommand. Runs once when reading persisted state.
/// Returns whether anything changed.
pub fn repair_resume_tabs(ws: &mut WorkspaceState) -> bool {
    fn fix(n: &mut LayoutNode, changed: &mut bool) {
        match n {
            LayoutNode::Container(c) => {
                for t in &mut c.tabs {
                    if t.kind == TabKind::Resume && t.init_command.is_none() {
                        if let Some(sid) = t.session_id.clone().filter(|s| !s.is_empty()) {
                            t.init_command = Some(resume_init_command(&sid, None, None));
                            *changed = true;
                        }
                    }
                }
            }
            LayoutNode::Split(s) => {
                fix(&mut s.a, changed);
                fix(&mut s.b, changed);
            }
        }
    }
    let mut changed = false;
    fix(&mut ws.root, &mut changed);
    changed
}

/// #374: saved state can bind one session to several tabs (a split / drag used to open a second tab for a session that already had one). Restoring them as
/// they are starts one `claude -r` per tab, all writing the same transcript. Keep the first tab (spatial order) as it is and mark the others stopped:
/// no process starts for them, and no tab is removed, so nothing the user wanted to keep is lost. Returns how many tabs were marked.
pub fn stop_duplicate_session_tabs(ws: &mut WorkspaceState) -> usize {
    // The tab that keeps running is the first one (spatial order) that is not already stopped: a stopped first tab must not
    // cost a live second tab its process.
    let mut keeper: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for c in collect_containers(&ws.root) {
        for t in &c.tabs {
            if let Some(sid) = t.session_id.as_deref().filter(|s| !s.is_empty()) {
                if !t.stopped {
                    keeper.entry(sid.to_string()).or_insert_with(|| t.id.clone());
                }
            }
        }
    }
    fn walk(n: &mut LayoutNode, keeper: &std::collections::HashMap<String, String>, marked: &mut usize) {
        match n {
            LayoutNode::Container(c) => {
                for t in &mut c.tabs {
                    let Some(sid) = t.session_id.as_deref().filter(|s| !s.is_empty()) else { continue };
                    if !t.stopped && keeper.get(sid).is_some_and(|k| *k != t.id) {
                        t.stopped = true;
                        *marked += 1;
                    }
                }
            }
            LayoutNode::Split(s) => {
                walk(&mut s.a, keeper, marked);
                walk(&mut s.b, keeper, marked);
            }
        }
    }
    let mut marked = 0;
    walk(&mut ws.root, &keeper, &mut marked);
    marked
}

/// #287: a tab can be stopped when it has a session to resume and is not stopped already
pub fn can_stop(t: &PaneTab) -> bool {
    t.session_id.is_some() && !t.stopped
}

/// #287: stopping a session that is in the middle of something (working, or waiting on the user) asks first;
/// an idle one stops at once
pub fn stop_needs_confirm(rs: crate::sidebar::groups::RunState) -> bool {
    use crate::sidebar::groups::RunState;
    matches!(rs, RunState::Busy | RunState::Waiting)
}

/// #287 "Stop other tabs": the stoppable tabs of this pane other than the right-clicked one (empty if it's gone)
pub fn tabs_to_stop(tabs: &[PaneTab], anchor_id: &str) -> Vec<String> {
    if !tabs.iter().any(|t| t.id == anchor_id) {
        return Vec::new();
    }
    tabs.iter().filter(|t| t.id != anchor_id && can_stop(t)).map(|t| t.id.clone()).collect()
}

/// #295: where a tab may land in `tabs` (which doesn't contain it): pinned tabs stay inside the pinned block at the
/// front, the others stay behind it
pub fn clamp_tab_index(tabs: &[PaneTab], pinned: bool, idx: usize) -> usize {
    let pinned_count = tabs.iter().filter(|t| t.pinned).count();
    if pinned { idx.min(pinned_count) } else { idx.clamp(pinned_count, tabs.len()) }
}

/// Which tabs "Close others" / "Close to the right" closes (display order). The anchor is **the right-clicked tab**; empty if the anchor is not found.
pub fn tabs_to_close(tabs: &[PaneTab], anchor_id: &str, scope: CloseScope) -> Vec<String> {
    let Some(idx) = tabs.iter().position(|t| t.id == anchor_id) else { return Vec::new() };
    match scope {
        // Pinned tabs are left alone by both (#295)
        CloseScope::Others => tabs.iter().filter(|t| t.id != anchor_id && !t.pinned).map(|t| t.id.clone()).collect(),
        CloseScope::Right => tabs[idx + 1..].iter().filter(|t| !t.pinned).map(|t| t.id.clone()).collect(),
    }
}

/// Order of the "Open" section: ids of all sessions open in tabs, in on-screen spatial order (a before b), deduplicated
pub fn opened_order(ws: &WorkspaceState) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in collect_containers(&ws.root) {
        for t in &c.tabs {
            if t.kind != TabKind::Resume {
                continue;
            }
            let Some(sid) = &t.session_id else { continue };
            if !out.contains(sid) {
                out.push(sid.clone());
            }
        }
    }
    out
}

/// Remove a container; a split left with one side is replaced by that side. Returns None if the whole tree is emptied
pub fn remove_container(node: LayoutNode, id: &str) -> Option<LayoutNode> {
    match node {
        LayoutNode::Container(c) => (c.id != id).then_some(LayoutNode::Container(c)),
        LayoutNode::Split(s) => {
            let SplitNode { dir, ratio, a, b } = s;
            match (remove_container(*a, id), remove_container(*b, id)) {
                (Some(a), Some(b)) => Some(LayoutNode::Split(SplitNode { dir, ratio, a: Box::new(a), b: Box::new(b) })),
                (Some(x), None) | (None, Some(x)) => Some(x),
                (None, None) => None,
            }
        }
    }
}

/// Replace the container `id` with `f(it)` (used to wrap it in a new split)
pub fn replace_container(node: LayoutNode, id: &str, f: &mut dyn FnMut(ContainerNode) -> LayoutNode) -> LayoutNode {
    match node {
        LayoutNode::Container(c) if c.id == id => f(c),
        LayoutNode::Container(c) => LayoutNode::Container(c),
        LayoutNode::Split(s) => LayoutNode::Split(SplitNode {
            dir: s.dir,
            ratio: s.ratio,
            a: Box::new(replace_container(*s.a, id, f)),
            b: Box::new(replace_container(*s.b, id, f)),
        }),
    }
}

/// The pane that sits in the window's top-left corner: the maximized one when there is one, otherwise the leaf reached by always
/// taking the first child (the left of a left/right split, the top of a top/bottom split). With the sidebar collapsed its tab strip
/// shares the top row with the traffic lights and the titlebar buttons, so it leaves room for them (#365).
pub fn corner_container(ws: &WorkspaceState) -> &str {
    match ws.maximized_container_id.as_deref() {
        Some(id) if find_container(&ws.root, id).is_some() => id,
        _ => first_container_id(&ws.root),
    }
}

fn first_container_id(node: &LayoutNode) -> &str {
    match node {
        LayoutNode::Container(c) => &c.id,
        LayoutNode::Split(s) => first_container_id(&s.a),
    }
}

/// A split's id: `split-<first container of subtree a>-<first container of subtree b>` (same as layout_tree)
pub fn split_id(s: &SplitNode) -> String {
    format!("split-{}-{}", first_container_id(&s.a), first_container_id(&s.b))
}

pub fn set_split_ratio(node: &mut LayoutNode, split: &str, ratio: f64) -> bool {
    match node {
        LayoutNode::Container(_) => false,
        LayoutNode::Split(s) => {
            if split_id(s) == split {
                s.ratio = ratio;
                return true;
            }
            set_split_ratio(&mut s.a, split, ratio) || set_split_ratio(&mut s.b, split, ratio)
        }
    }
}

// ---------- Layout rects ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SplitInfo {
    pub id: String,
    pub dir: Dir,
    /// The divider itself (RESIZER_PX = 0, so its width or height is 0)
    pub rect: Rect,
    /// The whole area this split covers (dragging converts to a ratio against it)
    pub outer_rect: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutResult {
    /// container id -> rect, in on-screen spatial order (a before b). The order matters: geometric navigation ties go to the first one
    pub containers: Vec<(String, Rect)>,
    pub splits: Vec<SplitInfo>,
}

const RESIZER_PX: f64 = 0.0;

pub fn layout_tree(node: &LayoutNode, rect: Rect) -> LayoutResult {
    match node {
        LayoutNode::Container(c) => {
            let mut r = LayoutResult::default();
            r.containers.push((c.id.clone(), rect));
            r
        }
        LayoutNode::Split(s) => {
            let (a_rect, b_rect, split_rect) = if s.dir == Dir::V {
                let usable = (rect.width - RESIZER_PX).max(0.0);
                let aw = usable * s.ratio;
                (
                    Rect { width: aw, ..rect },
                    Rect { x: rect.x + aw + RESIZER_PX, width: usable - aw, ..rect },
                    Rect { x: rect.x + aw, width: RESIZER_PX, ..rect },
                )
            } else {
                let usable = (rect.height - RESIZER_PX).max(0.0);
                let ah = usable * s.ratio;
                (
                    Rect { height: ah, ..rect },
                    Rect { y: rect.y + ah + RESIZER_PX, height: usable - ah, ..rect },
                    Rect { y: rect.y + ah, height: RESIZER_PX, ..rect },
                )
            };
            let mut a = layout_tree(&s.a, a_rect);
            let b = layout_tree(&s.b, b_rect);
            a.containers.extend(b.containers);
            a.splits.extend(b.splits);
            a.splits.push(SplitInfo { id: split_id(s), dir: s.dir, rect: split_rect, outer_rect: rect });
            a
        }
    }
}

/// Geometric directional navigation (⌥⌘ arrow keys): direction judged by center points; overlap on the perpendicular axis wins, then edge distance.
/// Algorithm follows bonsplit's findBestNeighbor (same as the TS version).
impl LayoutResult {
    pub fn rect(&self, id: &str) -> Option<Rect> {
        self.containers.iter().find(|(c, _)| c == id).map(|(_, r)| *r)
    }
}

pub fn find_nearest_container(layout: &LayoutResult, active_id: &str, dir: Direction) -> Option<String> {
    let cur = &layout.rect(active_id)?;
    let (cx, cy) = (cur.x + cur.width / 2.0, cur.y + cur.height / 2.0);
    let mut best: Option<(bool, f64, &String)> = None;
    for (id, r) in layout.containers.iter() {
        if id == active_id {
            continue;
        }
        let (ox, oy) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
        let in_dir = match dir {
            Direction::Left => ox < cx,
            Direction::Right => ox > cx,
            Direction::Up => oy < cy,
            Direction::Down => oy > cy,
        };
        if !in_dir {
            continue;
        }
        let (overlap, distance) = match dir {
            Direction::Left | Direction::Right => (
                ((cur.y + cur.height).min(r.y + r.height) - cur.y.max(r.y)).max(0.0),
                if dir == Direction::Left { cur.x - (r.x + r.width) } else { r.x - (cur.x + cur.width) },
            ),
            Direction::Up | Direction::Down => (
                ((cur.x + cur.width).min(r.x + r.width) - cur.x.max(r.x)).max(0.0),
                if dir == Direction::Up { cur.y - (r.y + r.height) } else { r.y - (cur.y + cur.height) },
            ),
        };
        let cand = (overlap > 0.0, distance, id);
        best = match best {
            None => Some(cand),
            Some(b) => {
                // Overlap wins; if equal, smaller distance wins; if still equal, keep the first seen (the TS sort is stable)
                let better = (cand.0 && !b.0) || (cand.0 == b.0 && cand.1 < b.1);
                Some(if better { cand } else { b })
            }
        };
    }
    best.map(|(_, _, id)| id.clone())
}

// ---------- Old format migration (localStorage `makit-open-tabs`) ----------

fn flatten_old_pane_tree(node: &serde_json::Value, panes: &[serde_json::Value]) -> LayoutNode {
    let s = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).map(String::from);
    match node.get("kind").and_then(|k| k.as_str()) {
        Some("leaf") => {
            let pane_id = s(node, "paneId").unwrap_or_default();
            let tab = match panes.iter().find(|p| s(p, "paneId").as_deref() == Some(pane_id.as_str())) {
                Some(p) => {
                    let short = s(p, "sessionShortId");
                    PaneTab {
                        id: pane_id.clone(),
                        kind: serde_json::from_value(p.get("kind").cloned().unwrap_or_default()).unwrap_or(TabKind::Shell),
                        cwd: s(p, "cwd").unwrap_or_default(),
                        init_command: s(p, "initCommand"),
                        session_id: s(p, "sessionId"),
                        label: short.as_ref().map(|x| format!("[{x}]")).unwrap_or_default(),
                        session_short_id: short,
                        stopped: false, pinned: false,
                    }
                }
                None => PaneTab {
                    id: pane_id.clone(),
                    kind: TabKind::Shell,
                    cwd: "/".into(),
                    init_command: None,
                    session_id: None,
                    session_short_id: None,
                    label: String::new(),
                    stopped: false, pinned: false,
                },
            };
            LayoutNode::Container(ContainerNode {
                id: make_container_id(),
                active_tab_id: tab.id.clone(),
                tabs: vec![tab],
                tab_history: Vec::new(),
            })
        }
        Some("split") => LayoutNode::Split(SplitNode {
            dir: if node.get("dir").and_then(|d| d.as_str()) == Some("h") { Dir::H } else { Dir::V },
            ratio: node.get("ratio").and_then(|r| r.as_f64()).unwrap_or(0.5),
            a: Box::new(flatten_old_pane_tree(node.get("a").unwrap_or(&serde_json::Value::Null), panes)),
            b: Box::new(flatten_old_pane_tree(node.get("b").unwrap_or(&serde_json::Value::Null), panes)),
        }),
        _ => LayoutNode::Container(empty_container(make_container_id())),
    }
}

/// Old `makit-open-tabs` (one pane tree per top-level tab) -> new format; multiple old tabs are laid out side by side
pub fn migrate_workspace(old_tabs: &[serde_json::Value]) -> WorkspaceState {
    let tree = |t: &serde_json::Value| {
        let panes: Vec<serde_json::Value> = t.get("panes").and_then(|p| p.as_array()).cloned().unwrap_or_default();
        flatten_old_pane_tree(t.get("root").unwrap_or(&serde_json::Value::Null), &panes)
    };
    match old_tabs {
        [] => default_workspace(),
        [t] => {
            let root = tree(t);
            let active_pane = t.get("activePaneId").and_then(|x| x.as_str()).unwrap_or("");
            let cs = collect_containers(&root);
            let active = cs
                .iter()
                .find(|c| c.tabs.iter().any(|tab| tab.id == active_pane))
                .or(cs.first())
                .map(|c| c.id.clone())
                .unwrap_or_default();
            WorkspaceState { root, active_container_id: active, maximized_container_id: None }
        }
        [first, rest @ ..] => {
            let mut combined = tree(first);
            for (i, t) in rest.iter().enumerate() {
                let i = (i + 1) as f64;
                combined = LayoutNode::Split(SplitNode { dir: Dir::V, ratio: i / (i + 1.0), a: Box::new(combined), b: Box::new(tree(t)) });
            }
            let active = collect_containers(&combined).first().map(|c| c.id.clone()).unwrap_or_default();
            WorkspaceState { root: combined, active_container_id: active, maximized_container_id: None }
        }
    }
}

/// Read the persisted layout: new-format JSON first, then the old `makit-open-tabs`; if neither exists / both are broken, the default layout.
/// After reading, repair then normalize (same as useWorkspace's initial value).
pub fn load_workspace(workspace_json: Option<&str>, old_open_tabs_json: Option<&str>) -> WorkspaceState {
    let mut ws = workspace_json
        .and_then(|s| serde_json::from_str::<WorkspaceState>(s).ok())
        .or_else(|| {
            let old: Vec<serde_json::Value> = serde_json::from_str(old_open_tabs_json?).ok()?;
            (!old.is_empty()).then(|| migrate_workspace(&old))
        })
        .unwrap_or_else(default_workspace);
    repair_resume_tabs(&mut ws);
    stop_duplicate_session_tabs(&mut ws);
    normalize(&mut ws);
    ws
}

// ---------- Workspace: the useWorkspace handlers ----------

/// Result of opening a session: if already open, switch to it (no duplicate); otherwise a new tab was opened
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opened {
    Existing { container_id: String, tab_id: String },
    New { tab_id: String },
}

/// Workspace with an activation stack. All changes go through these methods, each ending in `settle()` (normalize + activation stack).
#[derive(Clone, Debug)]
pub struct Workspace {
    pub state: WorkspaceState,
    /// Container activation stack: closing the current container returns to the most recently activated one
    activation: Vec<String>,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new(default_workspace())
    }
}

impl Workspace {
    pub fn new(mut state: WorkspaceState) -> Self {
        normalize(&mut state);
        let mut ws = Self { state, activation: Vec::new() };
        ws.push_activation();
        ws
    }

    fn push_activation(&mut self) {
        let id = self.state.active_container_id.clone();
        if id.is_empty() {
            return;
        }
        if self.activation.last() != Some(&id) {
            self.activation.retain(|x| *x != id);
            self.activation.push(id);
        }
    }

    fn settle(&mut self) {
        normalize(&mut self.state);
        self.push_activation();
    }

    fn pick_next_container(&self, closed_id: &str) -> String {
        let cs = collect_containers(&self.state.root);
        for id in self.activation.iter().rev() {
            if id != closed_id && cs.iter().any(|c| c.id == *id) {
                return id.clone();
            }
        }
        cs.first().map(|c| c.id.clone()).unwrap_or_default()
    }

    /// #295: pin a tab (it moves to the end of the pinned block at the front of its pane) or unpin it (it becomes the
    /// first unpinned tab). Returns whether anything changed
    pub fn set_tab_pinned(&mut self, tab_id: &str, pinned: bool) -> bool {
        let Some(cid) = self.locate_tab(tab_id).map(|(c, _)| c.id.clone()) else { return false };
        let Some(c) = find_container_mut(&mut self.state.root, &cid) else { return false };
        let Some(cur) = c.tabs.iter().position(|t| t.id == tab_id) else { return false };
        if c.tabs[cur].pinned == pinned {
            return false;
        }
        let mut t = c.tabs.remove(cur);
        t.pinned = pinned;
        // Both cases land on the boundary: the end of the pinned block, which is also the first unpinned slot
        let at = c.tabs.iter().filter(|t| t.pinned).count();
        c.tabs.insert(at, t);
        true
    }

    /// #287: mark a tab stopped / running. Returns whether anything changed
    pub fn set_tab_stopped(&mut self, tab_id: &str, stopped: bool) -> bool {
        let Some(cid) = self.locate_tab(tab_id).map(|(c, _)| c.id.clone()) else { return false };
        let Some(c) = find_container_mut(&mut self.state.root, &cid) else { return false };
        let Some(t) = c.tabs.iter_mut().find(|t| t.id == tab_id) else { return false };
        if t.stopped == stopped {
            return false;
        }
        t.stopped = stopped;
        true
    }

    pub fn active_container(&self) -> Option<&ContainerNode> {
        find_container(&self.state.root, &self.state.active_container_id)
    }

    pub fn active_tab(&self) -> Option<&PaneTab> {
        let c = self.active_container()?;
        c.tabs.iter().find(|t| t.id == c.active_tab_id)
    }

    /// Find which container a tab is in
    pub fn locate_tab(&self, tab_id: &str) -> Option<(&ContainerNode, &PaneTab)> {
        collect_containers(&self.state.root)
            .into_iter()
            .find_map(|c| c.tabs.iter().find(|t| t.id == tab_id).map(|t| (c, t)))
    }

    /// Id of the tab bound to this session (the local session API finds terminals by session id, #299); None if no tab is bound to it
    pub fn tab_of_session(&self, session_id: &str) -> Option<String> {
        if session_id.is_empty() {
            return None;
        }
        collect_containers(&self.state.root)
            .into_iter()
            .find_map(|c| c.tabs.iter().find(|t| t.session_id.as_deref() == Some(session_id)).map(|t| t.id.clone()))
    }

    /// cwd for a new tab: that of the container's current tab, else "~"
    fn inherit_cwd(&self, container_id: &str) -> String {
        find_container(&self.state.root, container_id)
            .and_then(|c| c.tabs.iter().find(|t| t.id == c.active_tab_id))
            .map(|t| t.cwd.clone())
            .unwrap_or_else(|| "~".into())
    }

    pub fn set_active(&mut self, container_id: &str) {
        self.state.active_container_id = container_id.into();
        self.settle();
    }

    pub fn toggle_maximize(&mut self, container_id: &str) {
        if find_container(&self.state.root, container_id).is_none() {
            return;
        }
        let next = if self.state.maximized_container_id.as_deref() == Some(container_id) { None } else { Some(container_id.to_string()) };
        self.state.maximized_container_id = next;
        self.state.active_container_id = container_id.into();
        self.settle();
    }

    /// Click a tab: switch to it and record it in tabHistory
    pub fn tab_click(&mut self, container_id: &str, tab_id: &str) {
        self.state.active_container_id = container_id.into();
        if let Some(c) = find_container_mut(&mut self.state.root, container_id) {
            c.tab_history.retain(|x| x != tab_id);
            let prev = c.active_tab_id.clone();
            c.tab_history.push(prev);
            c.active_tab_id = tab_id.into();
        }
        self.settle();
    }

    /// Close a tab. Returns the closed tab id (the caller kills the PTY). An emptied container is removed; an emptied tree gets a fresh empty container.
    /// When the active tab is closed, go back to the last tab in tabHistory that still exists, else the first one.
    pub fn close_tab(&mut self, container_id: &str, tab_id: &str) -> Vec<String> {
        let Some(c) = find_container(&self.state.root, container_id) else { return Vec::new() };
        if !c.tabs.iter().any(|t| t.id == tab_id) {
            // The TS version still returned [tabId] here (destroying a nonexistent terminal is a no-op); the Rust version reports nothing if it doesn't exist
            return Vec::new();
        }
        let remaining: Vec<PaneTab> = c.tabs.iter().filter(|t| t.id != tab_id).cloned().collect();
        if remaining.is_empty() {
            let root = std::mem::replace(&mut self.state.root, LayoutNode::Container(empty_container(String::new())));
            match remove_container(root, container_id) {
                None => {
                    // Last tab closed: rebuild an empty workspace (same as makeDefaultWorkspace; maximize state cleared too)
                    self.state = default_workspace();
                }
                Some(root) => {
                    self.state.root = root;
                    if find_container(&self.state.root, &self.state.active_container_id).is_none() {
                        self.state.active_container_id = self.pick_next_container(container_id);
                    }
                }
            }
        } else if let Some(c) = find_container_mut(&mut self.state.root, container_id) {
            if c.active_tab_id == tab_id {
                let hist: Vec<&String> =
                    c.tab_history.iter().filter(|id| *id != tab_id && remaining.iter().any(|t| &t.id == *id)).collect();
                c.active_tab_id = hist.last().map(|s| s.to_string()).unwrap_or_else(|| remaining[0].id.clone());
            }
            c.tab_history.retain(|id| id != tab_id);
            c.tabs = remaining;
        }
        self.settle();
        vec![tab_id.to_string()]
    }

    /// Split (⌘D left/right = Dir::V, ⌘⇧D top/bottom = Dir::H): the new container gets a shell with the current tab's cwd; leaves maximize.
    /// Returns the new tab id
    pub fn split(&mut self, container_id: &str, dir: Dir) -> String {
        let new_id = make_container_id();
        let tab = PaneTab {
            id: make_tab_id(),
            kind: TabKind::Shell,
            cwd: self.inherit_cwd(container_id),
            init_command: None,
            session_id: None,
            session_short_id: None,
            label: String::new(),
            stopped: false, pinned: false,
        };
        let tab_id = tab.id.clone();
        let new_c = ContainerNode { id: new_id.clone(), active_tab_id: tab_id.clone(), tabs: vec![tab], tab_history: Vec::new() };
        let root = std::mem::replace(&mut self.state.root, LayoutNode::Container(empty_container(String::new())));
        let mut new_c = Some(new_c);
        self.state.root = replace_container(root, container_id, &mut |c| {
            LayoutNode::Split(SplitNode {
                dir,
                ratio: 0.5,
                a: Box::new(LayoutNode::Container(c)),
                b: Box::new(LayoutNode::Container(new_c.take().expect("replaced only once"))),
            })
        });
        // If the container doesn't exist the tree is unchanged, and focus must not point at a nonexistent id
        if find_container(&self.state.root, &new_id).is_some() {
            self.state.active_container_id = new_id;
        }
        self.state.maximized_container_id = None;
        self.settle();
        tab_id
    }

    fn push_tab(&mut self, container_id: &str, tab: PaneTab) {
        if let Some(c) = find_container_mut(&mut self.state.root, container_id) {
            c.active_tab_id = tab.id.clone();
            c.tabs.push(tab);
        }
    }

    /// ⌘T: new shell tab in the container, cwd inherited from the current tab. Returns the tab id
    pub fn new_shell_in(&mut self, container_id: &str) -> String {
        let tab = PaneTab {
            id: make_tab_id(),
            kind: TabKind::Shell,
            cwd: self.inherit_cwd(container_id),
            init_command: None,
            session_id: None,
            session_short_id: None,
            label: String::new(),
            stopped: false, pinned: false,
        };
        let id = tab.id.clone();
        self.state.active_container_id = container_id.into();
        self.push_tab(container_id, tab);
        self.settle();
        id
    }

    /// Detach a tab (terminal kept alive): the source container is removed if emptied
    fn detach_tab(&mut self, src: &str, tab_id: &str) -> Option<PaneTab> {
        let c = find_container(&self.state.root, src)?;
        let tab = c.tabs.iter().find(|t| t.id == tab_id)?.clone();
        let remaining: Vec<PaneTab> = c.tabs.iter().filter(|t| t.id != tab_id).cloned().collect();
        if remaining.is_empty() {
            let root = std::mem::replace(&mut self.state.root, LayoutNode::Container(empty_container(String::new())));
            // If this is the only container in the tree, keep it as is (TS: `removeContainer(...) ?? root`)
            let backup = root.clone();
            self.state.root = remove_container(root, src).unwrap_or(backup);
        } else if let Some(c) = find_container_mut(&mut self.state.root, src) {
            if c.active_tab_id == tab_id {
                c.active_tab_id = remaining[0].id.clone();
            }
            c.tabs = remaining;
        }
        Some(tab)
    }

    /// Drag a tab to a given position in another container (None = end)
    pub fn move_tab(&mut self, src: &str, tab_id: &str, dest: &str, target_idx: Option<usize>) {
        if find_container(&self.state.root, dest).is_none() {
            return;
        }
        let Some(tab) = self.detach_tab(src, tab_id) else { return };
        let id = tab.id.clone();
        if let Some(d) = find_container_mut(&mut self.state.root, dest) {
            let idx = clamp_tab_index(&d.tabs, tab.pinned, target_idx.unwrap_or(d.tabs.len()).min(d.tabs.len()));
            d.tabs.insert(idx, tab);
            d.active_tab_id = id;
        }
        let cs = collect_containers(&self.state.root);
        self.state.active_container_id = if cs.iter().any(|c| c.id == dest) {
            dest.into()
        } else {
            cs.first().map(|c| c.id.clone()).unwrap_or_default()
        };
        self.settle();
    }

    /// Reorder within a container: target_idx is "insert before this position in the original array"
    pub fn reorder_tab(&mut self, container_id: &str, tab_id: &str, target_idx: usize) {
        if let Some(c) = find_container_mut(&mut self.state.root, container_id) {
            let Some(cur) = c.tabs.iter().position(|t| t.id == tab_id) else { return };
            let mut insert = target_idx;
            if insert > cur {
                insert -= 1;
            }
            if insert == cur {
                return;
            }
            let t = c.tabs.remove(cur);
            let at = clamp_tab_index(&c.tabs, t.pinned, insert.min(c.tabs.len()));
            c.tabs.insert(at, t);
        }
        self.settle();
    }

    fn wrap_with_new_container(&mut self, target: &str, dir: Dir, side: Side, new_c: ContainerNode) {
        let root = std::mem::replace(&mut self.state.root, LayoutNode::Container(empty_container(String::new())));
        let mut new_c = Some(new_c);
        self.state.root = replace_container(root, target, &mut |t| {
            let n = LayoutNode::Container(new_c.take().expect("replaced only once"));
            let t = LayoutNode::Container(t);
            let (a, b) = if side == Side::Before { (n, t) } else { (t, n) };
            LayoutNode::Split(SplitNode { dir, ratio: 0.5, a: Box::new(a), b: Box::new(b) })
        });
    }

    /// Drag a tab to the edge of a pane to split
    pub fn split_with_tab(&mut self, src: &str, tab_id: &str, target: &str, dir: Dir, side: Side) {
        let Some(tab) = self.detach_tab(src, tab_id) else { return };
        let new_id = make_container_id();
        let c = ContainerNode { id: new_id.clone(), active_tab_id: tab.id.clone(), tabs: vec![tab], tab_history: Vec::new() };
        self.wrap_with_new_container(target, dir, side, c);
        self.state.active_container_id = new_id;
        self.state.maximized_container_id = None;
        self.settle();
    }

    fn tab_from_spec(spec: &TabSpec) -> PaneTab {
        PaneTab {
            id: make_tab_id(),
            kind: spec.kind,
            cwd: spec.cwd.clone(),
            init_command: spec.init_command.clone(),
            session_id: spec.session_id.clone(),
            session_short_id: spec.session_short_id.clone(),
            label: spec.session_short_id.as_ref().map(|s| format!("[{s}]")).unwrap_or_default(),
            stopped: false, pinned: false,
        }
    }

    /// Drag a sidebar session to the edge of a pane to split. Returns the new tab id
    pub fn split_with_session(&mut self, container_id: &str, dir: Dir, side: Side, spec: &TabSpec) -> String {
        let tab = Self::tab_from_spec(spec);
        let tab_id = tab.id.clone();
        let new_id = make_container_id();
        let c = ContainerNode { id: new_id.clone(), active_tab_id: tab_id.clone(), tabs: vec![tab], tab_history: Vec::new() };
        self.wrap_with_new_container(container_id, dir, side, c);
        self.state.active_container_id = new_id;
        self.state.maximized_container_id = None;
        self.settle();
        tab_id
    }

    /// Add a session to a container's tab bar. Returns the new tab id
    pub fn drop_session(&mut self, container_id: &str, spec: &TabSpec) -> String {
        let tab = Self::tab_from_spec(spec);
        let id = tab.id.clone();
        self.state.active_container_id = container_id.into();
        self.push_tab(container_id, tab);
        self.settle();
        id
    }

    /// Open (resume) a session: if already open, switch to it; otherwise add a resume tab to the current container
    /// `permission_mode` (#D-2168) only matters when a new tab is really opened; reusing an existing tab (`Opened::Existing`) has no new command to
    /// build, so it is silently ignored, and the caller decides whether to tell the user about this limit
    pub fn open_session(&mut self, session_id: &str, short_id: &str, cwd: &str, label: Option<&str>, tool: Option<&str>, permission_mode: Option<&str>) -> Opened {
        let hit = collect_containers(&self.state.root).into_iter().find_map(|c| {
            c.tabs.iter().find(|t| t.session_id.as_deref() == Some(session_id)).map(|t| (c.id.clone(), t.id.clone()))
        });
        if let Some((cid, tid)) = hit {
            self.state.active_container_id = cid.clone();
            if let Some(c) = find_container_mut(&mut self.state.root, &cid) {
                c.active_tab_id = tid.clone();
            }
            self.settle();
            return Opened::Existing { container_id: cid, tab_id: tid };
        }
        let tab = PaneTab {
            id: make_tab_id(),
            kind: TabKind::Resume,
            cwd: cwd.into(),
            init_command: Some(resume_init_command(session_id, tool, permission_mode)),
            session_id: Some(session_id.into()),
            session_short_id: Some(short_id.into()),
            label: label.filter(|l| !l.is_empty()).map(String::from).unwrap_or_else(|| format!("[{short_id}]")),
            stopped: false, pinned: false,
        };
        let id = tab.id.clone();
        let active = self.state.active_container_id.clone();
        self.push_tab(&active, tab);
        self.settle();
        Opened::New { tab_id: id }
    }

    /// New AI session (claude by default; Codex passes Some("codex")). `text` is the first message (local session API `open`, #299);
    /// UI entry points such as the sidebar "New session" pass `None`. Same for `permission_mode` (#D-2168): only `open` passes it. Returns the tab id
    pub fn open_new_session(&mut self, cwd: &str, tool: Option<&str>, text: Option<&str>, permission_mode: Option<&str>) -> String {
        self.open_new_session_with_id(cwd, tool, text, permission_mode, None)
    }

    /// [`Self::open_new_session`] for a claude session that must take the given id (#344)
    pub fn open_new_session_with_id(&mut self, cwd: &str, tool: Option<&str>, text: Option<&str>, permission_mode: Option<&str>, session_id: Option<&str>) -> String {
        let tab = PaneTab {
            id: make_tab_id(),
            kind: TabKind::New,
            cwd: cwd.into(),
            init_command: Some(new_session_command_with_id(tool, text, permission_mode, session_id)),
            session_id: None,
            session_short_id: None,
            label: ts!("workspace.new_session_label").into(),
            stopped: false, pinned: false,
        };
        let id = tab.id.clone();
        let active = self.state.active_container_id.clone();
        self.push_tab(&active, tab);
        self.settle();
        id
    }

    /// Open a shell in the current container. Returns the tab id
    pub fn open_shell(&mut self, cwd: &str) -> String {
        let tab = PaneTab {
            id: make_tab_id(),
            kind: TabKind::Shell,
            cwd: cwd.into(),
            init_command: None,
            session_id: None,
            session_short_id: None,
            label: String::new(),
            stopped: false, pinned: false,
        };
        let id = tab.id.clone();
        let active = self.state.active_container_id.clone();
        self.push_tab(&active, tab);
        self.settle();
        id
    }

    /// Change a tab's recorded start directory (after recovering a deleted directory / after the PTY corrected the cwd)
    pub fn update_tab_cwd(&mut self, tab_id: &str, cwd: &str) {
        let cid = self.locate_tab(tab_id).map(|(c, _)| c.id.clone());
        if let Some(c) = cid.and_then(|cid| find_container_mut(&mut self.state.root, &cid)) {
            if let Some(t) = c.tabs.iter_mut().find(|t| t.id == tab_id) {
                t.cwd = cwd.into();
            }
        }
        self.settle();
    }

    /// A shell / new tab claims a session (see `bind_session_to_pane_tab`)
    pub fn bind_session_to_tab(&mut self, container_id: &str, tab_id: &str, session_id: &str, short_id: &str, label: Option<&str>, session_cwd: Option<&str>) {
        if let Some(c) = find_container_mut(&mut self.state.root, container_id) {
            if let Some(t) = c.tabs.iter_mut().find(|t| t.id == tab_id) {
                *t = bind_session_to_pane_tab(t, session_id, short_id, label, session_cwd);
            }
        }
        self.settle();
    }

    /// Drag a divider (the caller clamps ratio to 0.1–0.9)
    pub fn set_split_ratio(&mut self, split: &str, ratio: f64) {
        set_split_ratio(&mut self.state.root, split, ratio);
    }

    /// The nth pane (⌥⌘1–9, in on-screen spatial order, counting from 0)
    pub fn nth_container(&self, n: usize) -> Option<String> {
        collect_containers(&self.state.root).get(n).map(|c| c.id.clone())
    }

    /// Switch to the nth tab in the current pane (⌘1–9, counting from 0)
    pub fn activate_nth_tab(&mut self, n: usize) {
        let Some(c) = self.active_container() else { return };
        let Some(t) = c.tabs.get(n) else { return };
        let (cid, tid) = (c.id.clone(), t.id.clone());
        self.tab_click(&cid, &tid);
    }

    /// Previous / next tab in the current pane (wraps around)
    pub fn cycle_tab(&mut self, delta: i32) {
        let Some(c) = self.active_container() else { return };
        let n = c.tabs.len() as i32;
        if n == 0 {
            return;
        }
        let cur = c.tabs.iter().position(|t| t.id == c.active_tab_id).unwrap_or(0) as i32;
        let next = (cur + delta).rem_euclid(n) as usize;
        let (cid, tid) = (c.id.clone(), c.tabs[next].id.clone());
        self.tab_click(&cid, &tid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: &str) -> PaneTab {
        PaneTab { id: id.into(), kind: TabKind::Shell, cwd: "~".into(), init_command: None, session_id: None, session_short_id: None, label: String::new(), stopped: false, pinned: false }
    }
    fn container(id: &str, tabs: &[&str]) -> LayoutNode {
        LayoutNode::Container(ContainerNode {
            id: id.into(),
            tabs: tabs.iter().map(|t| tab(t)).collect(),
            active_tab_id: tabs.first().map(|s| s.to_string()).unwrap_or_default(),
            tab_history: Vec::new(),
        })
    }
    fn split(a: LayoutNode, b: LayoutNode) -> LayoutNode {
        LayoutNode::Split(SplitNode { dir: Dir::H, ratio: 0.5, a: Box::new(a), b: Box::new(b) })
    }
    fn two_pane() -> LayoutNode {
        split(container("C1", &["t1"]), container("C2", &["t2"]))
    }
    fn norm(root: LayoutNode, active: &str, max: Option<&str>) -> Option<String> {
        let mut ws = WorkspaceState { root, active_container_id: active.into(), maximized_container_id: max.map(String::from) };
        normalize(&mut ws);
        ws.maximized_container_id
    }

    /// Why this is tested: with the sidebar collapsed only this pane's tab strip makes room for the traffic lights (#365). Picking the
    /// wrong one puts the lights over another pane's first tab, or leaves a gap in a pane that is not in the corner at all.
    #[test]
    fn corner_container_is_the_top_left_leaf_or_the_maximized_one() {
        let ws = |root: LayoutNode, max: Option<&str>| WorkspaceState { root, active_container_id: "C2".into(), maximized_container_id: max.map(String::from) };
        assert_eq!(corner_container(&ws(container("C1", &["t1"]), None)), "C1", "one pane");
        let lr = LayoutNode::Split(SplitNode { dir: Dir::V, ratio: 0.5, a: Box::new(two_pane()), b: Box::new(container("C3", &["t3"])) });
        assert_eq!(corner_container(&ws(lr.clone(), None)), "C1", "left column split top/bottom: its top pane, not the active one");
        let right_first = LayoutNode::Split(SplitNode { dir: Dir::H, ratio: 0.5, a: Box::new(LayoutNode::Split(SplitNode { dir: Dir::V, ratio: 0.5, a: Box::new(container("C4", &["t4"])), b: Box::new(container("C5", &["t5"])) })), b: Box::new(container("C6", &["t6"])) });
        assert_eq!(corner_container(&ws(right_first, None)), "C4", "top row split left/right: its left pane");
        assert_eq!(corner_container(&ws(lr.clone(), Some("C3"))), "C3", "a maximized pane fills the window, so it is in the corner");
        assert_eq!(corner_container(&ws(lr, Some("gone"))), "C1", "a stale maximized id falls back to the tree");
    }

    // ---- scripts/test-workspace-invariant.ts ----

    #[test]
    fn maximize_invariant() {
        assert_eq!(norm(two_pane(), "C1", Some("C1")).as_deref(), Some("C1"), "关放大 pane 里的一个 tab（还剩别的）→ 保持放大");
        assert_eq!(norm(two_pane(), "C2", Some("C1")).as_deref(), Some("C2"), "放大 C1 时 ⌥⌘→ 到 C2 → 放大跟到 C2");
        assert_eq!(norm(container("C2", &["t"]), "C2", Some("C1")), None, "放大的 container 整个消失 → 退出放大（① 先于 ②）");
        assert_eq!(norm(two_pane(), "", Some("C1")), None, "焦点是空串 → 退出放大，不把 maximized 指向空 id");
        assert_eq!(norm(two_pane(), "C2", None), None, "未放大 → 原样");
        assert_eq!(norm(two_pane(), "C2", Some("C2")).as_deref(), Some("C2"), "toggleMaximize 开");
        assert_eq!(
            norm(split(container("C1", &["a"]), container("Cnew", &["b"])), "Cnew", None),
            None,
            "split 后 max=null、焦点在新 pane → 不该被重新放大"
        );
        // Idempotent
        let mut ws = WorkspaceState { root: two_pane(), active_container_id: "C2".into(), maximized_container_id: Some("C1".into()) };
        normalize(&mut ws);
        let once = ws.clone();
        normalize(&mut ws);
        assert_eq!(ws, once, "幂等：再跑一次不再变化");
    }

    #[test]
    fn maximized_field_absent_round_trips_as_absent() {
        let ws = WorkspaceState { root: two_pane(), active_container_id: "C2".into(), maximized_container_id: None };
        let json = serde_json::to_string(&ws).unwrap();
        assert!(!json.contains("maximizedContainerId"), "未放大时不凭空写出字段：{json}");
    }

    // ---- scripts/test-resume-tab.ts ----

    const SID: &str = "df178096-1111-2222-3333-444455556666";

    #[test]
    fn resume_commands() {
        assert_eq!(resume_cmd(SID, None, None), format!("claude -r {SID}"));
        assert_eq!(resume_cmd(SID, Some("codex"), None), format!("codex resume {SID}"));
        assert_eq!(resume_cmd("ses_abc", Some("opencode"), None), "opencode -s ses_abc");
        assert_eq!(new_session_command(None, None, None), "claude");
        assert_eq!(new_session_command(Some("codex"), None, None), "codex");
        assert_eq!(new_session_command(Some("opencode"), None, None), "opencode");
        // With a first message: built into one quoted shell argument so the session is written to disk at once (#299)
        assert_eq!(new_session_command(None, Some("hello there"), None), "claude 'hello there'");
        assert_eq!(new_session_command(Some("codex"), Some("hi"), None), "codex hi");
        // Text containing single quotes: escaped into a shell-safe form; it must not break out of the quotes to run other commands
        assert_eq!(new_session_command(None, Some("it's me"), None), "claude 'it'\\''s me'");
        assert_eq!(resume_init_command(SID, None, None), format!("clear && claude -r {SID}"));
        assert_eq!(resume_init_command(SID, Some("codex"), None), format!("clear && codex resume {SID}"));
    }

    #[test]
    fn permission_mode_is_appended_after_the_session_id_for_resume_and_before_text_for_a_new_session() {
        // #D-2168: `pty_prep.rs` parses the resume id as the first whitespace token after "claude -r " -- the
        // flag must come after it, never before, or that parsing breaks
        assert_eq!(resume_cmd(SID, None, Some("acceptEdits")), format!("claude -r {SID} --permission-mode acceptEdits"));
        assert_eq!(resume_init_command(SID, None, Some("acceptEdits")), format!("clear && claude -r {SID} --permission-mode acceptEdits"));
        // codex has its own, different flag vocabulary -- callers must not pass permission_mode for it, and this
        // just documents that `resume_cmd` itself does not even look at it in that branch
        assert_eq!(resume_cmd(SID, Some("codex"), Some("acceptEdits")), format!("codex resume {SID}"));
        assert_eq!(new_session_command(None, None, Some("plan")), "claude --permission-mode plan");
        assert_eq!(new_session_command(None, Some("hi"), Some("plan")), "claude --permission-mode plan hi");
    }

    /// #344: the id a session started for the brain must take goes into the command, and only a real uuid does (it is typed into a shell)
    #[test]
    fn a_new_claude_session_can_be_told_its_id() {
        const ID: &str = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d";
        assert_eq!(new_session_command_with_id(None, None, None, Some(ID)), format!("claude --session-id {ID}"));
        assert_eq!(new_session_command_with_id(Some("claude"), Some("hi"), Some("plan"), Some(ID)), format!("claude --session-id {ID} --permission-mode plan hi"));
        assert_eq!(new_session_command_with_id(None, None, None, None), new_session_command(None, None, None), "no id: the command is what it was");
        assert_eq!(new_session_command_with_id(Some("codex"), None, None, Some(ID)), "codex", "only claude has the flag");
        for bad in ["", "abc", "0A1B2C3D-4E5F-4A6B-8C7D-9E0F1A2B3C4D", "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d; rm -rf /", "$(id)", "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4"] {
            assert_eq!(new_session_command_with_id(None, None, None, Some(bad)), "claude", "{bad:?} must never reach the shell");
        }
    }

    #[test]
    fn binding_a_shell_tab_makes_a_complete_resume_tab() {
        let shell = PaneTab { cwd: "/Users/x/proj".into(), ..tab("t_1") };
        let b = bind_session_to_pane_tab(&shell, SID, "df178096", Some("改个名字"), None);
        assert_eq!(b.kind, TabKind::Resume);
        assert_eq!(b.session_id.as_deref(), Some(SID));
        assert_eq!(b.session_short_id.as_deref(), Some("df178096"));
        assert_eq!(b.init_command, Some(format!("clear && claude -r {SID}")), "认领后必须带 initCommand");
        assert_eq!(b.label, "改个名字");
        assert_eq!(b.cwd, "/Users/x/proj");
        assert_eq!(b.id, "t_1");
        assert_eq!(bind_session_to_pane_tab(&shell, SID, "df178096", None, Some("/Users/x/makit")).cwd, "/Users/x/makit", "#190");
        assert_eq!(bind_session_to_pane_tab(&shell, SID, "df178096", None, Some("")).cwd, "/Users/x/proj", "空的会话目录不覆盖");
        assert_eq!(bind_session_to_pane_tab(&shell, SID, "df178096", None, None).label, "[df178096]");
        assert_eq!(bind_session_to_pane_tab(&shell, SID, "df178096", Some("   "), None).label, "[df178096]");
    }

    #[test]
    fn repair_fixes_only_broken_resume_tabs_even_deep_in_splits() {
        let broken = PaneTab {
            kind: TabKind::Resume,
            session_id: Some(SID.into()),
            session_short_id: Some("df178096".into()),
            label: "[df178096]".into(),
            ..tab("t_2")
        };
        let good = PaneTab { id: "t_3".into(), init_command: Some("clear && codex resume abc".into()), ..broken.clone() };
        let no_sid = PaneTab { id: "t_4".into(), session_id: None, ..broken.clone() };
        let mk = |t: &PaneTab| LayoutNode::Container(ContainerNode { id: format!("c{}", t.id), active_tab_id: t.id.clone(), tabs: vec![t.clone()], tab_history: vec![] });
        let mut ws = WorkspaceState {
            root: split(mk(&tab("t_1")), split(mk(&good), split(mk(&broken), mk(&no_sid)))),
            active_container_id: "ct_1".into(),
            maximized_container_id: None,
        };
        assert!(repair_resume_tabs(&mut ws));
        let get = |id: &str| ws_tab(&ws, id).init_command.clone();
        assert_eq!(get("t_2"), Some(format!("clear && claude -r {SID}")), "分屏深处的坏 tab 也被修");
        assert_eq!(get("t_3").as_deref(), Some("clear && codex resume abc"), "别把 codex 改成 claude");
        assert_eq!(get("t_1"), None, "shell tab 保持 None");
        assert_eq!(get("t_4"), None, "没有 sessionId 不瞎补");
        assert!(!repair_resume_tabs(&mut ws), "修过之后再跑没有改动");
    }

    fn ws_tab<'a>(ws: &'a WorkspaceState, id: &str) -> &'a PaneTab {
        collect_containers(&ws.root).into_iter().flat_map(|c| c.tabs.iter()).find(|t| t.id == id).unwrap()
    }

    /// Source scan: the resume command is built only in this file (the TS version built it in 5 places and a 6th path missed it)
    #[test]
    fn resume_command_is_only_built_here() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out) } else if p.extension().is_some_and(|x| x == "rs") { out.push(p) }
            }
        }
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        walk(&src, &mut files);
        let me = src.join("workspace").join("model.rs");
        let needle_a = ["\"claude", " -r "].concat();
        let needle_b = ["\"codex", " resume "].concat();
        let mut bad = Vec::new();
        for f in files.iter().filter(|f| **f != me) {
            for (i, line) in std::fs::read_to_string(f).unwrap().lines().enumerate() {
                if line.contains(&needle_a) || line.contains(&needle_b) {
                    bad.push(format!("{}:{}", f.display(), i + 1));
                }
            }
        }
        assert!(files.len() > 5, "没扫到源码");
        assert!(bad.is_empty(), "恢复命令要用 workspace::model::resume_init_command，别处手拼了：{bad:?}");
    }

    // ---- scripts/test-context-menu.ts（tabsToClose）----

    #[test]
    fn tabs_to_close_anchors_on_right_clicked_tab() {
        let tabs: Vec<PaneTab> = ["a", "b", "c", "d"].iter().map(|s| tab(s)).collect();
        assert_eq!(tabs_to_close(&tabs, "b", CloseScope::Others), ["a", "c", "d"]);
        assert_eq!(tabs_to_close(&tabs, "b", CloseScope::Right), ["c", "d"]);
        assert!(tabs_to_close(&tabs, "d", CloseScope::Right).is_empty());
        assert_eq!(tabs_to_close(&tabs, "a", CloseScope::Right), ["b", "c", "d"]);
        assert!(tabs_to_close(&[tab("a")], "a", CloseScope::Others).is_empty());
        assert!(tabs_to_close(&tabs, "zzz", CloseScope::Others).is_empty(), "锚点不在：不能退化成全关");
        assert!(tabs_to_close(&tabs, "zzz", CloseScope::Right).is_empty());
    }

    /// #287: a save from before the field existed loads as running, and a running tab doesn't write the field
    /// (wrong: every restored tab comes back stopped, or older builds choke on new saves)
    #[test]
    fn stopped_defaults_to_running_and_is_only_written_when_set() {
        let old = r#"{"id":"t1","kind":"resume","cwd":"/p","initCommand":null,"sessionId":"s1","sessionShortId":"s1","label":""}"#;
        let t: PaneTab = serde_json::from_str(old).unwrap();
        assert!(!t.stopped);
        assert!(!serde_json::to_string(&t).unwrap().contains("stopped"));
        let st = PaneTab { stopped: true, ..t };
        let back: PaneTab = serde_json::from_str(&serde_json::to_string(&st).unwrap()).unwrap();
        assert!(back.stopped);
    }

    /// #287 "Stop other tabs": only tabs that have a session to resume and are still running.
    /// Wrong: a plain shell is killed with nothing to bring back, or the tab you right-clicked stops too
    #[test]
    fn tabs_to_stop_skips_anchor_shells_and_already_stopped() {
        let tabs = vec![
            rtab("a", Some("s1"), TabKind::Resume),
            rtab("b", Some("s2"), TabKind::Resume),
            rtab("c", None, TabKind::Shell),
            PaneTab { stopped: true, ..rtab("d", Some("s4"), TabKind::Resume) },
            rtab("e", Some("s5"), TabKind::Shell),
        ];
        assert_eq!(tabs_to_stop(&tabs, "b"), ["a", "e"]);
        assert!(tabs_to_stop(&tabs, "zzz").is_empty(), "anchor missing: must not stop everything");
        assert!(can_stop(&tabs[0]) && !can_stop(&tabs[2]) && !can_stop(&tabs[3]));
    }

    /// Wrong: a working session is cut off mid-task without a word, or every idle stop nags
    #[test]
    fn only_busy_or_waiting_sessions_ask_before_stopping() {
        use crate::sidebar::groups::RunState;
        assert!(stop_needs_confirm(RunState::Busy) && stop_needs_confirm(RunState::Waiting));
        assert!(!stop_needs_confirm(RunState::Idle) && !stop_needs_confirm(RunState::Stopped));
    }

    fn order(w: &Workspace, cid: &str) -> Vec<String> {
        find_container(&w.state.root, cid).unwrap().tabs.iter().map(|t| t.id.clone()).collect()
    }
    fn one_pane(tabs: &[&str]) -> Workspace {
        Workspace::new(WorkspaceState { root: container("C1", tabs), active_container_id: "C1".into(), maximized_container_id: None })
    }

    /// #295 pin goes to the front (after earlier pins), unpin becomes the first ordinary tab.
    /// Wrong: a pinned tab sits in the middle of the bar, or unpinning throws it to the far end
    #[test]
    fn pin_moves_to_the_front_and_unpin_to_the_first_unpinned_slot() {
        let mut w = one_pane(&["a", "b", "c", "d"]);
        assert!(w.set_tab_pinned("c", true));
        assert_eq!(order(&w, "C1"), ["c", "a", "b", "d"]);
        assert!(w.set_tab_pinned("d", true));
        assert_eq!(order(&w, "C1"), ["c", "d", "a", "b"], "a later pin goes after the earlier ones");
        assert!(!w.set_tab_pinned("d", true), "already pinned: nothing changes");
        assert!(w.set_tab_pinned("c", false));
        assert_eq!(order(&w, "C1"), ["d", "c", "a", "b"], "unpinned = first after the remaining pins");
        assert!(w.locate_tab("d").unwrap().1.pinned && !w.locate_tab("c").unwrap().1.pinned);
        assert!(!w.set_tab_pinned("nope", true));
    }

    /// Dragging can't break the split: ordinary tabs can't go in front of pinned ones, pinned ones can't leave the block
    #[test]
    fn reorder_and_move_keep_pinned_tabs_in_front() {
        let mut w = one_pane(&["a", "b", "c"]);
        w.set_tab_pinned("b", true); // b a c
        w.reorder_tab("C1", "c", 0);
        assert_eq!(order(&w, "C1"), ["b", "c", "a"], "ordinary tab dropped at 0 lands right after the pinned block");
        w.reorder_tab("C1", "b", 3);
        assert_eq!(order(&w, "C1"), ["b", "c", "a"], "pinned tab dropped at the end stays in the block");

        let mut w = Workspace::new(WorkspaceState {
            root: split(container("C1", &["p", "x"]), container("C2", &["y"])),
            active_container_id: "C1".into(),
            maximized_container_id: None,
        });
        w.set_tab_pinned("p", true);
        w.move_tab("C2", "y", "C1", Some(0));
        assert_eq!(order(&w, "C1"), ["p", "y", "x"]);
    }

    /// Like pinned browser tabs: "Close others" / "Close to the right" leave pinned tabs alone
    #[test]
    fn bulk_close_skips_pinned_tabs() {
        let tabs = vec![PaneTab { pinned: true, ..tab("p") }, tab("a"), tab("b")];
        assert_eq!(tabs_to_close(&tabs, "a", CloseScope::Others), ["b"]);
        assert_eq!(tabs_to_close(&tabs, "p", CloseScope::Right), ["a", "b"]);
        assert_eq!(tabs_to_close(&tabs, "p", CloseScope::Others), ["a", "b"]);
        assert_eq!(clamp_tab_index(&tabs, false, 0), 1);
        assert_eq!(clamp_tab_index(&tabs, true, 3), 1);
    }

    #[test]
    fn set_tab_stopped_flips_only_that_tab() {
        let mut w = Workspace::new(WorkspaceState {
            root: container("C1", &["t1", "t2"]),
            active_container_id: "C1".into(),
            maximized_container_id: None,
        });
        assert!(w.set_tab_stopped("t2", true));
        assert!(w.locate_tab("t2").unwrap().1.stopped && !w.locate_tab("t1").unwrap().1.stopped);
        assert!(!w.set_tab_stopped("t2", true), "no change reported when already stopped");
        assert!(!w.set_tab_stopped("nope", true));
        assert!(w.set_tab_stopped("t2", false));
        assert!(!w.locate_tab("t2").unwrap().1.stopped);
        assert!(tabs_to_close(&[], "a", CloseScope::Others).is_empty());
    }

    // ---- scripts/test-tree-nav.ts（openedOrder）----

    fn rtab(id: &str, sid: Option<&str>, kind: TabKind) -> PaneTab {
        PaneTab { kind, session_id: sid.map(String::from), ..tab(id) }
    }
    fn ws_of(root: LayoutNode) -> WorkspaceState {
        WorkspaceState { active_container_id: first_container_id(&root).into(), root, maximized_container_id: None }
    }
    fn cont(id: &str, tabs: Vec<PaneTab>) -> LayoutNode {
        LayoutNode::Container(ContainerNode { id: id.into(), active_tab_id: tabs.first().map(|t| t.id.clone()).unwrap_or_default(), tabs, tab_history: vec![] })
    }

    /// #374: the saved layout had one session bound to two tabs (a split used to open a second tab for a session that already had one). Restoring both
    /// started two `claude -r` processes writing one transcript. Why a test: when wrong, after every restart the same conversation runs twice.
    #[test]
    fn restoring_a_session_bound_to_two_tabs_keeps_the_first_and_stops_the_rest() {
        let r = |id: &str, s: &str| rtab(id, Some(s), TabKind::Resume);
        let two = LayoutNode::Split(SplitNode {
            dir: Dir::V,
            ratio: 0.5,
            a: Box::new(cont("l", vec![r("t_old", "s1"), r("t_other", "s2")])),
            b: Box::new(cont("r", vec![r("t_dup", "s1")])),
        });
        let mut ws = ws_of(two);
        assert_eq!(stop_duplicate_session_tabs(&mut ws), 1);
        let stopped: Vec<(String, bool)> = collect_containers(&ws.root).into_iter().flat_map(|c| c.tabs.iter()).map(|t| (t.id.clone(), t.stopped)).collect();
        assert_eq!(stopped, [("t_old".to_string(), false), ("t_other".to_string(), false), ("t_dup".to_string(), true)], "只有后出现的重复标签被停掉，标签一个都不删");
    }

    #[test]
    fn restoring_distinct_or_unbound_tabs_changes_nothing() {
        let mut ws = ws_of(cont("c", vec![rtab("a", Some("s1"), TabKind::Resume), rtab("b", Some("s2"), TabKind::Resume), rtab("c", None, TabKind::Shell), rtab("d", None, TabKind::Shell)]));
        let before = ws.clone();
        assert_eq!(stop_duplicate_session_tabs(&mut ws), 0);
        assert_eq!(ws, before, "没有会话 id 的 shell 标签不算重复");
    }

    #[test]
    fn a_stopped_first_tab_does_not_cost_the_live_second_tab_its_process() {
        let mut first = rtab("t_first", Some("s1"), TabKind::Resume);
        first.stopped = true;
        let mut ws = ws_of(cont("c", vec![first, rtab("t_live", Some("s1"), TabKind::Resume)]));
        assert_eq!(stop_duplicate_session_tabs(&mut ws), 0);
        assert!(!collect_containers(&ws.root)[0].tabs[1].stopped);
    }

    #[test]
    fn a_duplicate_that_was_already_stopped_is_not_counted_again() {
        let mut dup = rtab("t_dup", Some("s1"), TabKind::Resume);
        dup.stopped = true;
        let mut ws = ws_of(cont("c", vec![rtab("t_old", Some("s1"), TabKind::Resume), dup]));
        assert_eq!(stop_duplicate_session_tabs(&mut ws), 0);
    }

    /// The real startup path: `load_workspace` on saved JSON with the same session in two panes.
    #[test]
    fn load_workspace_stops_the_second_tab_of_a_duplicated_session() {
        let mk = |id: &str| format!(r#"{{"id":"{id}","kind":"resume","cwd":"/h","initCommand":"clear && claude -r s1","sessionId":"s1","sessionShortId":"s1","label":"x"}}"#);
        let json = format!(
            r#"{{"root":{{"kind":"split","dir":"v","ratio":0.5,"a":{{"kind":"container","id":"l","tabs":[{}],"activeTabId":"t1","tabHistory":[]}},"b":{{"kind":"container","id":"r","tabs":[{}],"activeTabId":"t2","tabHistory":[]}}}},"activeContainerId":"l"}}"#,
            mk("t1"),
            mk("t2")
        );
        let ws = load_workspace(Some(&json), None);
        let stopped: Vec<(String, bool)> = collect_containers(&ws.root).into_iter().flat_map(|c| c.tabs.iter()).map(|t| (t.id.clone(), t.stopped)).collect();
        assert_eq!(stopped, [("t1".to_string(), false), ("t2".to_string(), true)]);
    }

    #[test]
    fn opened_order_is_spatial_and_deduped() {
        let r = |id: &str, s: &str| rtab(id, Some(s), TabKind::Resume);
        assert_eq!(opened_order(&ws_of(cont("c", vec![r("1", "a"), r("2", "b"), r("3", "c")]))), ["a", "b", "c"]);
        let two = LayoutNode::Split(SplitNode {
            dir: Dir::V,
            ratio: 0.5,
            a: Box::new(cont("l", vec![r("1", "left1"), r("2", "left2")])),
            b: Box::new(cont("r", vec![r("3", "right1")])),
        });
        assert_eq!(opened_order(&ws_of(two)), ["left1", "left2", "right1"]);
        let nested = LayoutNode::Split(SplitNode {
            dir: Dir::V,
            ratio: 0.5,
            a: Box::new(split(cont("tl", vec![r("1", "topLeft")]), cont("bl", vec![r("2", "bottomLeft")]))),
            b: Box::new(cont("r", vec![r("3", "right")])),
        });
        assert_eq!(opened_order(&ws_of(nested)), ["topLeft", "bottomLeft", "right"], "嵌套分屏也是深度优先的空间顺序");
        let mixed = cont("c", vec![rtab("1", None, TabKind::Shell), r("2", "real"), rtab("3", None, TabKind::New), rtab("4", None, TabKind::Resume)]);
        assert_eq!(opened_order(&ws_of(mixed)), ["real"]);
        let dup = split(cont("a", vec![r("1", "dup"), r("2", "x")]), cont("b", vec![r("3", "dup")]));
        assert_eq!(opened_order(&ws_of(dup)), ["dup", "x"]);
        assert!(opened_order(&ws_of(cont("c", vec![]))).is_empty());
    }

    // ---- useWorkspace handler behavior ----

    #[test]
    fn close_active_tab_goes_back_through_tab_history() {
        let mut w = Workspace::new(ws_of(container("C", &["a", "b", "c"])));
        w.tab_click("C", "c");
        w.tab_click("C", "b");
        assert_eq!(w.active_tab().unwrap().id, "b");
        assert_eq!(w.close_tab("C", "b"), ["b"]);
        assert_eq!(w.active_tab().unwrap().id, "c", "回到上一个用过的 tab");
        w.close_tab("C", "c");
        assert_eq!(w.active_tab().unwrap().id, "a", "历史里剩下的 a（c 之前点过 a 所在的初始 active）");
        // Closing a non-active tab doesn't change active
        let mut w = Workspace::new(ws_of(container("C", &["a", "b"])));
        w.close_tab("C", "b");
        assert_eq!(w.active_tab().unwrap().id, "a");
    }

    #[test]
    fn closing_last_tab_of_container_returns_to_last_activated_container() {
        // C1 | (C2 / C3), activate C2 -> C3 -> C1 in turn, then close the only tab in C1
        let root = split(container("C1", &["a"]), split(container("C2", &["b"]), container("C3", &["c"])));
        let mut w = Workspace::new(ws_of(root));
        w.set_active("C2");
        w.set_active("C3");
        w.set_active("C1");
        w.close_tab("C1", "a");
        assert!(find_container(&w.state.root, "C1").is_none(), "空 container 被删掉");
        assert_eq!(w.state.active_container_id, "C3", "回到最近一次激活的那个，不是第一个");
    }

    #[test]
    fn closing_the_very_last_tab_rebuilds_an_empty_workspace() {
        let mut w = Workspace::new(ws_of(container("C", &["a"])));
        w.toggle_maximize("C");
        w.close_tab("C", "a");
        let cs = collect_containers(&w.state.root);
        assert_eq!(cs.len(), 1);
        assert!(cs[0].tabs.is_empty());
        assert_eq!(w.state.active_container_id, cs[0].id);
        assert_eq!(w.state.maximized_container_id, None);
    }

    #[test]
    fn closing_a_tab_in_the_maximized_pane_keeps_it_maximized() {
        let mut w = Workspace::new(ws_of(split(container("C1", &["a", "b"]), container("C2", &["c"]))));
        w.toggle_maximize("C1");
        w.close_tab("C1", "a");
        assert_eq!(w.state.maximized_container_id.as_deref(), Some("C1"));
    }

    #[test]
    fn split_inherits_cwd_focuses_new_pane_and_unmaximizes() {
        let mut root = container("C", &["a"]);
        if let LayoutNode::Container(c) = &mut root {
            c.tabs[0].cwd = "/Users/me/proj".into();
        }
        let mut w = Workspace::new(ws_of(root));
        w.toggle_maximize("C");
        let t = w.split("C", Dir::V);
        let (c, tab) = w.locate_tab(&t).unwrap();
        assert_eq!(tab.cwd, "/Users/me/proj");
        assert_eq!(tab.kind, TabKind::Shell);
        assert_eq!(w.state.active_container_id, c.id);
        assert_eq!(w.state.maximized_container_id, None);
        let LayoutNode::Split(s) = &w.state.root else { panic!("应该变成 split") };
        assert_eq!((s.dir, s.ratio), (Dir::V, 0.5));
        assert_eq!(split_id(s), format!("split-C-{}", c.id));
    }

    #[test]
    fn open_session_switches_to_existing_tab_instead_of_duplicating() {
        let mut w = Workspace::default();
        let Opened::New { tab_id } = w.open_session(SID, "df178096", "/p", None, None, None) else { panic!() };
        let (_, t) = w.locate_tab(&tab_id).unwrap();
        assert_eq!(t.init_command, Some(format!("clear && claude -r {SID}")));
        assert_eq!(t.label, "[df178096]");
        w.new_shell_in(&w.state.active_container_id.clone());
        let again = w.open_session(SID, "df178096", "/p", None, None, None);
        assert!(matches!(again, Opened::Existing { tab_id: ref id, .. } if *id == tab_id));
        assert_eq!(w.active_tab().unwrap().id, tab_id);
        assert_eq!(collect_all_tab_ids(&w.state.root).len(), 2);
    }

    // Why test separately: the local session API (#299) finds the terminal to write to by session id. Wrong tab = a reply from the phone typed into another session;
    // not found (session not open in makit) must be reported clearly, not silently written to the current tab.
    #[test]
    fn tab_of_session_finds_the_bound_tab_only() {
        let mut w = Workspace::default();
        let Opened::New { tab_id } = w.open_session(SID, "df178096", "/p", None, None, None) else { panic!() };
        w.new_shell_in(&w.state.active_container_id.clone());
        assert_eq!(w.tab_of_session(SID), Some(tab_id));
        assert_eq!(w.tab_of_session("another-session"), None);
        assert_eq!(w.tab_of_session(""), None);
        assert_eq!(Workspace::default().tab_of_session(SID), None);
    }

    #[test]
    fn move_and_reorder_tabs() {
        let mut w = Workspace::new(ws_of(split(container("C1", &["a", "b"]), container("C2", &["c"]))));
        w.move_tab("C1", "a", "C2", Some(0));
        let c2 = find_container(&w.state.root, "C2").unwrap();
        assert_eq!(c2.tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        assert_eq!((c2.active_tab_id.as_str(), w.state.active_container_id.as_str()), ("a", "C2"));
        assert_eq!(find_container(&w.state.root, "C1").unwrap().active_tab_id, "b", "源 container 的 active 换成剩下的第一个");
        w.move_tab("C1", "b", "C2", None);
        assert!(find_container(&w.state.root, "C1").is_none(), "源空了就删掉");
        w.reorder_tab("C2", "b", 0);
        let ids: Vec<String> = find_container(&w.state.root, "C2").unwrap().tabs.iter().map(|t| t.id.clone()).collect();
        assert_eq!(ids, ["b", "a", "c"]);
        w.reorder_tab("C2", "b", 3);
        let ids: Vec<String> = find_container(&w.state.root, "C2").unwrap().tabs.iter().map(|t| t.id.clone()).collect();
        assert_eq!(ids, ["a", "c", "b"], "插到末尾（原数组下标之后要减 1）");
    }

    #[test]
    fn split_with_tab_and_session() {
        let mut w = Workspace::new(ws_of(container("C1", &["a", "b"])));
        w.split_with_tab("C1", "b", "C1", Dir::V, Side::Before);
        let cs = collect_containers(&w.state.root);
        assert_eq!(cs.len(), 2);
        assert_eq!(cs[0].tabs[0].id, "b", "Before：新 container 在左");
        assert_eq!(w.state.active_container_id, cs[0].id);
        let spec = TabSpec { kind: TabKind::Resume, cwd: "/p".into(), init_command: Some(resume_init_command(SID, None, None)), session_id: Some(SID.into()), session_short_id: Some("df178096".into()) };
        let t = w.split_with_session("C1", Dir::H, Side::After, &spec);
        let (c, tab) = w.locate_tab(&t).unwrap();
        assert_eq!(tab.label, "[df178096]");
        assert_eq!(w.state.active_container_id, c.id);
        assert_eq!(collect_containers(&w.state.root).len(), 3);
    }

    #[test]
    fn layout_and_geometric_navigation() {
        // Left C1 | right (top C2 / bottom C3)
        let root = LayoutNode::Split(SplitNode {
            dir: Dir::V,
            ratio: 0.5,
            a: Box::new(container("C1", &["a"])),
            b: Box::new(split(container("C2", &["b"]), container("C3", &["c"]))),
        });
        let l = layout_tree(&root, Rect { x: 0.0, y: 0.0, width: 1000.0, height: 800.0 });
        assert_eq!(l.rect("C1").unwrap(), Rect { x: 0.0, y: 0.0, width: 500.0, height: 800.0 });
        assert_eq!(l.rect("C3").unwrap(), Rect { x: 500.0, y: 400.0, width: 500.0, height: 400.0 });
        assert_eq!(l.splits.len(), 2);
        assert_eq!(l.splits.last().unwrap().id, "split-C1-C2", "split id 取两边子树第一个 container");
        assert_eq!(find_nearest_container(&l, "C1", Direction::Right).as_deref(), Some("C2"), "距离相同取先遇到的（上面那个）");
        assert_eq!(find_nearest_container(&l, "C3", Direction::Left).as_deref(), Some("C1"));
        assert_eq!(find_nearest_container(&l, "C3", Direction::Up).as_deref(), Some("C2"));
        assert_eq!(find_nearest_container(&l, "C2", Direction::Up), None);
        assert_eq!(find_nearest_container(&l, "C1", Direction::Left), None);
    }

    #[test]
    fn loads_tauri_localstorage_json_and_migrates_old_format() {
        let json = r#"{"root":{"kind":"split","dir":"v","ratio":0.3,
            "a":{"kind":"container","id":"c_1","tabs":[{"id":"t_1","kind":"resume","cwd":"/p","initCommand":null,
                 "sessionId":"s1","sessionShortId":"s1","label":"x"}],"activeTabId":"t_1","tabHistory":[]},
            "b":{"kind":"container","id":"c_2","tabs":[],"activeTabId":""}},
            "activeContainerId":"c_2","maximizedContainerId":"c_1"}"#;
        let ws = load_workspace(Some(json), None);
        assert_eq!(ws_tab(&ws, "t_1").init_command.as_deref(), Some("clear && claude -r s1"), "读的时候修坏 tab");
        assert_eq!(ws.maximized_container_id.as_deref(), Some("c_2"), "读的时候 normalize：放大跟焦点");
        // Bad JSON -> default layout
        let d = load_workspace(Some("{坏"), None);
        assert_eq!(collect_containers(&d.root).len(), 1);
        // Old format: two old tabs laid out side by side
        let old = r#"[{"root":{"kind":"leaf","paneId":"p1"},"panes":[{"paneId":"p1","kind":"resume","cwd":"/a","initCommand":"clear && claude -r s","sessionId":"s","sessionShortId":"s"}],"activePaneId":"p1"},
                      {"root":{"kind":"leaf","paneId":"p2"},"panes":[],"activePaneId":"p2"}]"#;
        let m = load_workspace(None, Some(old));
        let LayoutNode::Split(s) = &m.root else { panic!() };
        assert_eq!((s.dir, s.ratio), (Dir::V, 0.5));
        assert_eq!(ws_tab(&m, "p1").label, "[s]");
        assert_eq!(ws_tab(&m, "p2").cwd, "/", "找不到 pane 信息的 leaf 按 shell 兜底");
    }

    #[test]
    fn ids_have_the_ts_shape_and_do_not_collide() {
        let ids: Vec<String> = (0..500).map(|_| make_tab_id()).collect();
        assert!(ids.iter().all(|i| i.starts_with("t_") && i.len() >= 10));
        let mut s = ids.clone();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), ids.len(), "同一毫秒里连造也不能撞");
        assert!(make_container_id().starts_with("c_"));
    }

    /// Regression: with parallel tests ids_have_… occasionally hit duplicate ids (the old implementation was a non-injective hash with birthday collisions in the 36⁴ space).
    /// Many threads make 20,000 at once; not a single collision allowed
    #[test]
    fn ids_do_not_collide_across_threads() {
        let hs: Vec<_> = (0..8).map(|_| std::thread::spawn(|| (0..2500).map(|_| make_tab_id()).collect::<Vec<_>>())).collect();
        let mut all: Vec<String> = hs.into_iter().flat_map(|h| h.join().unwrap()).collect();
        let n = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), n);
    }

    #[test]
    fn cycle_and_nth_tab() {
        let mut w = Workspace::new(ws_of(container("C", &["a", "b", "c"])));
        w.cycle_tab(-1);
        assert_eq!(w.active_tab().unwrap().id, "c", "循环");
        w.cycle_tab(1);
        assert_eq!(w.active_tab().unwrap().id, "a");
        w.activate_nth_tab(1);
        assert_eq!(w.active_tab().unwrap().id, "b");
        w.activate_nth_tab(7);
        assert_eq!(w.active_tab().unwrap().id, "b", "越界不动");
    }
}

/// The layout from the self-test (MAKIT_NATIVE_SELFTEST=layout): left | middle | (top right / bottom right); ⌥⌘← from bottom right must reach the middle,
/// not skip past it to the far left (adjacent edges at distance 0 win).
#[cfg(test)]
mod nav_regression {
    use super::*;
    #[test]
    fn left_from_bottom_right_goes_to_the_adjacent_middle_pane() {
        let json = r#"{"root":{"kind":"split","dir":"v","ratio":0.4,
          "a":{"kind":"container","id":"c_a","tabs":[],"activeTabId":""},
          "b":{"kind":"container","id":"c_b","tabs":[],"activeTabId":""}},"activeContainerId":"c_b"}"#;
        let mut w = Workspace::new(serde_json::from_str(json).unwrap());
        w.split("c_b", Dir::V);
        let r = w.state.active_container_id.clone();
        w.split(&r, Dir::H);
        let l = layout_tree(&w.state.root, Rect { x: 0.0, y: 0.0, width: 1000.0, height: 1000.0 });
        assert_eq!(find_nearest_container(&l, &w.state.active_container_id, Direction::Left).as_deref(), Some("c_b"));
    }
}
