//! 侧栏的纯逻辑：标题、相对时间、运行状态、过滤、排序、按状态 / 按项目分组、历史按日分段（#221 / #226）。
//!
//! 为什么单独测：规则照搬 WebView 前端的 `sessionTitle.ts` / `relativeTime.ts` / `sessionStatus.ts` /
//! `sidebarGroups.ts` / `SessionTree.tsx`（groupByGitRoot、搜索过滤、排序），两套界面要对同一份数据
//! 给出同样的分组和标题。错了在界面上的样子：会话掉进错的组（在跑的出现在「历史」里）、标题变成
//! `[短 id]`、昨天的会话出现在「今天」下面、时间显示成「200d」—— 肉眼很难对出来。
//! 测试向量逐条移植自 `scripts/test-sidebar-groups.ts`、`test-session-status.ts`、`test-session-title.ts`。

use crate::{tr, ts};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use makit_core::SessionMeta;

/// 状态的**唯一一套叫法**（`sessionStatus.ts` 的 STATUS_LABEL），侧栏和 ⌘K 都从这里取（#187）
pub mod status_label {
    use crate::ts;
    pub fn waiting_approval() -> String {
        ts!("status.waiting_approval")
    }
    pub fn waiting_user() -> String {
        ts!("status.waiting_user")
    }
    pub fn busy() -> String {
        ts!("status.busy")
    }
    pub fn idle() -> String {
        ts!("status.idle")
    }
    pub fn stopped() -> String {
        ts!("status.stopped")
    }
    pub fn archived() -> String {
        ts!("status.archived")
    }
}

/// 在等你的会话具体在等什么：`waiting_for == "user"` 是等你回答问题，其余都是等你批准操作
pub fn waiting_label(waiting_for: &str) -> String {
    if waiting_for == "user" { status_label::waiting_user() } else { status_label::waiting_approval() }
}

/// 状态点的四档，顺序即优先级：等你处理 > 正在跑 > 活着但闲着 > 已停止
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RunState {
    Waiting,
    Busy,
    Idle,
    Stopped,
}

pub fn run_state(running: bool, status: &str, waiting_for: &str) -> RunState {
    // "waiting" + "input needed" is Claude Code just sitting at its prompt, not a real dialog (#308):
    // settle it before classifying, same rule the write gate (`core::link::plan_input`) uses
    let (status, _) = makit_core::running::settle_prompt_wait(status, waiting_for);
    match status {
        "waiting" => RunState::Waiting,
        "busy" => RunState::Busy,
        _ if running => RunState::Idle,
        _ => RunState::Stopped,
    }
}

pub fn meta_state(m: &SessionMeta) -> RunState {
    run_state(m.running, &m.status, &m.waiting_for)
}

impl RunState {
    /// 形状只表达进程生死：实心 = 还活着，空心 = 已停止（`runStateIcon`）
    pub fn icon(self) -> &'static str {
        if self == RunState::Stopped { "○" } else { "●" }
    }

    /// 状态点的 tooltip（`runStateTitle`），开头的词和分组名一致
    pub fn title(self) -> String {
        match self {
            RunState::Waiting => ts!("status.hint.waiting"),
            RunState::Busy => ts!("status.hint.busy"),
            RunState::Idle => ts!("status.hint.idle"),
            RunState::Stopped => ts!("status.hint.stopped"),
        }
    }
}

/// 这一组里有没有活着的会话 —— 决定要不要给这组画状态点那一列（`anyAlive`）
pub fn any_alive<'a>(list: impl IntoIterator<Item = &'a SessionMeta>) -> bool {
    list.into_iter().any(|s| meta_state(s) != RunState::Stopped)
}

/// 压平空白：换行 / 制表符 / 连续空格收成单个空格
pub fn flatten(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 显示名：display_name → 首条用户消息 → `[短 id]`（同 `deriveSessionTabLabel`）
pub fn session_title(display_name: &str, first_user_msg: &str, short_id: &str) -> String {
    if !display_name.trim().is_empty() {
        return flatten(display_name);
    }
    if !first_user_msg.trim().is_empty() {
        return flatten(first_user_msg);
    }
    format!("[{short_id}]")
}

/// 项目名：git 根目录（没有就用 cwd）的最后一段；都没有叫「其他」
pub fn project_name(git_root: &str, cwd: &str) -> String {
    let path = if git_root.is_empty() { cwd } else { git_root };
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if name.is_empty() { tr!("sidebar.group.other").to_string() } else { name.to_string() }
}

/// 同 SessionTree.tsx 的 `basename`：去掉结尾的 `/` 取最后一段，取不到就原样返回
pub fn basename(path: &str) -> String {
    let t = path.trim_end_matches('/');
    match t.rsplit('/').next() {
        Some(last) if !last.is_empty() => last.to_string(),
        _ => path.to_string(),
    }
}

/// 紧凑相对时间（同 `relativeTime.ts`）：刚刚 / 5m / 3h / 2d / 4mo / 1y
pub fn relative_time(mtime: i64, now: i64) -> String {
    let diff = now - mtime;
    if diff < 60 {
        tr!("time.just_now").to_string()
    } else if diff < 3600 {
        format!("{}m", diff / 60)
    } else if diff < 86400 {
        format!("{}h", diff / 3600)
    } else if diff < 86400 * 30 {
        format!("{}d", diff / 86400)
    } else if diff < 86400 * 365 {
        format!("{}mo", diff / (86400 * 30))
    } else {
        format!("{}y", diff / (86400 * 365))
    }
}

// ---------- 过滤 / 排序 ----------

/// 搜索：大小写不敏感，匹配 display_name / short_id / first_user_msg / git_branch / git_root / cwd
/// （SessionTree.tsx 的 `filtered`）。`q` 已经 trim + 转小写，空串表示不过滤
pub fn matches_query(s: &SessionMeta, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    [&s.display_name, &s.short_id, &s.first_user_msg, &s.git_branch, &s.git_root, &s.cwd]
        .iter()
        .any(|f| f.to_lowercase().contains(q))
}

/// 过滤后的下标（保持输入顺序）：不显示已归档时去掉归档的，再按搜索词筛
pub fn filter_sessions(list: &[SessionMeta], query: &str, show_archived: bool) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    (0..list.len()).filter(|&i| (show_archived || !list[i].archived) && matches_query(&list[i], &q)).collect()
}

