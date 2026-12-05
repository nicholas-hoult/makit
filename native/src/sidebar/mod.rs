//! 侧栏视图（界面清单 D 节，B 侧栏包）。对照源：`src/SessionTree.tsx` / `SessionTree.css`。
//!
//! 分层：
//! - 纯逻辑（带测试）：`groups`（分组链 / 日期分段 / 项目分组 / 过滤排序 / 标题）、`collapse`（项目组折叠编码）、
//!   `tree`（拍平 + ↑↓ 顺序 + 虚拟列表几何）、`hover`（悬停卡的行和时序）
//! - 视图：本文件（状态 + 动作）、`render`（头部 / 列表行 / 滚动条）、`popups`（显示选项、右键菜单、
//!   工具选择器、悬停卡）、`search_input`（搜索框）
//!
//! **虚拟列表选型**（#219 TRD 对标 VS Code）：行高不统一（组头 19 / 会话 43 / 项目头 26 / 间距），
//! `uniform_list` 不适用；用 GPUI 的 `list` + `ListState`（只布局视口内的行，Zed 的聊天 / 大纲都用它），
//! 但**行高按类型固定成常量**（`tree.rs`），top 表自己算：⌘L 居中、↑↓ 贴边、滚动条都靠它，
//! 不依赖 ListState 里「量过没量过」。数据变化时按行高序列做前后缀 diff，只 splice 变了的一段
//! （`tree::splice_plan`），滚动位置和已量的行都保住。
//!
//! 数据：`AppState.sessions`（按 mtime 降序）+ `AppState.prefs.sidebar` / `pinned_sessions`（改了会存盘）。
//! 打开会话：改 `state.workspace` 后 `workspace_changed`，工作区视图会自己起终端、给焦点。
//!
//! 和别的包的接口（见报告）：
//! - `SidebarEvent::ReturnFocus` → 根视图调 `WorkspaceView::refocus`（Esc 把焦点还给终端）
//! - `DraggedSession`：会话行拖出去的数据，C 工作区包在 pane / 标签条上 `on_drop::<DraggedSession>`
//! - toast、「查看对话」、通用右键菜单归 D 浮层包；这里先用最小实现（`toast` 只打日志）

pub mod collapse;
pub mod groups;
pub mod hover;
pub mod multi_select;
mod popups;
mod render;
pub mod search_input;
pub mod selftest;
pub mod status_icon;
pub mod tree;

use crate::tr;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, ListAlignment, ListOffset, ListState, Pixels, Point,
    Subscription, Task, WeakEntity, Window,
};
use crate::ui_scale::px;
use makit_core::SessionMeta;

use crate::state::{AppEvent, AppState};
use crate::workspace::model::{opened_order, resume_cmd, resume_init_command, Dir, TabKind, TabSpec};
use groups::{day_buckets, filter_sessions, project_groups, session_title, status_groups, SortKey};
use search_input::{SearchEvent, SearchInput};
use tree::{flatten, GroupRef, Tree, TreeGroup, TreeInput, TreeProject};

/// 侧栏发给外面的事件
pub enum SidebarEvent {
    /// Esc：把焦点还给当前终端
    ReturnFocus,
}

/// 从侧栏拖出去的会话（C 工作区包接：`on_drop::<DraggedSession>`，用 `tab_spec()` 开 pane）
#[derive(Clone, Debug)]
pub struct DraggedSession {
    pub session_id: String,
    pub short_id: String,
    pub cwd: String,
    /// 拖影上显示的名字（同 tab 标题）
    pub label: String,
    /// "claude" / "codex" / "opencode"
    pub tool: String,
}

impl DraggedSession {
    pub fn from_meta(m: &SessionMeta) -> Self {
        Self {
            session_id: m.session_id.clone(),
            short_id: m.short_id.clone(),
            cwd: m.cwd.clone(),
            label: session_title(&m.display_name, &m.first_user_msg, &m.short_id),
            tool: m.tool.clone(),
        }
    }

    fn tool_opt(&self) -> Option<&str> {
        makit_core::ai_provider::tool_arg(&self.tool)
    }

    /// 落到工作区时开的 tab（kind=resume、initCommand=`clear && <恢复命令>`，同 TS 的 PANE_SPEC_MIME）
    pub fn tab_spec(&self) -> TabSpec {
        TabSpec {
            kind: TabKind::Resume,
            cwd: self.cwd.clone(),
            init_command: Some(resume_init_command(&self.session_id, self.tool_opt(), None)),
            session_id: Some(self.session_id.clone()),
            session_short_id: Some(self.short_id.clone()),
        }
    }
}