/// 定位（⌘L / 标签栏的定位按钮 / 通知跳转）的结果（#259）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealResult {
    /// 找到了并滚过去了
    Located,
    /// 找到了，但它是已归档的会话——为了让它出现，把「显示已归档」打开了
    LocatedArchived,
    /// 会话列表里根本没有这条（还没写出第一条消息、或已被清理）
    NotInList,
    /// 在列表里但最终没能在侧栏里画出来
    NotShown,
}

/// 定位前「显示已归档」该设成什么：目标是已归档的会话就必须打开，否则怎么都找不到它；
/// 其它情况仍然是关掉（保持 ⌘L 原来「清掉搜索和归档，露出当前会话」的行为）
pub fn reveal_show_archived(target_archived: bool) -> bool {
    target_archived
}

/// 定位结果对用户说的话。**只有真的定位到了才说「已定位」**：以前不管找没找到都弹，用户看到「已定位」却什么都没发生
pub fn reveal_message(r: RevealResult) -> String {
    match r {
        RevealResult::Located => ts!("sidebar.reveal.located"),
        RevealResult::LocatedArchived => ts!("sidebar.reveal.located_archived"),
        RevealResult::NotInList => ts!("sidebar.reveal.not_in_list"),
        RevealResult::NotShown => ts!("sidebar.reveal.not_shown"),
    }
}

/// 侧栏排序（`makit-tree-sort`）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    /// 最近活动（默认）
    Recent,
    /// 消息数多的在前
    Count,
    /// 首条消息字典序
    FirstMsg,
}

impl SortKey {
    pub fn parse(s: &str) -> Self {
        match s {
            "count" => SortKey::Count,
            "firstMsg" => SortKey::FirstMsg,
            _ => SortKey::Recent,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SortKey::Recent => "recent",
            SortKey::Count => "count",
            SortKey::FirstMsg => "firstMsg",
        }
    }

    /// 同 `sortFn`。firstMsg 在 TS 版是 `localeCompare`（ICU 排序），这里按码点比 ——
    /// 中文开头的消息顺序可能和 WebView 版略有不同（已知差异，见 #226 报告）
    pub fn compare(self, a: &SessionMeta, b: &SessionMeta) -> Ordering {
        match self {
            SortKey::Recent => b.mtime.cmp(&a.mtime),
            SortKey::Count => b.user_msg_count.cmp(&a.user_msg_count),
            SortKey::FirstMsg => a.first_user_msg.cmp(&b.first_user_msg),
        }
    }
}

// ---------- 状态分组链 ----------

/// 按状态分组的结果，每组是 `list` 里的下标
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusGroups {
    pub pinned: Vec<usize>,
    pub opened: Vec<usize>,
    pub attention: Vec<usize>,
    pub busy: Vec<usize>,
    pub idle: Vec<usize>,
    pub history: Vec<usize>,
}

/// 一条会话在「需要回应 / 进行中 / 空闲」三态里的已确认分类 + 进组序号（#286）。只覆盖这三态：
/// 已停止的会话不进这张表（见 `advance_active_entry`），该去哪个历史分组仍由 `status_groups` 原样判断。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveEntry {
    /// 已确认（不是刚读到、还没过两次确认）的分类，分组用它、不用实时 `meta_state`
    pub rs: RunState,
    /// 上次（重新）进入 `rs` 时分配的序号，单调递增；同一分类期间不变
    pub seq: u64,
    /// 上一次读到、但还没确认（和已确认值不一样，且还没连续出现两次）的分类
    pending: Option<RunState>,
}

/// 推进「需要回应 / 进行中 / 空闲」的已确认分类表（#286）。两件事一起做，因为都是同一张表的读写：
///
/// 1. **组内顺序稳定**：`rs` 不变时 `seq` 原样带过去，不会因为 `mtime` 一直刷新就重新分配——
///    `status_groups` 拿 `seq` 排组内顺序，不再拿会抖的 `mtime`。
/// 2. **分类变化要连续读到两次才算数**：分类第一次出现从没见过的会话直接确认（没有「以前」可比）；
///    已经在表里的会话，分类变了先记成 `pending`，下一次再读到同一个新值才真正提交、分配新 `seq`——
///    一次性读到的脏值（比如巡检撞上 claude 写状态文件的中间态）不会让它跳组又跳回来。
///
/// 返回新表和用完的下一个序号（调的人存着，下次调再传进来）。
pub fn advance_active_entry(prev: &HashMap<String, ActiveEntry>, sessions: &[SessionMeta], next_seq: u64) -> (HashMap<String, ActiveEntry>, u64) {
    let mut next_seq = next_seq;
    let mut out = HashMap::with_capacity(sessions.len());
    for m in sessions {
        let raw = meta_state(m);
        if !matches!(raw, RunState::Waiting | RunState::Busy | RunState::Idle) {
            continue;
        }
        let entry = match prev.get(&m.session_id) {
            None => {
                let seq = next_seq;
                next_seq += 1;
                ActiveEntry { rs: raw, seq, pending: None }
            }
            Some(e) if e.rs == raw => ActiveEntry { rs: raw, seq: e.seq, pending: None },
            Some(e) if e.pending == Some(raw) => {
                let seq = next_seq;
                next_seq += 1;
                ActiveEntry { rs: raw, seq, pending: None }
            }
            Some(e) => ActiveEntry { rs: e.rs, seq: e.seq, pending: Some(raw) },
        };
        out.insert(m.session_id.clone(), entry);
    }
    (out, next_seq)
}

/// 按状态分组（`statusGroups`）。链条先到先得，一条会话只进它符合条件的最靠前那一组：
/// 置顶 → 已打开 → 需要回应 → 进行中 → 空闲 → 历史（已停止）。
/// - 置顶 / 已打开 / 历史都按用户选的排序方式排（#304，用户 2026-11-12：所有分组统一生效）
/// - 需要回应 / 进行中 / 空闲**用哪个会话落进哪一组都看 `active` 里确认过的分类，不用实时状态**（#286：
///   巡检偶尔撞上一次性的脏值不该让一行跳组又跳回来）；组内顺序默认按进组顺序稳定（也是 `active`），
///   用户把排序方式从默认的「最近活动」改掉时（数量 / 首条消息）才照那个来——那两种本来就不常变，
///   用户指定了就该照办，不该被这条稳定顺序的规则盖掉
/// - `candidates` 是参与分组的下标（过滤后的），顺序即 JS 里 `list` 的顺序（排序稳定，平手时保持它）
pub fn status_groups(
    list: &[SessionMeta],
    candidates: &[usize],
    opened_index: &HashMap<String, usize>,
    pinned: &HashSet<String>,
    sort: SortKey,
    active: &HashMap<String, ActiveEntry>,
) -> StatusGroups {
    let mut taken: HashSet<usize> = HashSet::new();
    let mut take = |pred: &dyn Fn(&SessionMeta) -> bool, cmp: &dyn Fn(&SessionMeta, &SessionMeta) -> Ordering| {
        let mut out: Vec<usize> = candidates.iter().copied().filter(|i| !taken.contains(i) && pred(&list[*i])).collect();
        taken.extend(out.iter().copied());
        out.sort_by(|&a, &b| cmp(&list[a], &list[b]));
        out
    };
    let user_sort = |a: &SessionMeta, b: &SessionMeta| sort.compare(a, b);
    let committed = |s: &SessionMeta| active.get(&s.session_id).map(|e| e.rs);
    let active_order = |a: &SessionMeta, b: &SessionMeta| -> Ordering {
        if sort != SortKey::Recent {
            return sort.compare(a, b);
        }
        let sa = active.get(&a.session_id).map(|e| e.seq).unwrap_or(0);
        let sb = active.get(&b.session_id).map(|e| e.seq).unwrap_or(0);
        sb.cmp(&sa) // 序号越大越晚进组，排在前面——和原来「越新越靠前」的感觉一致，只是不再跟着 mtime 抖
    };
    StatusGroups {
        pinned: take(&|s| pinned.contains(&s.session_id), &user_sort),
        opened: take(&|s| opened_index.contains_key(&s.session_id), &user_sort),
        attention: take(&|s| committed(s) == Some(RunState::Waiting), &active_order),
        busy: take(&|s| committed(s) == Some(RunState::Busy), &active_order),
        idle: take(&|s| committed(s) == Some(RunState::Idle), &active_order),
        history: take(&|_| true, &user_sort),
    }
}

// ---------- 历史按日期分段 ----------

/// 今天、昨天之外，再单独列出几天（第 2~6 天）；第 7 天起并入「更早」。照 Claude 桌面版
const SINGLE_DAYS: i64 = 7;

#[derive(Clone, Debug, PartialEq)]
pub struct DayBucket {
    /// 存折叠状态用：day-today / day-yesterday / day-YYYY-M-D / day-older
    pub id: String,
    pub label: String,
    pub rows: Vec<usize>,
}

/// 公历日期 → 自 1970-01-01 的天数（Howard Hinnant 的 days_from_civil）。
/// 按「日期」而不是按时间戳相减算天数差，夏令时那一小时天然不影响结果
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// 秒级时间戳 → 本地日历日（年, 月, 日）
pub fn local_ymd(ts: i64) -> (i32, u32, u32) {
    use chrono::{Datelike, TimeZone};
    chrono::Local.timestamp_opt(ts, 0).single().map(|d| (d.year(), d.month(), d.day())).unwrap_or((1970, 1, 1))
}

/// 把历史按**本地日历日**分段（`dayBuckets`）：今天 / 昨天 / 近几天各一天（「9月22日」）/ 更早。
/// 段内保持传入顺序；空段不出现；段按日期新旧排。`ymd` 把时间戳换成本地日期（测试里换成固定时区）
pub fn day_buckets_with(list: &[SessionMeta], rows: &[usize], now: i64, ymd: impl Fn(i64) -> (i32, u32, u32)) -> Vec<DayBucket> {
    let (ny, nm, nd) = ymd(now);
    let today = days_from_civil(ny, nm, nd);
    let mut buckets: Vec<(DayBucket, i64)> = Vec::new();
    for &i in rows {
        let (y, m, d) = ymd(list[i].mtime);
        let diff = today - days_from_civil(y, m, d);
        let (id, label) = if diff <= 0 {
            ("day-today".to_string(), tr!("time.today").to_string())
        } else if diff == 1 {
            ("day-yesterday".to_string(), tr!("time.yesterday").to_string())
        } else if diff < SINGLE_DAYS {
            (format!("day-{y}-{m}-{d}"), ts!("time.month_day", m = m, d = d))
        } else {
            ("day-older".to_string(), tr!("time.older").to_string())
        };
        match buckets.iter_mut().find(|(b, _)| b.id == id) {
            Some((b, newest)) => {
                b.rows.push(i);
                *newest = (*newest).max(list[i].mtime);
            }
            None => buckets.push((DayBucket { id, label, rows: vec![i] }, list[i].mtime)),
        }
    }
    let rank = |id: &str| match id {
        "day-today" => 0,
        "day-yesterday" => 1,
        "day-older" => 3,
        _ => 2,
    };
    buckets.sort_by(|(a, am), (b, bm)| rank(&a.id).cmp(&rank(&b.id)).then(bm.cmp(am)));
    buckets.into_iter().map(|(b, _)| b).collect()
}

pub fn day_buckets(list: &[SessionMeta], rows: &[usize], now: i64) -> Vec<DayBucket> {
    day_buckets_with(list, rows, now, local_ymd)
}

// ---------- 项目视图 ----------

/// 一个项目组（SessionTree.tsx 的 `groupByGitRoot`）
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectGroup {
    pub name: String,
    pub git_root: String,
    /// 组里有没有活着的会话：默认折不折、组排序、要不要画状态列都用它（`anyAlive`）
    pub has_active: bool,
    /// 组内按优先级排好的下标
    pub rows: Vec<usize>,
}

impl ProjectGroup {
    /// 折叠集合里的键（`projectCollapseKey`）
    pub fn key(&self) -> String {
        super::collapse::project_collapse_key(&self.git_root, &self.name)
    }

    /// 右键 / 「+」用的目录：仓库根，没有就用组里第一条的 cwd，再没有就 `~`
    pub fn cwd(&self, list: &[SessionMeta]) -> String {
        if !self.git_root.is_empty() {
            return self.git_root.clone();
        }
        self.rows.first().map(|&i| list[i].cwd.clone()).filter(|c| !c.is_empty()).unwrap_or_else(|| "~".into())
    }
}