/// 侧栏宽度拖动条被拖着
#[derive(Clone)]
struct ResizeDrag;

/// 滚动条滑块被拖着
#[derive(Clone)]
struct ThumbDrag;

/// 弹出的东西（同一时刻只有一个）
#[derive(Clone)]
enum Popup {
    /// 「显示选项」菜单
    Options,
    /// 会话行右键
    SessionMenu { at: Point<Pixels>, session_id: String },
    /// 项目头右键
    ProjectMenu { at: Point<Pixels>, key: String, cwd: String },
    /// 项目头「+」：选 Claude / Codex / opencode
    ToolPicker { at: Point<Pixels>, cwd: String },
}

/// 悬停卡：哪条会话、左上角在哪
#[derive(Clone)]
struct HoverCard {
    session_id: String,
    at: Point<Pixels>,
}

pub struct SidebarView {
    state: Entity<AppState>,
    search: Entity<SearchInput>,
    query: String,
    list_focus: FocusHandle,
    menu_focus: FocusHandle,
    list: ListState,
    tree: Tree,
    /// 每项的 top（tree::tops），最后一个是总高
    tops: Vec<f32>,
    heights: Vec<f32>,
    /// 项目视图里全部项目组的折叠键（「只看这个项目」用）
    project_keys: Vec<String>,
    /// (折叠键, 有没有活跃会话)：一键展开 / 折叠全部要用
    project_active: Vec<(String, bool)>,
    /// 状态视图里可折叠的组 id（置顶 / 已打开 / 需要回应 / … / 日期段）
    group_ids: Vec<String>,
    /// 键盘选中（和「当前打开的」是两个正交状态）
    selected: Option<String>,
    /// ⌘-click / ⇧-click multi-selection for batch archive (#294); empty = plain single selection
    multi: multi_select::MultiSelect,
    popup: Option<Popup>,
    /// 点在菜单外关掉菜单的那次按下的位置：同一次按下落在「显示选项」按钮上时不要又打开
    closed_by_outside_at: Option<Point<Pixels>>,
    hover: Option<HoverCard>,
    hover_task: Option<Task<()>>,
    /// 鼠标现在停在哪一行（#243：进出事件的先后顺序随移动方向变，按「在哪一行」判断才稳）
    hover_tracker: hover::HoverTracker,
    refreshing: bool,
    resizing: bool,
    /// 鼠标在拖宽条上悬停（标题栏的竖线跟着亮，见 workspace::titlebar::TitlebarResizerHot）
    resizer_hovered: bool,
    /// 滚动条显形（滚动后 900ms 淡出，同 scrollActivity.ts）
    scroll_active: bool,
    scroll_task: Option<Task<()>>,
    thumb_dragging: bool,
    /// 按下滑块时鼠标在滑块里的纵向偏移
    thumb_grab: f32,
    /// 侧栏本体在窗口里的位置（上一帧），浮层定位用
    aside_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    pending_focus_search: bool,
    /// ⌘L 之后等行真的布局出来再滚（最多重试几帧，同 TS 的 10 帧重试）
    /// (目标会话, 还能重试几帧, 目标是不是已归档)
    pending_reveal: Option<(String, u8, bool)>,
    pending_focus_list: bool,
    /// 需要回应 / 进行中 / 空闲三组的已确认分类 + 进组序号（#286），`rebuild` 每次都要推进它再分组，
    /// 不能跟着重算（否则每次都当第一次看到，稳定顺序和去抖都白做）
    active_entry: HashMap<String, groups::ActiveEntry>,
    active_entry_seq: u64,
    /// 上次项目视图里活跃项目的顺序，下次排序沿用，项目不会因为 mtime 刷新互相换位置
    project_order: Vec<String>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SidebarEvent> for SidebarView {}

impl Focusable for SidebarView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.list_focus.clone()
    }
}

/// toast 走 D 浮层包（时长常量在 overlays::toast，照 Tauri 版）
fn toast(msg: String, ms: u64, cx: &mut App) {
    crate::overlays::show_toast(msg, ms, cx);
}