/// 按 git_root 分组：空 git_root 的全进一个组（名字取第一条的 cwd basename，再没有叫「其他」）。
///
/// 顺序必须稳定，不能跟着一直刷新的 mtime 和实时状态抖（用户 2026-12-05：「侧边栏项目的顺序一直在变」；#286 只修了状态视图）：
/// - **组内**：需要回应 → 进行中 → 空闲 → 已停止；前三态用 `active` 里确认过的分类和进组序号（新进的在前），不用实时状态和 mtime；
///   已停止的按 mtime（它不会再被写）
/// - **组间**：有活跃的在前。活跃的项目之间沿用 `prev_order`（上一次的顺序），新变成活跃的排到最前（按组内最新 mtime），
///   所以一个项目的会话来回忙闲、两个项目交替写文件，都不会让它们互相换位置；没有活跃的按组内最新 mtime
pub fn project_groups(list: &[SessionMeta], rows: &[usize], active: &HashMap<String, ActiveEntry>, prev_order: &[String]) -> Vec<ProjectGroup> {
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, Vec<usize>> = HashMap::new();
    for &i in rows {
        let key = list[i].git_root.clone();
        map.entry(key.clone())
            .or_insert_with(|| {
                order.push(key);
                Vec::new()
            })
            .push(i);
    }
    let mut groups: Vec<ProjectGroup> = order
        .into_iter()
        .map(|git_root| {
            let mut rows = map.remove(&git_root).unwrap_or_default();
            let name = if git_root.is_empty() {
                let other = ts!("sidebar.group.other");
                let first_cwd = rows.first().map(|&i| list[i].cwd.as_str()).filter(|c| !c.is_empty()).unwrap_or(other.as_str());
                Some(basename(first_cwd)).filter(|n| !n.is_empty()).unwrap_or_else(|| tr!("sidebar.group.other").into())
            } else {
                basename(&git_root)
            };
            let has_active = any_alive(rows.iter().map(|&i| &list[i]));
            rows.sort_by(|&a, &b| stable_priority_compare(&list[a], &list[b], active));
            ProjectGroup { name, git_root, has_active, rows }
        })
        .collect();
    let latest = |g: &ProjectGroup| g.rows.iter().map(|&i| list[i].mtime).max().unwrap_or(i64::MIN);
    let (mut live, mut quiet): (Vec<ProjectGroup>, Vec<ProjectGroup>) = groups.into_iter().partition(|g| g.has_active);
    quiet.sort_by(|a, b| latest(b).cmp(&latest(a)));
    let pos = |g: &ProjectGroup| prev_order.iter().position(|k| *k == g.key());
    // 新变活跃的（上次不在）排最前、按最新 mtime；其余照上次的顺序
    let (mut known, mut fresh): (Vec<ProjectGroup>, Vec<ProjectGroup>) = live.drain(..).partition(|g| pos(g).is_some());
    known.sort_by_key(|g| pos(g));
    fresh.sort_by(|a, b| latest(b).cmp(&latest(a)));
    fresh.into_iter().chain(known).chain(quiet).collect()
}

/// 下一次排序要带的 `prev_order`：这次活跃的项目按显示顺序在前，之后接上以前记过但这次没出现的
/// （搜索过滤暂时藏掉的项目，清掉搜索后回到原来的位置，不是当成新项目跳到最前）
pub fn next_project_order(prev: &[String], groups: &[ProjectGroup]) -> Vec<String> {
    let mut out: Vec<String> = groups.iter().filter(|g| g.has_active).map(|g| g.key()).collect();
    for k in prev {
        if !out.contains(k) {
            out.push(k.clone());
        }
    }
    out
}