impl SidebarView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(SearchInput::new);
        let list = ListState::new(0, ListAlignment::Top, px(200.));
        let weak: WeakEntity<Self> = cx.entity().downgrade();
        list.set_scroll_handler(move |_, _, cx| {
            if let Some(v) = weak.upgrade() {
                v.update(cx, |this, cx| this.on_scrolled(cx));
            }
        });
        let subs = vec![
            cx.observe(&state, |this, _, cx| {
                this.pin_new_project_defaults(cx);
                this.rebuild(cx);
                cx.notify();
            }),
            cx.subscribe(&state, |this, _, ev: &AppEvent, cx| {
                if matches!(ev, AppEvent::SessionsChanged) && this.refreshing {
                    this.refreshing = false;
                    cx.notify();
                }
            }),
            cx.subscribe(&search, |this, _, ev: &SearchEvent, cx| match ev {
                SearchEvent::Changed(q) => {
                    this.query = q.clone();
                    this.rebuild(cx);
                    cx.notify();
                }
                SearchEvent::ToList => {
                    this.pending_focus_list = true;
                    this.selected = this.tree.order.first().and_then(|&r| this.session_id_at(r, cx));
                    this.scroll_selected_into_view(cx);
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            state,
            search,
            query: String::new(),
            list_focus: cx.focus_handle(),
            menu_focus: cx.focus_handle(),
            list,
            tree: Tree::default(),
            tops: vec![0.0],
            heights: Vec::new(),
            project_keys: Vec::new(),
            project_active: Vec::new(),
            group_ids: Vec::new(),
            selected: None,
            multi: multi_select::MultiSelect::default(),
            popup: None,
            closed_by_outside_at: None,
            hover: None,
            hover_task: None,
            hover_tracker: hover::HoverTracker::default(),
            refreshing: false,
            resizing: false,
            resizer_hovered: false,
            scroll_active: false,
            scroll_task: None,
            thumb_dragging: false,
            thumb_grab: 0.0,
            aside_bounds: Default::default(),
            pending_focus_search: false,
            pending_reveal: None,
            pending_focus_list: false,
            active_entry: HashMap::new(),
            active_entry_seq: 0,
            project_order: Vec::new(),
            _subs: subs,
        };
        this.rebuild(cx);
        this
    }

    fn session_id_at(&self, row: usize, cx: &App) -> Option<String> {
        self.state.read(cx).sessions.get(row).map(|m| m.session_id.clone())
    }

    fn row_of(&self, id: &str, cx: &App) -> Option<usize> {
        self.state.read(cx).sessions.iter().position(|m| m.session_id == id)
    }

    fn active_session_id(&self, cx: &App) -> Option<String> {
        self.state.read(cx).workspace.active_tab().and_then(|t| t.session_id.clone())
    }

    // ---------- 数据 → 拍平的列表 ----------

    /// 项目组第一次出现时写下它的默认展开态，之后活动不再改它（`collapse::pin_project_defaults`）。
    /// 放在状态变化的回调里做，不放在渲染里：渲染只拿到 `&App`，写 prefs 要 `&mut Context`
    fn pin_new_project_defaults(&mut self, cx: &mut Context<Self>) {
        let groups: Vec<(String, bool)> = {
            let s = self.state.read(cx);
            let rows = filter_sessions(&s.sessions, "", s.prefs.sidebar.show_archived);
            project_groups(&s.sessions, &rows, &self.active_entry, &self.project_order).iter().map(|pg| (pg.key(), pg.has_active)).collect()
        };
        let current = self.state.read(cx).prefs.sidebar.proj_collapsed.clone();
        if let Some(next) = collapse::pin_project_defaults(&current, &groups) {
            self.update_prefs(cx, |p| p.proj_collapsed = next);
        }
    }

    /// 重算分组 / 拍平，并把变化的那段告诉虚拟列表
    fn rebuild(&mut self, cx: &App) {
        let s = self.state.read(cx);
        let p = &s.prefs.sidebar;
        let list = &s.sessions;
        let filtered = filter_sessions(list, &self.query, p.show_archived);
        let opened: HashMap<String, usize> = opened_order(&s.workspace.state).into_iter().enumerate().map(|(i, id)| (id, i)).collect();
        let pinned: HashSet<String> = s.prefs.pinned_sessions.iter().cloned().collect();
        let sort = SortKey::parse(&p.sort);
        let (active_entry, next_seq) = groups::advance_active_entry(&self.active_entry, list, self.active_entry_seq);
        self.active_entry = active_entry;
        self.active_entry_seq = next_seq;
        let g = status_groups(list, &filtered, &opened, &pinned, sort, &self.active_entry);
        let project_view = p.view == "project";
        let group = |id: &str, label: &str, warn: bool, rows: &[usize]| TreeGroup { id: id.into(), label: label.into(), warn, rows: rows.to_vec() };
        let top = vec![group("pinned", &tr!("sidebar.menu.pin"), false, &g.pinned), group("opened", &tr!("sidebar.group.opened"), false, &g.opened)];
        let (mut labeled, mut history, mut projects) = (Vec::new(), Vec::new(), Vec::new());
        self.project_keys.clear();
        self.project_active.clear();
        if project_view {
            // 项目组里列全部会话，包括已打开 / 置顶的（它们同时也在顶部组里，#259）：定位时才能展开它所在的项目目录
            let groups = project_groups(list, &filtered, &self.active_entry, &self.project_order);
            self.project_order = groups::next_project_order(&self.project_order, &groups);
            for pg in groups {
                let key = pg.key();
                self.project_keys.push(key.clone());
                self.project_active.push((key.clone(), pg.has_active));
                projects.push(TreeProject {
                    collapsed: collapse::is_project_collapsed(&p.proj_collapsed, &key, pg.has_active),
                    cwd: pg.cwd(list),
                    key,
                    name: pg.name,
                    has_active: pg.has_active,
                    rows: pg.rows,
                });
            }
        } else {
            labeled = vec![
                group("attention", &tr!("sidebar.group.attention"), true, &g.attention),
                group("busy", &groups::status_label::busy(), false, &g.busy),
                group("idle", &groups::status_label::idle(), false, &g.idle),
            ];
            // 历史按日期分段只在「最近活动」排序时做；别的排序是一个没有标题、不可折叠的组
            history = if sort == SortKey::Recent {
                day_buckets(list, &g.history, now_secs()).into_iter().map(|b| TreeGroup { id: b.id, label: b.label, warn: false, rows: b.rows }).collect()
            } else {
                vec![group("history", "", false, &g.history)]
            };
        }
        let empty_text = tree::empty_text(s.loaded, !self.query.trim().is_empty(), !s.tools.unreadable_dirs().is_empty());
        self.group_ids = top.iter().chain(labeled.iter()).chain(history.iter()).map(|g| g.id.clone()).collect();
        let tree = flatten(&TreeInput {
            compact_rows: tree::compact_rows(p.row_project, p.row_short_id, p.row_branch),
            top,
            project_view,
            labeled,
            history,
            projects,
            collapsed_groups: &p.group_collapsed,
            filtered_count: filtered.len(),
            empty_text: empty_text.into(),
        });
        let heights: Vec<f32> = tree.items.iter().map(|i| i.height()).collect();
        if let Some((range, count)) = tree::splice_plan(&self.heights, &heights) {
            self.list.splice(range, count);
        }
        self.tops = tree::tops(&tree.items);
        self.heights = heights;
        if !self.multi.is_empty() {
            // rows that left the list (archived away, searched out) leave the multi-selection
            let listed: HashSet<&str> = tree.membership.keys().filter_map(|&r| list.get(r)).map(|m| m.session_id.as_str()).collect();
            self.multi.retain(|id| listed.contains(id));
        }
        self.tree = tree;
    }

    // ---------- 偏好 ----------

    fn update_prefs(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut crate::persist::state::SidebarPrefs)) {
        self.state.update(cx, |s, cx| s.update_prefs(cx, |p| f(&mut p.sidebar)));
    }

    fn toggle_group(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_string();
        self.update_prefs(cx, |p| {
            if let Some(i) = p.group_collapsed.iter().position(|x| *x == id) {
                p.group_collapsed.remove(i);
            } else {
                p.group_collapsed.push(id);
            }
        });
    }

    fn toggle_project(&mut self, key: &str, has_active: bool, cx: &mut Context<Self>) {
        let key = key.to_string();
        self.update_prefs(cx, |p| p.proj_collapsed = collapse::toggle_project_collapsed(&p.proj_collapsed, &key, has_active));
    }

    /// 一键展开 / 折叠全部分组（⌘⇧E / 头部按钮，#238）：有折叠的 → 全展开，否则全折叠
    pub fn toggle_all_groups(&mut self, cx: &mut Context<Self>) {
        if self.state.read(cx).prefs.sidebar.view == "project" {
            let projects = self.project_active.clone();
            self.update_prefs(cx, |p| p.proj_collapsed = collapse::toggle_all_projects(&p.proj_collapsed, &projects));
        } else {
            let ids = self.group_ids.clone();
            self.update_prefs(cx, |p| p.group_collapsed = collapse::toggle_all_groups(&p.group_collapsed, &ids));
        }
    }

    fn only_this_project(&mut self, key: &str, cx: &mut Context<Self>) {
        let (keys, key) = (self.project_keys.clone(), key.to_string());
        self.update_prefs(cx, |p| p.proj_collapsed = collapse::collapse_other_projects(&p.proj_collapsed, &keys, &key));
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refreshing = true;
        self.state.update(cx, |s, cx| s.refresh(cx));
        cx.notify();
    }

    // ---------- 打开会话 ----------

    /// 同 App.tsx 的 openResumeTab：已经开着就切过去；在外面跑着（有 pid）就拒绝重复启动；
    /// 否则先补存储路径的软链再开 resume tab（刻意不预检 cwd 在不在，由终端那道闸统一判）
    pub fn open_session(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // the same decision as ⌘K (#291): a tab bound to the session, or the tab its running process is in
        // (`MAKIT_PTY_ID`), is switched to; only otherwise a resume tab is opened. The sidebar used to decide on its
        // own with a narrower rule and could open a second tab for a session that was already in one.
        crate::overlays::session_ops::open_session(id, window, cx);
    }

    /// ⌘Enter 左右 / ⇧Enter 上下分屏打开（同 treeOnOpenSessionInSplit：在当前 pane 后面分出一个）。走
    /// `session_ops::open_session_split`（和 ⌘K 的分屏打开共用一份，#D-2106 顺手把这里重复的 `TabSpec` 拼装去掉）
    fn open_split(&mut self, id: &str, dir: Dir, window: &mut Window, cx: &mut Context<Self>) {
        crate::overlays::session_ops::open_session_split(id, dir, window, cx);
    }

    fn new_session_in(&mut self, cwd: &str, tool: &str, cx: &mut Context<Self>) {
        let tool = makit_core::ai_provider::tool_arg(tool);
        self.state.update(cx, |s, cx| {
            s.workspace.open_new_session(cwd, tool, None, None);
            s.workspace_changed(cx);
        });
    }

    fn new_shell_in(&mut self, cwd: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            s.workspace.open_shell(cwd);
            s.workspace_changed(cx);
        });
    }

    // ---------- multi-selection (#294) ----------

    /// ⌘-click / ⇧-click on a session row. Moves the keyboard selection there too, without opening it
    fn multi_click(&mut self, id: &str, range: bool, window: &mut Window, cx: &mut Context<Self>) {
        let cur = self.selected.clone();
        if range {
            let order: Vec<String> = self.tree.order.iter().filter_map(|&r| self.session_id_at(r, cx)).collect();
            self.multi.select_range(&order, id, cur.as_deref());
        } else {
            self.multi.toggle(id, cur.as_deref());
        }
        self.selected = Some(id.to_string());
        self.list_focus.focus(window);
        cx.notify();
    }

    /// The right-click menu acts on the multi-selection when the row is part of one (of two or more)
    fn menu_targets_multi(&self, id: &str) -> bool {
        self.multi.len() > 1 && self.multi.contains(id)
    }

    fn multi_candidates(&self, cx: &App) -> Vec<multi_select::Candidate> {
        let s = self.state.read(cx);
        let opened: HashSet<String> = opened_order(&s.workspace.state).into_iter().collect();
        self.multi
            .ids()
            .iter()
            .filter_map(|id| s.session(id))
            .map(|m| multi_select::Candidate {
                id: m.session_id.clone(),
                archived: m.archived,
                pinned: s.is_pinned(&m.session_id),
                running: m.running,
                opened: opened.contains(&m.session_id),
            })
            .collect()
    }

    fn archive_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let plan = multi_select::plan_archive(&self.multi_candidates(cx));
        crate::overlays::session_ops::archive_sessions(plan.ids, plan.active, plan.pinned_skipped, window, cx);
    }

    fn unarchive_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(ids) = multi_select::unarchive_ids(&self.multi_candidates(cx)) {
            crate::overlays::session_ops::unarchive_sessions(ids, cx);
        }
    }

    fn toggle_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.toggle_pin(id, cx));
    }

    fn copy(&self, text: String, cx: &mut Context<Self>) {
        // 侧栏菜单里的复制是静默的，不弹 toast（清单 M 节）
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
    }

    fn reveal_in_finder(&self, path: String) {
        let _ = makit_core::paths::open_path(path, true);
    }

    /// 复制恢复命令：`cd <cwd> && <恢复命令>`（cwd 优先用 last_cwd）
    fn resume_command_line(m: &SessionMeta) -> String {
        let cwd = if m.last_cwd.is_empty() { &m.cwd } else { &m.last_cwd };
        format!("cd {cwd} && {}", resume_cmd(&m.session_id, makit_core::ai_provider::tool_arg(&m.tool), None))
    }

    // ---------- 键盘导航（D7）----------

    fn move_selection(&mut self, down: bool, cx: &mut Context<Self>) {
        let cur = self.selected.as_deref().and_then(|id| self.row_of(id, cx));
        let next = tree::move_selection(&self.tree.order, cur, down);
        self.multi.clear();
        self.selected = next.and_then(|r| self.session_id_at(r, cx));
        self.scroll_selected_into_view(cx);
        cx.notify();
    }

    fn viewport_h(&self) -> f32 {
        f32::from(self.list.viewport_bounds().size.height)
    }

    fn scroll_top(&self) -> f32 {
        let o = self.list.logical_scroll_top();
        self.tops.get(o.item_ix).copied().unwrap_or(0.0) + f32::from(o.offset_in_item)
    }

    fn set_scroll_top(&mut self, y: f32) {
        let (ix, off) = tree::offset_to_item(&self.tops, y);
        self.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: gpui::px(off) });
    }

    /// 选中行滚进视野（block: nearest）
    fn scroll_selected_into_view(&mut self, cx: &App) {
        let Some(row) = self.selected.as_deref().and_then(|id| self.row_of(id, cx)) else { return };
        let Some(ix) = self.tree.item_of_row(row) else { return };
        if let Some(y) = tree::reveal_nearest(&self.tops, ix, self.scroll_top(), self.viewport_h()) {
            self.set_scroll_top(y);
        }
    }

    fn selected_meta(&self, cx: &App) -> Option<(usize, SessionMeta)> {
        let id = self.selected.as_deref()?;
        let row = self.row_of(id, cx)?;
        // 只认过滤后还在列表里的（折叠组里的也算，它仍在 membership 里）
        self.tree.membership.contains_key(&row).then(|| (row, self.state.read(cx).sessions[row].clone()))
    }

    /// ← / →：折叠 / 展开选中项所在的组；已经是目标状态就不动；不分段的历史组是 no-op。
    /// ← 之后**故意不清选中**：紧接着按 → 还能沿同一条路找回这个组
    fn collapse_selected_group(&mut self, want_collapsed: bool, cx: &mut Context<Self>) {
        let Some((row, _)) = self.selected_meta(cx) else { return };
        match self.tree.membership.get(&row).cloned() {
            Some(GroupRef::Project { key, has_active }) => {
                let now = collapse::is_project_collapsed(&self.state.read(cx).prefs.sidebar.proj_collapsed, &key, has_active);
                if now != want_collapsed {
                    self.toggle_project(&key, has_active, cx);
                }
            }
            Some(GroupRef::Status(id)) => {
                let now = self.state.read(cx).prefs.sidebar.group_collapsed.contains(&id);
                if now != want_collapsed {
                    self.toggle_group(&id, cx);
                }
            }
            _ => {}
        }
    }

    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.multi.clear();
        self.hover = None;
        self.hover_task = None;
        cx.emit(SidebarEvent::ReturnFocus);
        cx.notify();
    }

    // ---------- ⌘⇧F / ⌘L（根视图转发过来）----------

    /// ⌘⇧F：展开侧栏（根视图做）、聚焦搜索框并全选。侧栏可能这一帧才重新出现，所以挪到 render 里做
    pub fn request_focus_search(&mut self, cx: &mut Context<Self>) {
        self.pending_focus_search = true;
        cx.notify();
    }

    /// ⌘L（revealSidebarSession + revealTrigger）：清空搜索和「显示已归档」，选中当前会话、焦点进侧栏，
    /// 展开它所在的项目组（`expand_project_for_reveal`，默认展开的不写显式态）和被折叠的状态组，滚到正中
    pub fn reveal_active(&mut self, cx: &mut Context<Self>) {
        let id = self.active_session_id(cx);
        self.reveal_session(id, cx);
    }

    /// 定位到指定会话（⌘L 传当前会话；通知中心跳转时会话不在任何标签里，传那条通知的会话）
    ///
    /// 清空搜索；「显示已归档」按目标决定（目标是已归档会话就打开，否则关掉）；展开它所在的项目组 / 状态组；滚到正中。
    /// **提示只在知道结果之后才弹**（#259）：列表里没有这条会话 → 立刻说没找到；找到了 → 等行真的画出来（`apply_pending_reveal`）再说已定位
    pub fn reveal_session(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_text("", cx));
        self.query.clear();
        let target_archived = id.as_deref().and_then(|id| self.row_of(id, cx)).map(|row| self.state.read(cx).sessions[row].archived).unwrap_or(false);
        let want_archived = groups::reveal_show_archived(target_archived);
        if self.state.read(cx).prefs.sidebar.show_archived != want_archived {
            self.update_prefs(cx, |p| p.show_archived = want_archived);
        }
        let Some(id) = id else {
            self.rebuild(cx);
            cx.notify();
            return;
        };
        self.rebuild(cx);
        let Some(row) = self.row_of(&id, cx) else {
            toast(groups::reveal_message(groups::RevealResult::NotInList).into(), crate::overlays::toast::REVEALED, cx);
            cx.notify();
            return;
        };
        match self.tree.membership.get(&row).cloned() {
            Some(GroupRef::Project { key, has_active }) => {
                let set = self.state.read(cx).prefs.sidebar.proj_collapsed.clone();
                if let Some(next) = collapse::expand_project_for_reveal(&set, &key, has_active) {
                    self.update_prefs(cx, |p| p.proj_collapsed = next);
                }
            }
            Some(GroupRef::Status(gid)) if self.state.read(cx).prefs.sidebar.group_collapsed.contains(&gid) => {
                self.update_prefs(cx, |p| p.group_collapsed.retain(|x| *x != gid));
            }
            _ => {}
        }
        self.selected = Some(id.clone());
        self.pending_reveal = Some((id, 10, target_archived));
        self.pending_focus_list = true;
        cx.notify();
    }

    /// render 里跑：把 ⌘L 的目标行滚到正中，并**这时才**告诉用户结果。行还没出现（侧栏刚展开、视口高还是 0）就下一帧再试，
    /// 试完还没有就说没能定位（以前这里静默放弃，提示却早就说了「已定位」）
    fn apply_pending_reveal(&mut self, cx: &mut Context<Self>) {
        let Some((id, tries, archived)) = self.pending_reveal.take() else { return };
        let ix = self.row_of(&id, cx).and_then(|r| self.tree.item_of_row(r));
        let vh = self.viewport_h();
        match ix {
            Some(ix) if vh > 0.0 => {
                let y = tree::center_scroll_top(&self.tops, ix, vh);
                self.set_scroll_top(y);
                let result = if archived { groups::RevealResult::LocatedArchived } else { groups::RevealResult::Located };
                toast(groups::reveal_message(result).into(), crate::overlays::toast::REVEALED, cx);
            }
            _ if tries > 0 => {
                self.pending_reveal = Some((id, tries - 1, archived));
                cx.notify();
            }
            _ => toast(groups::reveal_message(groups::RevealResult::NotShown).into(), crate::overlays::toast::REVEALED, cx),
        }
    }

    // ---------- 悬停卡（D5）----------

    fn row_hovered(&mut self, item_ix: usize, session_id: String, hovered: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !hovered {
            // 离开行：200ms 后关（同一个定时器，顺带取消还没出来的卡片）。
            // 但只认「离开的正是现在所在的行」：往下移时 GPUI 先发「进下一行」再发「出上一行」，
            // 那个迟到的「出上一行」要是也排关，就把刚排上的「开下一行」顶掉了（#243）
            if self.hover_tracker.leave(&session_id) == hover::HoverCmd::Close {
                self.schedule_hover_close(cx);
            }
            return;
        }
        self.hover_tracker.enter(&session_id);
        let mode = self.state.read(cx).prefs.sidebar.hover_mode.clone();
        let Some(delay) = hover::hover_delay_ms(&mode, window.modifiers().platform) else { return };
        self.hover_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(delay)).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let pointer_y = f32::from(window.mouse_position().y);
                this.show_hover(item_ix, session_id, Some(pointer_y), window, cx);
            });
        }));
    }

    fn schedule_hover_close(&mut self, cx: &mut Context<Self>) {
        self.hover_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(hover::HOVER_CLOSE_MS)).await;
            let _ = this.update(cx, |this, cx| {
                this.hover = None;
                cx.notify();
            });
        }));
    }

    /// `pointer_y`：鼠标触发时传实际指针高度（#278，夹在行范围内，防万一延迟期间指针已经移出这一行）；
    /// 键盘触发（`toggle_hover_for_selected`）传 `None`，position 仍按行的矩形来——这一条路径根本没有鼠标事件
    fn show_hover(&mut self, item_ix: usize, session_id: String, pointer_y: Option<f32>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.list.bounds_for_item(item_ix) else { return };
        let y = pointer_y.unwrap_or_else(|| f32::from(b.top())).clamp(f32::from(b.top()), f32::from(b.bottom()));
        // 行的 li 左右各缩进 4px：卡片贴 li 右边 +4 = 列表项右边
        let (x, y) = hover::card_origin(f32::from(b.right()) - 4.0, y, f32::from(window.viewport_size().height));
        self.hover = Some(HoverCard { session_id, at: Point::new(gpui::px(x), gpui::px(y)) });
        cx.notify();
    }

    /// Space：在选中行旁打开 / 关闭卡片（位置取行的矩形，不是鼠标）
    fn toggle_hover_for_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row, m)) = self.selected_meta(cx) else { return };
        if self.hover.as_ref().is_some_and(|h| h.session_id == m.session_id) {
            self.hover = None;
            cx.notify();
            return;
        }
        let Some(ix) = self.tree.item_of_row(row) else { return };
        self.hover_task = None;
        self.show_hover(ix, m.session_id, None, window, cx);
    }

    // ---------- 滚动 ----------

    fn on_scrolled(&mut self, cx: &mut Context<Self>) {
        // 卡片打开后滚动就关掉（行的位置变了）
        if self.hover.take().is_some() {
            self.hover_task = None;
        }
        self.scroll_active = true;
        self.scroll_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(900)).await;
            let _ = this.update(cx, |this, cx| {
                this.scroll_active = false;
                cx.notify();
            });
        }));
        cx.notify();
    }

    // ---------- 弹出菜单 ----------

    fn open_popup(&mut self, p: Popup, window: &mut Window, cx: &mut Context<Self>) {
        self.popup = Some(p);
        self.hover = None;
        self.hover_task = None;
        self.menu_focus.focus(window);
        cx.notify();
    }

    fn close_popup(&mut self, cx: &mut Context<Self>) {
        if self.popup.take().is_some() {
            cx.notify();
        }
    }
}

impl SidebarView {
    /// 自检用的摘要：`行数 / 会话行数 / 选中 / 搜索词 / 组头`
    pub fn debug_summary(&self, cx: &App) -> String {
        let headers: Vec<String> = self
            .tree
            .items
            .iter()
            .filter_map(|i| match i {
                tree::Item::GroupHeader { label, count, collapsed, .. } => Some(format!("{label}{}{count}", if *collapsed { "-" } else { "+" })),
                tree::Item::ProjectHeader { name, count, collapsed, .. } => Some(format!("P:{name}{}{count}", if *collapsed { "-" } else { "+" })),
                _ => None,
            })
            .collect();
        let sel = self.selected.as_deref().and_then(|id| self.state.read(cx).session(id)).map(|m| m.short_id.clone());
        format!(
            "items={} rows={} selected={:?} query={:?} popup={} hover={} [{}]",
            self.tree.items.len(),
            self.tree.order.len(),
            sel,
            self.query,
            self.popup.is_some(),
            self.hover.is_some(),
            headers.join(" ")
        )
    }

    /// 自检：滚动（同滚轮），并走一遍滚动后的处理（关悬停卡、滚动条显形）
    pub fn debug_scroll_by(&mut self, dy: f32, cx: &mut Context<Self>) {
        self.list.scroll_by(gpui::px(dy));
        self.on_scrolled(cx);
    }