/// 项目组内的稳定顺序：分类用确认过的（`active`，没有的退回实时状态），同为活跃态按进组序号（新进的在前），否则按 mtime
fn stable_priority_compare(a: &SessionMeta, b: &SessionMeta, active: &HashMap<String, ActiveEntry>) -> Ordering {
    let ea = active.get(&a.session_id);
    let eb = active.get(&b.session_id);
    let ra = ea.map(|e| e.rs).unwrap_or_else(|| meta_state(a));
    let rb = eb.map(|e| e.rs).unwrap_or_else(|| meta_state(b));
    ra.cmp(&rb).then_with(|| match (ea, eb) {
        (Some(x), Some(y)) => y.seq.cmp(&x.seq),
        _ => b.mtime.cmp(&a.mtime),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::state::sessions::tests::session;

    /// 测试用会话：id、running、status、mtime
    pub fn mk(id: &str, running: bool, status: &str, mtime: i64) -> SessionMeta {
        SessionMeta { running, status: status.into(), mtime, ..session(id) }
    }

    fn ids(list: &[SessionMeta], rows: &[usize]) -> Vec<String> {
        rows.iter().map(|&i| list[i].session_id.clone()).collect()
    }

    fn all_rows(list: &[SessionMeta]) -> Vec<usize> {
        (0..list.len()).collect()
    }

    /// 测试用：当成每条会话第一次被看到（没有「以前」，立刻确认），等价于旧版不记历史的即时分类
    pub fn fresh_active(list: &[SessionMeta]) -> HashMap<String, ActiveEntry> {
        advance_active_entry(&HashMap::new(), list, 0).0
    }

    // ---- scripts/test-session-status.ts ----

    #[test]
    fn run_state_mapping_table() {
        let cases: [(bool, &str, RunState); 8] = [
            (true, "waiting", RunState::Waiting),
            (true, "busy", RunState::Busy),
            (true, "idle", RunState::Idle),
            (false, "idle", RunState::Stopped),
            (true, "", RunState::Idle),
            (false, "", RunState::Stopped),
            (false, "waiting", RunState::Waiting),
            (false, "busy", RunState::Busy),
        ];
        for (running, status, want) in cases {
            assert_eq!(run_state(running, status, ""), want, "running={running} status={status:?}");
            // anyAlive 必须和 runState 的「非 stopped」严格等价
            assert_eq!(any_alive([&mk("x", running, status, 0)]), want != RunState::Stopped);
        }
    }

    #[test]
    fn run_state_settles_input_needed_to_idle() {
        // #308: "waiting" + "input needed" is Claude Code sitting at its prompt, not a real dialog —
        // it must classify (and therefore group / label) exactly like plain idle, not "needs you"
        assert_eq!(run_state(true, "waiting", "input needed"), RunState::Idle);
        // a real approval / question prompt is untouched
        assert_eq!(run_state(true, "waiting", "approval"), RunState::Waiting);
        assert_eq!(run_state(true, "waiting", "user"), RunState::Waiting);
        // same session, found dead: it's Stopped, not Idle — "input needed" only settles a *live* wait
        assert_eq!(run_state(false, "waiting", "input needed"), RunState::Stopped);
    }

    #[test]
    fn icons_and_titles_are_distinct() {
        assert_eq!(RunState::Waiting.icon(), "●");
        assert_eq!(RunState::Busy.icon(), "●");
        assert_eq!(RunState::Idle.icon(), "●");
        assert_eq!(RunState::Stopped.icon(), "○");
        let all = [RunState::Waiting, RunState::Busy, RunState::Idle, RunState::Stopped];
        let titles: HashSet<String> = all.iter().map(|s| s.title()).collect();
        assert_eq!(titles.len(), 4, "四档 tooltip 互不相同");
        assert!(all.iter().all(|s| s.title().chars().count() > 4));
    }

    #[test]
    fn any_alive_by_group() {
        assert!(!any_alive(std::iter::empty()));
        let dead = mk("d", false, "idle", 0);
        let live = mk("l", true, "idle", 0);
        assert!(!any_alive([&dead, &dead]));
        assert!(any_alive([&dead, &live, &dead]));
    }

    // ---- scripts/test-session-title.ts / relativeTime ----

    #[test]
    fn title_falls_back_display_name_then_first_msg_then_short_id() {
        assert_eq!(session_title("改名了", "你好", "abcd"), "改名了");
        assert_eq!(session_title("  ", "帮我\n  看一下\t这个", "abcd"), "帮我 看一下 这个");
        assert_eq!(session_title("", " ", "abcd"), "[abcd]");
    }

    #[test]
    fn project_name_uses_git_root_then_cwd_last_segment() {
        assert_eq!(project_name("/Users/me/makit", "/Users/me/makit/src"), "makit");
        assert_eq!(project_name("", "/Users/me/tmp/"), "tmp");
        assert_eq!(project_name("", ""), "其他");
        assert_eq!(basename("/Users/me/makit/"), "makit");
        assert_eq!(basename(""), "");
        assert_eq!(basename("/"), "/", "取不到最后一段就原样返回（同 TS）");
    }

    #[test]
    fn relative_time_is_compact() {
        let now = 1_000_000_000;
        assert_eq!(relative_time(now - 5, now), "刚刚");
        assert_eq!(relative_time(now - 300, now), "5m");
        assert_eq!(relative_time(now - 3 * 3600, now), "3h");
        assert_eq!(relative_time(now - 2 * 86400, now), "2d");
        assert_eq!(relative_time(now - 200 * 86400, now), "6mo");
        assert_eq!(relative_time(now - 800 * 86400, now), "2y");
    }

    // ---- scripts/test-sidebar-groups.ts ----

    #[test]
    fn status_chain_first_match_wins() {
        let all = vec![
            mk("wait", true, "waiting", 50),
            mk("busy", true, "busy", 40),
            mk("idle", true, "idle", 30),
            mk("dead", false, "", 20),
            mk("pinDead", false, "", 10),
            mk("pinBusy", true, "busy", 60),
            mk("openIdle", true, "idle", 5),
            mk("openPinned", false, "", 70),
        ];
        let opened: HashMap<String, usize> = [("openIdle".to_string(), 0), ("openPinned".to_string(), 1)].into();
        let pinned: HashSet<String> = ["pinDead", "pinBusy", "openPinned"].iter().map(|s| s.to_string()).collect();
        let g = status_groups(&all, &all_rows(&all), &opened, &pinned, SortKey::Recent, &fresh_active(&all));
        assert_eq!(ids(&all, &g.pinned), ["openPinned", "pinBusy", "pinDead"], "置顶在最上面，且拿走所有置顶的（哪怕在跑、哪怕开着）");
        assert_eq!(ids(&all, &g.opened), ["openIdle"], "已打开：置顶拿走的不再重复");
        assert_eq!(ids(&all, &g.attention), ["wait"]);
        assert_eq!(ids(&all, &g.busy), ["busy"]);
        assert_eq!(ids(&all, &g.idle), ["idle"]);
        assert_eq!(ids(&all, &g.history), ["dead"], "历史 = 剩下的已停止");
        let total = g.pinned.len() + g.opened.len() + g.attention.len() + g.busy.len() + g.idle.len() + g.history.len();
        assert_eq!(total, all.len(), "每条会话恰好出现一次");

        let two = vec![mk("a", true, "idle", 1), mk("b", true, "idle", 9)];
        let opened: HashMap<String, usize> = [("a".to_string(), 0), ("b".to_string(), 1)].into();
        let g2 = status_groups(&two, &all_rows(&two), &opened, &HashSet::new(), SortKey::Recent, &fresh_active(&two));
        assert_eq!(ids(&two, &g2.opened), ["b", "a"], "已打开也按用户排序设置排（#304），这里是最近活动在前");
    }

    /// F0 原型的旧用例（已打开 → 需要回应 → 进行中 → 历史，空组不出现），换成新接口照样成立
    #[test]
    fn status_groups_old_prototype_case_still_holds() {
        let rows = vec![
            mk("old", false, "", 10),
            mk("wait", true, "waiting", 20),
            mk("busy", true, "busy", 30),
            mk("idle-open", true, "", 40),
            mk("new", false, "", 50),
        ];
        let opened: HashMap<String, usize> = [("idle-open".to_string(), 0)].into();
        let g = status_groups(&rows, &all_rows(&rows), &opened, &HashSet::new(), SortKey::Recent, &fresh_active(&rows));
        assert_eq!(g.opened, vec![3], "开着又在跑的只出现在「已打开」，不会重复出现在「空闲」");
        assert!(g.idle.is_empty());
        assert_eq!(g.history, vec![4, 0], "历史按最近活动");
    }

    #[test]
    fn user_sort_applies_to_every_group() {
        let mut a = mk("a", false, "", 1);
        a.user_msg_count = 9;
        a.first_user_msg = "b 开头".into();
        let mut b = mk("b", false, "", 5);
        b.user_msg_count = 2;
        b.first_user_msg = "a 开头".into();
        let mut w1 = mk("w1", true, "waiting", 1);
        w1.user_msg_count = 99;
        let w2 = mk("w2", true, "waiting", 9);
        let list = vec![a, b, w1, w2];
        let active = fresh_active(&list);
        let g = status_groups(&list, &all_rows(&list), &HashMap::new(), &HashSet::new(), SortKey::Count, &active);
        assert_eq!(ids(&list, &g.history), ["a", "b"], "按消息数");
        assert_eq!(ids(&list, &g.attention), ["w1", "w2"], "需要回应也按消息数排（#304，用户 2026-11-12：所有分组统一生效）");
        let g = status_groups(&list, &all_rows(&list), &HashMap::new(), &HashSet::new(), SortKey::FirstMsg, &active);
        assert_eq!(ids(&list, &g.history), ["b", "a"], "按首条消息");
    }

    // ---- #286：活跃分组不再跟着一直刷新的 mtime 抖 ----

    #[test]
    fn busy_group_order_is_stable_across_mtime_churn() {
        // 两个同时「进行中」的会话，mtime 来回交替谁更新——组内顺序不该跟着换，这正是用户看到的「一直动来动去」
        let mut active = HashMap::new();
        let mut seq = 0u64;
        for round in 0..5 {
            let (a_mtime, b_mtime) = if round % 2 == 0 { (10, 20) } else { (30, 25) };
            let list = vec![mk("a", true, "busy", a_mtime), mk("b", true, "busy", b_mtime)];
            let (next_active, next_seq) = advance_active_entry(&active, &list, seq);
            active = next_active;
            seq = next_seq;
            let g = status_groups(&list, &all_rows(&list), &HashMap::new(), &HashSet::new(), SortKey::Recent, &active);
            assert_eq!(ids(&list, &g.busy), ["b", "a"], "round {round}：顺序不该跟着交替的 mtime 变");
        }
    }

    #[test]
    fn user_chosen_sort_still_applies_to_active_groups() {
        // 用户把排序方式从默认的「最近活动」改掉时，活跃分组仍然照用户选的来，不被这条稳定顺序盖掉——
        // 和 user_sort_applies_to_every_group 测的是同一条规则，这里专门确认加了 active 参数之后没退步
        let mut w1 = mk("w1", true, "waiting", 1);
        w1.user_msg_count = 1;
        let mut w2 = mk("w2", true, "waiting", 2);
        w2.user_msg_count = 9;
        let list = vec![w1, w2];
        let active = fresh_active(&list); // w1 先进表、序号更小；按进组顺序排的话 w2 该在前
        let g = status_groups(&list, &all_rows(&list), &HashMap::new(), &HashSet::new(), SortKey::Count, &active);
        assert_eq!(ids(&list, &g.attention), ["w2", "w1"], "按消息数排，不按进组顺序");
    }

    #[test]
    fn advance_active_entry_commits_a_new_session_immediately() {
        // 从没见过的会话没有「以前」可比，直接确认，不用等第二次读到
        let a = mk("a", true, "busy", 1);
        let (m, next_seq) = advance_active_entry(&HashMap::new(), &[a], 0);
        assert_eq!(m["a"].rs, RunState::Busy);
        assert_eq!(m["a"].seq, 0);
        assert_eq!(next_seq, 1);
    }

    #[test]
    fn advance_active_entry_ignores_a_value_that_shows_up_once_and_reverts() {
        // #286 副因兜底：巡检撞上一次脏值（这里模拟成 busy → 空状态 → 又变回 busy），不该提交成一次跳组
        let (m0, seq0) = advance_active_entry(&HashMap::new(), &[mk("a", true, "busy", 1)], 0);
        let committed_seq = m0["a"].seq;

        let (m1, seq1) = advance_active_entry(&m0, &[mk("a", true, "", 1)], seq0); // 一次性读到「空闲」
        assert_eq!(m1["a"].rs, RunState::Busy, "只出现一次的新值不提交");
        assert_eq!(m1["a"].seq, committed_seq, "没提交，序号不变");

        let (m2, _) = advance_active_entry(&m1, &[mk("a", true, "busy", 1)], seq1); // 读回原值
        assert_eq!(m2["a"].rs, RunState::Busy);
        assert_eq!(m2["a"].seq, committed_seq, "跟没发生过一样");
    }

    #[test]
    fn advance_active_entry_commits_a_change_seen_twice_in_a_row() {
        // 连续两次都读到同一个新值，才真的算数：真的从 busy 变成 idle
        let (m0, seq0) = advance_active_entry(&HashMap::new(), &[mk("a", true, "busy", 1)], 0);
        let old_seq = m0["a"].seq;

        let (m1, seq1) = advance_active_entry(&m0, &[mk("a", true, "", 1)], seq0); // 第一次读到 idle：记成 pending
        assert_eq!(m1["a"].rs, RunState::Busy, "第一次还不算数");

        let (m2, _) = advance_active_entry(&m1, &[mk("a", true, "", 1)], seq1); // 第二次：确认
        assert_eq!(m2["a"].rs, RunState::Idle);
        assert!(m2["a"].seq > old_seq, "真的换组了，序号要变大（排到前面）");
    }

    #[test]
    fn advance_active_entry_drops_a_session_that_stopped() {
        let (m0, _) = advance_active_entry(&HashMap::new(), &[mk("a", true, "busy", 1)], 0);
        let (m1, _) = advance_active_entry(&m0, &[mk("a", false, "", 1)], 0);
        assert!(!m1.contains_key("a"), "已停止不归这张表管，交给 history 那条老路径");
    }

    /// 固定东八区（无夏令时）的「本地日期」，测试不依赖机器时区
    fn utc8(ts: i64) -> (i32, u32, u32) {
        let days = (ts + 8 * 3600).div_euclid(86400);
        // civil_from_days
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        ((if m <= 2 { y + 1 } else { y }) as i32, m, d)
    }

    /// 东八区本地时间 → 时间戳
    fn t(y: i32, mo: u32, d: u32, h: i64) -> i64 {
        days_from_civil(y, mo, d) * 86400 + h * 3600 - 8 * 3600
    }

    #[test]
    fn civil_roundtrip() {
        for ts in [0i64, 86399, 1_790_000_000, t(2026, 2, 28, 23), t(2024, 2, 29, 1)] {
            let (y, m, d) = utc8(ts);
            assert_eq!(days_from_civil(y, m, d), (ts + 8 * 3600).div_euclid(86400));
        }
        assert_eq!(utc8(t(2026, 9, 24, 10)), (2026, 9, 24));
    }

    #[test]
    fn day_buckets_by_local_calendar_day() {
        let now = t(2026, 9, 24, 10);
        let hist = vec![
            mk("today-early", false, "", t(2026, 9, 24, 0)),
            mk("yest-late", false, "", t(2026, 9, 23, 23)),
            mk("d2", false, "", t(2026, 9, 22, 12)),
            mk("d6", false, "", t(2026, 9, 18, 12)),
            mk("d7", false, "", t(2026, 9, 17, 12)),
            mk("lastMonth", false, "", t(2026, 8, 31, 12)),
        ];
        let b = day_buckets_with(&hist, &all_rows(&hist), now, utc8);
        let labels: Vec<&str> = b.iter().map(|x| x.label.as_str()).collect();
        assert_eq!(labels, ["今天", "昨天", "9月22日", "9月18日", "更早"]);
        assert_eq!(ids(&hist, &b[0].rows), ["today-early"]);
        assert_eq!(ids(&hist, &b[1].rows), ["yest-late"], "跨午夜：不到 24 小时但属于昨天");
        assert_eq!(ids(&hist, &b[4].rows), ["d7", "lastMonth"]);
        assert_eq!([b[0].id.as_str(), b[1].id.as_str(), b[4].id.as_str()], ["day-today", "day-yesterday", "day-older"], "组 id 稳定");
        assert_eq!(b[2].id, "day-2026-9-22");
        assert!(day_buckets_with(&hist, &[], now, utc8).is_empty(), "空段不出现");
        let x = vec![mk("x", false, "", t(2026, 9, 30, 12))];
        let b = day_buckets_with(&x, &[0], t(2026, 10, 1, 8), utc8);
        assert_eq!(b[0].label, "昨天", "跨月的昨天");
    }

    #[test]
    fn day_buckets_sorted_by_date_even_if_input_is_not() {
        let now = t(2026, 9, 24, 10);
        let l = vec![mk("old", false, "", t(2026, 1, 1, 1)), mk("d3", false, "", t(2026, 9, 21, 1)), mk("today", false, "", t(2026, 9, 24, 9)), mk("d2", false, "", t(2026, 9, 22, 1))];
        let b = day_buckets_with(&l, &all_rows(&l), now, utc8);
        assert_eq!(b.iter().map(|x| x.label.as_str()).collect::<Vec<_>>(), ["今天", "9月22日", "9月21日", "更早"]);
    }

    #[test]
    fn priority_sort_in_project() {
        let p = vec![at("s-old", "/r/a", "/r/a", 1, false, ""), at("i", "/r/a", "/r/a", 5, true, "idle"), at("s-new", "/r/a", "/r/a", 9, false, ""), at("w", "/r/a", "/r/a", 2, true, "waiting"), at("b", "/r/a", "/r/a", 3, true, "busy")];
        let g = project_groups(&p, &all_rows(&p), &fresh_active(&p), &[]);
        assert_eq!(ids(&p, &g[0].rows), ["w", "b", "i", "s-new", "s-old"], "需要回应 → 进行中 → 空闲 → 已停止（已停止按 mtime）");
    }

    #[test]
    fn status_vocabulary() {
        use status_label::*;
        assert_eq!([waiting_approval(), waiting_user(), busy(), idle(), stopped(), archived()], ["等待审批", "等待回答", "进行中", "空闲", "已停止", "已归档"]);
        for (key, en) in [
            ("status.waiting_approval", "Waiting for approval"),
            ("status.waiting_user", "Waiting for answer"),
            ("status.busy", "Running"),
            ("status.idle", "Idle"),
            ("status.stopped", "Stopped"),
            ("status.archived", "Archived"),
        ] {
            assert_eq!(ts!(key, locale = "en"), en);
        }
        assert_eq!(waiting_label("user"), "等待回答");
        assert_eq!(waiting_label("permission"), "等待审批");
        assert_eq!(waiting_label(""), "等待审批");
    }

    // ---- SessionTree.tsx：groupByGitRoot / 搜索过滤 ----

    fn at(id: &str, root: &str, cwd: &str, mtime: i64, running: bool, status: &str) -> SessionMeta {
        SessionMeta { git_root: root.into(), cwd: cwd.into(), ..mk(id, running, status, mtime) }
    }

    #[test]
    fn project_groups_active_first_then_latest() {
        let rows = vec![
            at("a-old", "/r/a", "/r/a", 10, false, ""),
            at("b-new", "/r/b", "/r/b", 100, false, ""),
            at("a-idle", "/r/a", "/r/a/x", 5, true, ""),
            at("a-wait", "/r/a", "/r/a", 1, true, "waiting"),
            at("c-new", "/r/c", "/r/c", 200, false, ""),
        ];
        let g = project_groups(&rows, &all_rows(&rows), &fresh_active(&rows), &[]);
        assert_eq!(g.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["a", "c", "b"], "有活跃的在前，其余按组内最新");
        assert_eq!(ids(&rows, &g[0].rows), ["a-wait", "a-idle", "a-old"], "组内按优先级");
        assert!(g[0].has_active && !g[1].has_active);
        assert_eq!(g[0].key(), "/r/a");
        assert_eq!(g[0].cwd(&rows), "/r/a");
    }

    // ---- 项目视图的顺序不跟着 mtime / 实时状态抖（2026-12-05）----

    fn names(g: &[ProjectGroup]) -> Vec<&str> {
        g.iter().map(|g| g.name.as_str()).collect()
    }

    #[test]
    fn two_busy_projects_do_not_swap_when_their_mtimes_alternate() {
        // 两个项目都在跑，谁的文件刚被写谁的 mtime 就更新——旧排序每轮都换位置，这正是用户看到的「顺序一直在变」
        let mut active = HashMap::new();
        let mut seq = 0u64;
        let mut order: Vec<String> = Vec::new();
        let mut first_names: Vec<String> = Vec::new();
        for round in 0..6 {
            let (a, b) = if round % 2 == 0 { (10, 20) } else { (30, 25) };
            let list = vec![at("a1", "/r/a", "/r/a", a, true, "busy"), at("b1", "/r/b", "/r/b", b, true, "busy")];
            let (next, next_seq) = advance_active_entry(&active, &list, seq);
            active = next;
            seq = next_seq;
            let g = project_groups(&list, &all_rows(&list), &active, &order);
            order = next_project_order(&order, &g);
            first_names.push(names(&g).join(","));
        }
        assert!(first_names.iter().all(|n| *n == first_names[0]), "每一轮的项目顺序都该一样：{first_names:?}");
    }

    #[test]
    fn sessions_inside_a_project_do_not_reorder_with_mtime() {
        let mut active = HashMap::new();
        let mut seq = 0u64;
        let mut seen = Vec::new();
        for round in 0..4 {
            let (x, y) = if round % 2 == 0 { (10, 20) } else { (30, 25) };
            let list = vec![at("x", "/r/a", "/r/a", x, true, "busy"), at("y", "/r/a", "/r/a", y, true, "busy")];
            let (next, next_seq) = advance_active_entry(&active, &list, seq);
            active = next;
            seq = next_seq;
            let g = project_groups(&list, &all_rows(&list), &active, &[]);
            seen.push(ids(&list, &g[0].rows));
        }
        assert!(seen.iter().all(|s| *s == seen[0]), "组内顺序不该跟着交替的 mtime 变：{seen:?}");
    }

    #[test]
    fn a_project_that_just_became_active_goes_first_and_the_others_keep_their_order() {
        let list = vec![at("a", "/r/a", "/r/a", 10, true, "busy"), at("b", "/r/b", "/r/b", 99, true, "busy"), at("c", "/r/c", "/r/c", 50, false, "")];
        let active = fresh_active(&list);
        // 上次的顺序是 a 在 b 前：b 的 mtime 更新也不能把它挪到 a 前面
        let prev = vec!["/r/a".to_string(), "/r/b".to_string()];
        let g = project_groups(&list, &all_rows(&list), &active, &prev);
        assert_eq!(names(&g), ["a", "b", "c"]);
        // 新来的活跃项目 d（上次不在）排到最前，a b 的相对顺序不变
        let mut list2 = list.clone();
        list2.push(at("d", "/r/d", "/r/d", 5, true, "busy"));
        let g = project_groups(&list2, &all_rows(&list2), &fresh_active(&list2), &prev);
        assert_eq!(names(&g), ["d", "a", "b", "c"]);
    }

    #[test]
    fn a_project_hidden_by_the_search_keeps_its_place_when_the_search_is_cleared() {
        let list = vec![at("a", "/r/a", "/r/a", 10, true, "busy"), at("b", "/r/b", "/r/b", 20, true, "busy")];
        let active = fresh_active(&list);
        let prev = vec!["/r/a".to_string(), "/r/b".to_string()];
        // 搜索只剩 b：记住的顺序里 a 还在
        let g = project_groups(&list, &[1], &active, &prev);
        let order = next_project_order(&prev, &g);
        assert_eq!(order, ["/r/b", "/r/a"], "这次出现的在前，没出现的接在后面");
        // 清掉搜索：a b 都回来，a 不是「新项目」，不该跳到最前
        let g = project_groups(&list, &all_rows(&list), &active, &order);
        assert_eq!(names(&g), ["b", "a"], "按记住的顺序，而不是 mtime");
    }

    #[test]
    fn a_dirty_status_read_does_not_move_a_session_inside_its_project() {
        // 状态文件写到一半时读到「空闲」：已确认的分类还是「进行中」，组内顺序不该变（和 #286 对状态视图的规则一致）
        let list = vec![at("x", "/r/a", "/r/a", 10, true, "busy"), at("y", "/r/a", "/r/a", 20, true, "busy")];
        let (active, seq) = advance_active_entry(&HashMap::new(), &list, 0);
        let dirty = vec![at("x", "/r/a", "/r/a", 11, true, ""), at("y", "/r/a", "/r/a", 20, true, "busy")];
        let (active, _) = advance_active_entry(&active, &dirty, seq);
        let g = project_groups(&dirty, &all_rows(&dirty), &active, &[]);
        assert_eq!(ids(&dirty, &g[0].rows), ["y", "x"], "x 先进组、y 后进组：y 在前，一次脏读不改变它");
    }

    #[test]
    fn sessions_without_git_root_share_one_group() {
        let rows = vec![at("x", "", "/tmp/foo/", 3, false, ""), at("y", "", "/Users/me/bar", 2, false, ""), at("z", "", "", 1, false, "")];
        let g = project_groups(&rows, &all_rows(&rows), &fresh_active(&rows), &[]);
        assert_eq!(g.len(), 1, "没有 git 仓库的全进一个组");
        assert_eq!(g[0].name, "foo", "组名取第一条的 cwd basename");
        assert_eq!(g[0].key(), "foo", "折叠键退到组名");
        assert_eq!(g[0].cwd(&rows), "/tmp/foo/");
        let only_empty = vec![at("z", "", "", 1, false, "")];
        assert_eq!(project_groups(&only_empty, &[0], &HashMap::new(), &[])[0].name, "其他");
        assert_eq!(project_groups(&only_empty, &[0], &HashMap::new(), &[])[0].cwd(&only_empty), "~");
    }

    #[test]
    fn search_is_case_insensitive_over_six_fields() {
        let mut s = mk("abcd1234", false, "", 0);
        s.display_name = "修 Bug".into();
        s.git_branch = "feat/Sidebar".into();
        s.cwd = "/Users/me/Proj".into();
        s.git_root = "/Users/me/Proj".into();
        s.first_user_msg = "你好".into();
        let list = vec![s, SessionMeta { archived: true, ..mk("arch", false, "", 0) }];
        assert_eq!(filter_sessions(&list, "bug", false), vec![0]);
        assert_eq!(filter_sessions(&list, "SIDEBAR", false), vec![0]);
        assert_eq!(filter_sessions(&list, " proj ", false), vec![0], "前后空白不算");
        assert_eq!(filter_sessions(&list, "ABCD", false), vec![0], "短 id");
        assert_eq!(filter_sessions(&list, "你", false), vec![0]);
        assert!(filter_sessions(&list, "nope", false).is_empty());
        assert_eq!(filter_sessions(&list, "", false), vec![0], "默认不显示已归档");
        assert_eq!(filter_sessions(&list, "", true), vec![0, 1]);
    }

    #[test]
    fn sort_key_parse_roundtrip() {
        for k in [SortKey::Recent, SortKey::Count, SortKey::FirstMsg] {
            assert_eq!(SortKey::parse(k.as_str()), k);
        }
        assert_eq!(SortKey::parse("乱写"), SortKey::Recent);
    }

    /// 为什么要测（#259）：定位说「已定位」却什么都没发生，是用户最直接看到的「定位有问题」
    #[test]
    fn reveal_message_only_says_located_when_it_really_located() {
        assert_eq!(reveal_message(RevealResult::Located), "已定位 session");
        assert!(reveal_message(RevealResult::LocatedArchived).contains("已归档"), "要说清为什么多出了归档的会话");
        for r in [RevealResult::NotInList, RevealResult::NotShown] {
            let m = reveal_message(r);
            assert!(!m.contains("已定位"), "没找到不能说已定位：{m}");
            assert!(m.contains("没有找到") || m.contains("没能"), "{m}");
        }
    }

    #[test]
    fn archived_target_turns_show_archived_on() {
        assert!(reveal_show_archived(true), "目标是已归档的：不打开就找不到它");
        assert!(!reveal_show_archived(false), "别的情况照旧：关掉");
    }
}