    pub fn debug_focus_list(&self, window: &mut Window) {
        self.list_focus.focus(window);
    }

    pub fn debug_rows(&self) -> usize {
        self.tree.order.len()
    }

    pub fn debug_selected(&self) -> Option<String> {
        self.selected.clone()
    }

    /// 自检：直接定位某条会话（和通知中心跳转同一个入口）
    pub fn debug_reveal(&mut self, id: &str, cx: &mut Context<Self>) {
        self.reveal_session(Some(id.to_string()), cx);
    }

    /// 自检：某条会话「所在的组现在是不是折叠的」和「这一行现在有没有画出来」。
    /// 组折叠 = 项目组按 `collapse::is_project_collapsed`，状态组看 `group_collapsed`；找不到这条会话返回 (None, false)
    pub fn debug_reveal_state(&self, id: &str, cx: &App) -> (Option<bool>, bool) {
        let Some(row) = self.row_of(id, cx) else { return (None, false) };
        let p = &self.state.read(cx).prefs.sidebar;
        let collapsed = match self.tree.membership.get(&row) {
            Some(GroupRef::Project { key, has_active }) => collapse::is_project_collapsed(&p.proj_collapsed, key, *has_active),
            Some(GroupRef::Status(gid)) => p.group_collapsed.contains(gid),
            _ => false,
        };
        (Some(collapsed), self.tree.item_of_row(row).is_some())
    }

    pub fn debug_list_focused(&self, window: &Window) -> bool {
        self.list_focus.is_focused(window)
    }

    pub fn debug_search_focused(&self, window: &Window, cx: &App) -> bool {
        self.search.read(cx).is_focused(window)
    }

    /// 自检：直接往搜索框填字（dispatch_keystroke 不走输入法那条插字的路）
    pub fn debug_set_query(&mut self, q: &str, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_text(q, cx));
    }

    /// 自检：打开某条会话的右键菜单 / 悬停卡
    pub fn debug_open_menu(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_popup(Popup::SessionMenu { at: Point::new(px(100.), px(100.)), session_id: id.into() }, window, cx);
    }

    pub fn debug_open_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_popup(Popup::Options, window, cx);
    }
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}
