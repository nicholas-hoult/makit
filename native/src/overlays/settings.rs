//! 设置面板 ⌘,（照 App.tsx:2424-2686 + App.css `.settings-*`）。Esc 能关（#224：Tauri 版不能）。
//!
//! 不迁的：「列表显示 → 顶部需要操作区域」开关（`makit-show-attention`，没有任何地方读，#224 死开关）。
//! 系统通知的授权状态 / 请求授权 / 测试通知归 E 通知包：它调 `set_notify_hooks` 接进来，没接之前显示「读取中…」。

use crate::{tr, ts};
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    div, prelude::*, svg, App, AsyncApp, ClickEvent, Context, Entity, EventEmitter, FocusHandle, FontWeight, Global, PathPromptOptions,
    PromptButton, PromptLevel, SharedString, Window,
};
// #277: design sizes follow the whole-interface scale; `open_theme_menu`'s own real-bounds math stays in real
// pixels explicitly, see the comment there.
use crate::ui_scale::px;

use super::shortcuts::{shortcut_groups, ShortcutRow};
use super::style::*;
use super::MenuItem;
use crate::actions::{keymap, overlays as act};
use crate::persist::state::CapacityPrefs;
use crate::state::capacity;
use crate::state::AppState;
use crate::theme::derive::{is_light, ThemeSource};
use crate::theme::{builtin::builtin_themes, itermcolors::import_itermcolors, ActiveTheme, Theme};

// ---------- 纯逻辑 ----------

// pane 落点图标套的数据在 `workspace::flash`（闪牌也用它），这里只引用，不再留第二份
use crate::workspace::flash::{pane_icons_for, PANE_ICON_SETS};

/// 导入的主题按 id 同名覆盖（位置不变），新的追加在后
pub fn upsert_imported(list: &[ThemeSource], t: ThemeSource) -> Vec<ThemeSource> {
    let mut out = list.to_vec();
    match out.iter_mut().find(|x| x.id == t.id) {
        Some(x) => *x = t,
        None => out.push(t),
    }
    out
}

/// 主题菜单里的显示顺序：深色内置 → 浅色内置 → 导入（和 `open_theme_menu` 一致）
pub fn theme_menu_order(imported: &[ThemeSource]) -> Vec<String> {
    let builtin = builtin_themes();
    let dark = builtin.iter().filter(|t| !is_light(&t.bg));
    let light = builtin.iter().filter(|t| is_light(&t.bg));
    dark.chain(light).chain(imported.iter()).map(|t| t.id.clone()).collect()
}

/// 删掉导入的 `deleted` 后该用哪个主题：删的正是当前主题 → 菜单里它上面那一个（排第一就用下面那个）；删的不是当前 → 保持当前
pub fn theme_after_delete(order: &[String], current: &str, deleted: &str) -> String {
    if current != deleted {
        return current.to_string();
    }
    let i = order.iter().position(|id| id == deleted).unwrap_or(0);
    let neighbour = if i > 0 { order.get(i - 1) } else { order.get(1) };
    neighbour.cloned().unwrap_or_else(|| builtin_themes().remove(0).id)
}

/// 找主题、下载 `.itermcolors` 的网站（iTerm2-Color-Schemes 的官方继任站）。批量下载用它的 GitHub 仓库
pub const THEME_SITE: &str = "https://terminalthemes.com/";

/// 主题下拉列表最宽多少（选择框更宽时也不跟着撑满）
const THEME_MENU_MAX_W: f32 = 560.0;

/// 删掉导入的主题 `deleted` 之后要不要切换主题（#256 A6）：只有**主动选了它、而且它正是当前主题**才要切到菜单里它上面那个；
/// 没主动选过（跟随系统）时存着的 id 不是实际在用的，删别的主题也不该让自动模式变成固定
pub fn switch_after_delete(order: &[String], chosen: bool, current: &str, deleted: &str) -> Option<String> {
    (chosen && current == deleted).then(|| theme_after_delete(order, current, deleted))
}

pub const HOVER_MODES: [(&str, &str); 3] = [("always", "settings.hover.always"), ("cmd", "settings.hover.cmd"), ("off", "settings.hover.off")];

/// 会话资源上限的置换策略菜单项（id 和存盘字符串一致，见 `capacity::policy_from_str`）
pub const CAPACITY_POLICIES: [(&str, &str); 3] = [("auto", "settings.capacity.policy.auto"), ("ask", "settings.capacity.policy.ask"), ("off", "settings.capacity.policy.off")];

// ---------- 通知包的接口 ----------

/// E 通知包提供的系统通知能力。`permission`：Some(true) 已允许 / Some(false) 未允许 / None 读取中
#[derive(Clone)]
pub struct NotifyHooks {
    pub permission: Rc<dyn Fn(&App) -> Option<bool>>,
    pub request_permission: Rc<dyn Fn(&mut Window, &mut App)>,
    /// 发一条测试横幅；未授权时由实现方自己弹 warning 对话框
    pub send_test: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl Global for NotifyHooks {}

pub fn set_notify_hooks(h: NotifyHooks, cx: &mut App) {
    cx.set_global(h);
}

// ---------- 视图 ----------

pub enum SettingsEvent {
    Close,
}

pub struct SettingsView {
    state: Entity<AppState>,
    focus: FocusHandle,
    scroll: gpui::ScrollHandle,
    scrollbar: Entity<crate::scrollbar::Scrollbar>,
    /// 主题选择框这一帧在窗口里的位置（`on_children_prepainted` 写入），下拉列表贴着它展开
    theme_select: Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// 环境检查（#283）：None = 还没跑过
    doctor: Option<Vec<makit_core::doctor::Check>>,
    doctor_running: bool,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

/// 系统对话框（NSAlert）提示一句话
fn message(window: &mut Window, cx: &mut App, level: PromptLevel, title: &str, detail: &str) {
    let _ = window.prompt(level, title, Some(detail), &[PromptButton::ok(tr!("common.ok"))], cx);
}

impl SettingsView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let scroll = gpui::ScrollHandle::new();
        let scrollbar = crate::scrollbar::Scrollbar::handle(&scroll, cx);
        Self { state, focus, scroll, scrollbar, theme_select: Rc::new(std::cell::Cell::new(None)), doctor: None, doctor_running: false }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(crate) fn apply_theme(state: &Entity<AppState>, id: String, imported: Option<Vec<ThemeSource>>, cx: &mut App) {
        state.update(cx, |s, cx| {
            s.update_prefs(cx, |p| {
                p.theme.id = id;
                p.theme.chosen = true; // 主动选了主题：不再跟系统外观（#256 A6）
                if let Some(v) = imported {
                    p.theme.imported = v;
                }
            })
        });
        crate::theme::auto::refresh(state, cx);
    }

    /// 「跟随系统」：把「主动选过」清掉，主题回到按系统外观自动选（#256 A6）
    pub(crate) fn follow_system(state: &Entity<AppState>, cx: &mut App) {
        state.update(cx, |s, cx| s.update_prefs(cx, |p| p.theme.chosen = false));
        crate::theme::auto::refresh(state, cx);
    }

    fn open_theme_menu(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        // 贴着选择框展开：左边对齐、紧挨下方、宽度和选择框一致（最宽 THEME_MENU_MAX_W）；拿不到位置才退回鼠标点的地方
        let (pos, min_w) = match self.theme_select.get() {
            // `b` is the select box's real on-screen bounds; `pos` stays in that same real-pixel space (plus a
            // scaled gap), but `min_w` feeds into render_menu's own menu_width(...).max(min_w) -- which the caller
            // scales exactly once -- so it has to come back out of real pixels into the same unscaled design units
            // menu_width already works in (#277), or the select box's own width would get scaled a second time.
            Some(b) => (gpui::point(b.origin.x, b.origin.y + b.size.height + px(2.0)), Some((f32::from(b.size.width) / crate::ui_scale::get()).min(THEME_MENU_MAX_W))),
            None => (ev.position(), None),
        };
        super::show_searchable_menu(pos, &tr!("settings.theme.search"), min_w, window, cx, move |cx| {
            let p = &state.read(cx).prefs.theme;
            let (current, chosen) = (p.id.clone(), p.chosen);
            let pick = |t: &ThemeSource| {
                let (state, id) = (state.clone(), t.id.clone());
                let mut colors = vec![crate::theme::to_hsla(&t.bg)];
                colors.extend((1..=6).filter_map(|i| t.ansi.get(i)).map(|c| crate::theme::to_hsla(c)));
                MenuItem::action(t.name.clone(), move |_, cx| Self::apply_theme(&state, id.clone(), None, cx)).checked(chosen && t.id == current).preview(colors)
            };
            let builtin = builtin_themes();
            let follow = state.clone();
            let mut items = vec![MenuItem::action(tr!("settings.language.system"), move |_, cx| Self::follow_system(&follow, cx)).checked(!chosen), MenuItem::header(tr!("settings.theme.dark"))];
            items.extend(builtin.iter().filter(|t| !is_light(&t.bg)).map(pick));
            items.push(MenuItem::header(tr!("settings.theme.light")));
            items.extend(builtin.iter().filter(|t| is_light(&t.bg)).map(pick));
            if !p.imported.is_empty() {
                items.push(MenuItem::header(tr!("settings.theme.import")));
                items.extend(p.imported.iter().map(|t| {
                    let (state, id) = (state.clone(), t.id.clone());
                    pick(t).removable(move |_, cx| Self::delete_imported_theme(&state, &id, cx))
                }));
            }
            items
        });
    }

    /// 选文件 → 解析 → 同名覆盖存下 → 立即切过去；失败弹系统错误框「导入失败」
    fn import_itermcolors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(tr!("settings.theme.import").into()) });
        let (state, handle) = (self.state.clone(), window.window_handle());
        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path): Option<PathBuf> = paths.into_iter().next() else { return };
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let result = std::fs::read_to_string(&path).map_err(|e| ts!("settings.theme.read_failed", error = e)).and_then(|xml| import_itermcolors(&name, &xml));
            let _ = cx.update_window(handle, |_, window, cx| match result {
                Ok(t) => {
                    let list = upsert_imported(&state.read(cx).prefs.theme.imported, t.clone());
                    Self::apply_theme(&state, t.id, Some(list), cx);
                }
                Err(e) => message(window, cx, PromptLevel::Critical, &tr!("settings.theme.import_failed"), &e),
            });
        })
        .detach();
    }

    /// 删掉一个导入的主题；删的正是主动选中的当前主题就换成菜单里它上面的那一个（`switch_after_delete`），否则只是从列表里去掉
    fn delete_imported_theme(state: &Entity<AppState>, id: &str, cx: &mut App) {
        let p = state.read(cx).prefs.theme.clone();
        let next = switch_after_delete(&theme_menu_order(&p.imported), p.chosen, &p.id, id);
        let list: Vec<ThemeSource> = p.imported.into_iter().filter(|t| t.id != id).collect();
        match next {
            Some(next) => Self::apply_theme(state, next, Some(list), cx),
            None => {
                state.update(cx, |s, cx| s.update_prefs(cx, |pp| pp.theme.imported = list));
                crate::theme::auto::refresh(state, cx);
            }
        }
    }

    fn open_language_menu(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        super::show_context_menu(ev.position(), window, cx, move |cx| language_menu_items(&state, cx));
    }

    fn open_icon_menu(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        super::show_context_menu(ev.position(), window, cx, move |cx| {
            let cur = state.read(cx).prefs.pane_icons.clone();
            PANE_ICON_SETS
                .iter()
                .map(|set| {
                    let (state, id) = (state.clone(), set.id.to_string());
                    let checked = id == cur;
                    MenuItem::action(ts!(set.name), move |_, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.pane_icons = id.clone()))).checked(checked)
                })
                .collect()
        });
    }

    fn adjust_capacity(&mut self, f: impl FnOnce(&mut CapacityPrefs), cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.update_prefs(cx, |p| f(&mut p.capacity)));
    }

    fn open_capacity_policy_menu(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        super::show_context_menu(ev.position(), window, cx, move |cx| {
            let cur = state.read(cx).prefs.capacity.eviction_policy.clone();
            CAPACITY_POLICIES
                .iter()
                .map(|(id, label)| {
                    let (state, id) = (state.clone(), id.to_string());
                    let checked = id == cur;
                    MenuItem::action(ts!(*label), move |_, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.capacity.eviction_policy = id.clone()))).checked(checked)
                })
                .collect()
        });
    }

    fn open_hover_menu(&mut self, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        super::show_context_menu(ev.position(), window, cx, move |cx| {
            let cur = state.read(cx).prefs.sidebar.hover_mode.clone();
            HOVER_MODES
                .iter()
                .map(|(id, label)| {
                    let (state, id) = (state.clone(), id.to_string());
                    let checked = id == cur;
                    MenuItem::action(ts!(*label), move |_, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.sidebar.hover_mode = id.clone()))).checked(checked)
                })
                .collect()
        });
    }

    /// 后台跑环境检查（要问登录 shell、跑几个 `--version`，几秒），跑完刷新结果
    fn run_doctor(&mut self, cx: &mut Context<Self>) {
        if self.doctor_running {
            return;
        }
        self.doctor_running = true;
        cx.notify();
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let checks = cx.background_executor().spawn(async { makit_core::doctor::run() }).await;
            let _ = this.update(cx, |s, cx| {
                s.doctor = Some(checks);
                s.doctor_running = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn install_hook(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let r = cx.background_executor().spawn(async { makit_core::hook::install_claude_hook() }).await;
            match &r {
                Ok(s) => log::info!(target: "hook", "install Claude Code hook: {s}"),
                Err(e) => log::error!(target: "hook", "installing the Claude Code hook failed: {e}"),
            }
            let _ = cx.update_window(handle, |_, window, cx| match r {
                Ok(s) if s == "already_installed" => message(window, cx, PromptLevel::Info, &tr!("settings.hook.title"), &tr!("settings.hook.already")),
                Ok(_) => message(window, cx, PromptLevel::Info, &tr!("settings.hook.title"), &tr!("settings.hook.done")),
                Err(e) => message(window, cx, PromptLevel::Critical, &tr!("settings.hook.failed"), &e),
            });
        })
        .detach();
    }
}

/// The language menu: "follow system" plus every language under its own name, the current one checked. Shared with the first-run card (#356).
pub(crate) fn language_menu_items(state: &Entity<AppState>, cx: &App) -> Vec<MenuItem> {
    let cur = state.read(cx).prefs.language.clone();
    std::iter::once(crate::i18n::PREF_SYSTEM)
        .chain(makit_core::i18n::LOCALES.iter().copied())
        .map(|pref| {
            let state = state.clone();
            MenuItem::action(language_label(pref), move |_, cx| state.update(cx, |s, cx| s.update_prefs(cx, |p| p.language = pref.to_string())))
                .checked(language_matches(&cur, pref))
        })
        .collect()
}

/// Menu / select label for a language preference: "follow system" is written in the current language, every real
/// language under its own name (so it stays readable after a wrong switch).
pub(crate) fn language_label(pref: &str) -> String {
    match pref {
        crate::i18n::PREF_SYSTEM => ts!("settings.language.system"),
        code if makit_core::i18n::LOCALES.contains(&code) => crate::i18n::language_name(code),
        _ => ts!("settings.language.system"),
    }
}

/// Whether the stored preference is the menu entry `pref` (unknown stored values count as "follow system").
fn language_matches(stored: &str, pref: &str) -> bool {
    if makit_core::i18n::LOCALES.contains(&stored) {
        stored == pref
    } else {
        pref == crate::i18n::PREF_SYSTEM
    }
}

/// 一个数字设置的「－ 值 ＋」行（会话上限的三个阈值）：标签靠左，步进控件靠右，和别的设置行（toggle/select_box）
/// 一样占一整行
fn stepper_row(theme: &Theme, label: &str, dec: gpui::Stateful<gpui::Div>, value: String, inc: gpui::Stateful<gpui::Div>) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .mt(px(8.0))
        .child(div().text_size(px(12.0)).text_color(theme.fg).child(label.to_string()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(dec)
                .child(div().w(px(56.0)).text_size(px(12.0)).text_color(theme.fg).text_center().child(value))
                .child(inc),
        )
}

fn select_box(theme: &Theme, id: &'static str, label: impl Into<SharedString>) -> gpui::Stateful<gpui::Div> {
    // `.settings-select`：--bg 底、--border 边、6px 8px、12px
    div()
        .id(id)
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .bg(theme.bg_soft)
        .text_color(theme.fg)
        .border_1()
        .border_color(theme.border)
        .rounded(px(RADIUS))
        .px(px(10.0))
        .py(px(7.0))
        .text_size(px(12.0))
        .cursor_pointer()
        .child(label.into())
        .child(div().text_color(theme.fg_subtle).child("▾"))
}

/// 环境检查结果：每项一行，左边是分级标记，右边标题 / 详情 / 手动修复建议
fn doctor_results(theme: &Theme, checks: &[makit_core::doctor::Check]) -> gpui::Div {
    use makit_core::doctor::Level;
    div().mt(px(10.0)).flex().flex_col().gap(px(8.0)).children(checks.iter().map(|c| {
        let color = match c.level {
            Level::Pass => theme.success,
            Level::Warn => theme.warning,
            Level::Fail => theme.danger,
            Level::Unknown => theme.fg_subtle,
        };
        let mut text = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(2.0))
            .child(div().text_size(px(12.0)).text_color(theme.fg).child(c.title.clone()))
            .child(div().text_size(px(11.0)).text_color(theme.fg_muted).child(c.detail.clone()));
        if !c.fix.is_empty() {
            text = text.child(div().text_size(px(11.0)).text_color(theme.fg_subtle).child(format!("→ {}", c.fix)));
        }
        div()
            .flex()
            .items_start()
            .gap(px(8.0))
            .child(div().w(px(36.0)).flex_none().text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(color).child(c.level.label()))
            .child(text)
    }))
}

fn shortcut_row(theme: &Theme, r: &ShortcutRow, last: bool) -> gpui::Div {
    let key = |k: &String| kbd(theme, k.clone(), theme.fg, 6.0);
    let keys = if r.range {
        div().flex().items_center().justify_end().gap(px(3.0)).child(key(&r.keys[0])).child(div().opacity(0.45).text_size(px(10.0)).child("–")).child(key(&r.keys[1]))
    } else {
        div().flex().flex_wrap().items_center().justify_end().gap(px(3.0)).children(r.keys.iter().map(key))
    };
    // One table row (#349): the action on the left, its key caps right-aligned in their own column, a hairline between rows.
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(12.0))
        .py(px(6.0))
        .text_size(px(12.0))
        .text_color(theme.fg)
        .when(!last, |d| d.border_b_1().border_color(theme.border.opacity(0.6)))
        .child(div().flex_1().min_w_0().child(r.desc.clone()))
        .child(keys.w(px(148.0)).flex_none())
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let prefs = self.state.read(cx).prefs.clone();
        let vp = window.viewport_size();
        let label = |t: &str| div().text_size(px(11.0)).text_color(theme.fg_muted).mb(px(8.0)).font_weight(FontWeight::MEDIUM).child(t.to_string());
        let hint = |t: &str| div().text_size(px(11.0)).text_color(theme.fg_muted).mt(px(6.0)).child(t.to_string());
        // Each section is a rounded card on the modal's chrome colour (#349); inputs inside use the chrome colour so they read as inset
        let section = || div().mx(px(12.0)).mb(px(8.0)).px(px(14.0)).py(px(12.0)).rounded(px(RADIUS_MD)).bg(theme.bg);
        let toggle = |id: &'static str, on: bool, text: gpui::SharedString| {
            div().id(id).flex().items_center().gap(px(8.0)).text_size(px(13.0)).cursor_pointer().child(check_box(&theme, on, false, 16.0)).child(text)
        };
        let set_notify = |f: fn(&mut crate::persist::state::NotifyPrefs)| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| this.state.update(cx, |s, cx| s.update_prefs(cx, |p| f(&mut p.notify))))
        };
        let effective_id = crate::theme::auto::effective_theme_id(prefs.theme.chosen, &prefs.theme.id, crate::theme::auto::system_is_dark(cx));
        let theme_name = Theme::by_id(effective_id, &prefs.theme.imported).source.name;
        let theme_name = if prefs.theme.chosen { theme_name } else { ts!("settings.theme.follow_system", name = theme_name) };
        let swatches = (0..8).map(|i| div().flex_1().min_w_0().h(px(14.0)).rounded(px(2.0)).bg(theme.ansi[i]).border_1().border_color(theme.border));
        let icons = pane_icons_for(&prefs.pane_icons);
        let icon_name = ts!(PANE_ICON_SETS.iter().find(|s| s.id == prefs.pane_icons).unwrap_or(&PANE_ICON_SETS[0]).name);
        let hover_name = ts!(HOVER_MODES.iter().find(|m| m.0 == prefs.sidebar.hover_mode).unwrap_or(&HOVER_MODES[0]).1);
        let hooks = cx.try_global::<NotifyHooks>().cloned();
        let permission = hooks.as_ref().and_then(|h| (h.permission)(cx));
        let accent_text = theme.var("--accent-text");

        let groups = shortcut_groups(&keymap());
        let shortcut_groups_el = groups.iter().enumerate().map(|(i, g)| {
            let n = g.rows.len();
            div()
                .when(i + 1 < groups.len(), |d| d.mb(px(14.0)))
                .child(div().text_size(px(11.0)).text_color(accent_text).font_weight(FontWeight::MEDIUM).mb(px(6.0)).child(ts!(g.title)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .rounded(px(RADIUS))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.bg_soft)
                        .children(g.rows.iter().enumerate().map(|(k, r)| shortcut_row(&theme, r, k + 1 == n))),
                )
        });
        // Column captions of the table, shown once above all groups
        let shortcut_head = div()
            .flex()
            .gap(px(12.0))
            .px(px(12.0))
            .mb(px(8.0))
            .text_size(px(10.0))
            .text_color(theme.fg_muted)
            .child(div().flex_1().child(tr!("settings.shortcuts.col_action")))
            .child(div().w(px(148.0)).flex_none().flex().justify_end().child(tr!("settings.shortcuts.col_keys")));

        div()
            .id("settings-backdrop")
            .key_context("Overlay Settings")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &act::Dismiss, _, cx| cx.emit(SettingsEvent::Close)))
            .absolute()
            .size_full()
            .bg(theme.scrim)
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close)))
            .child(
                div()
                    .id("settings-modal")
                    .occlude()
                    .w((vp.width * 0.5).max(px(420.0)).min(px(700.0)))
                    .max_h(vp.height * 0.8)
                    .bg(theme.bg_soft)
                    .border_1()
                    .border_color(theme.border_strong)
                    .rounded(px(RADIUS_LG))
                    .shadow(vec![shadow(12.0, 40.0, theme.var("--shadow-strong"))])
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(18.0))
                            .pt(px(14.0))
                            .pb(px(10.0))
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr!("settings.title"))
                            .child(
                                div()
                                    .id("settings-close")
                                    .px(px(6.0))
                                    .text_size(px(18.0))
                                    .text_color(theme.fg_muted)
                                    .cursor_pointer()
                                    .hover({
                                        let fg = theme.fg;
                                        move |s| s.text_color(fg)
                                    })
                                    .child("×")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
                            ),
                    )
                    .child(
                        // 滚动条是滚动容器的同级、绝对定位（见 scrollbar.rs 文件头）
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .child(
                        div()
                            .id("settings-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .pt(px(2.0))
                            .pb(px(6.0))
                            // Language (#71)
                            .child(
                                section()
                                    .child(label(&tr!("settings.language.title")))
                                    .child(select_box(&theme, "language-select", language_label(&prefs.language)).on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.open_language_menu(ev, window, cx))))
                                    .child(hint(&tr!("settings.language.hint"))),
                            )
                            // 外观主题
                            .child(
                                section()
                                    .child(label(&tr!("settings.theme.title")))
                                    .child({
                                        let cell = self.theme_select.clone();
                                        div()
                                            .w_full()
                                            .on_children_prepainted(move |b, _, _| cell.set(b.first().copied()))
                                            .child(select_box(&theme, "theme-select", theme_name).on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.open_theme_menu(ev, window, cx))))
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(4.0))
                                            .mt(px(8.0))
                                            .px(px(8.0))
                                            .py(px(6.0))
                                            .bg(theme.bg)
                                            .border_1()
                                            .border_color(theme.border)
                                            .rounded(px(RADIUS))
                                            .children(swatches),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .mt(px(8.0))
                                            .child(action_btn(&theme, "import-iterm", tr!("settings.theme.import_iterm")).on_click(cx.listener(|this, _, window, cx| this.import_itermcolors(window, cx))))
                                            .child(action_btn(&theme, "get-themes", tr!("settings.theme.download")).on_click(|_, _, cx| cx.open_url(THEME_SITE)))
                                    )
                                    .child(hint(&tr!("settings.theme.hint"))),
                            )
                            // pane 落点图标
                            .child(
                                section()
                                    .child(label(&tr!("settings.icons.title")))
                                    .child(select_box(&theme, "icon-select", icon_name).on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.open_icon_menu(ev, window, cx))))
                                    .child(if icons.is_empty() {
                                        div().mt(px(6.0)).child(hint(&tr!("settings.icons.none_hint")))
                                    } else {
                                        div().flex().flex_wrap().gap(px(8.0)).mt(px(6.0)).children(icons.iter().enumerate().map(|(i, ic)| {
                                            div()
                                                .w(px(30.0))
                                                .flex()
                                                .flex_col()
                                                .items_center()
                                                .gap(px(1.0))
                                                .child({
                                                    use crate::workspace::flash::{icon_kind, IconKind, GLYPH_ANSI};
                                                    let tint = theme.ansi[GLYPH_ANSI[i]];
                                                    match icon_kind(ic) {
                                                        IconKind::Glyph(path) => div().h(px(19.0)).flex().items_center().child(svg().path(path).size(px(16.0)).text_color(tint)),
                                                        IconKind::Text(t) => div().h(px(19.0)).flex().items_center().font(mono_font()).font_weight(FontWeight::BOLD).text_size(px(10.0)).text_color(tint).child(t),
                                                        IconKind::Plain(t) => div().text_size(px(17.0)).line_height(px(19.0)).child(t),
                                                    }
                                                })
                                                .child(div().text_size(px(9.0)).text_color(theme.fg_muted).child((i + 1).to_string()))
                                        }))
                                    })
                                    .child(hint(&tr!("settings.icons.hint"))),
                            )
                            // 系统通知
                            .child(
                                section()
                                    .child(label(&tr!("settings.notify.title")))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.0))
                                            .child(toggle("n-system", prefs.notify.system, tr!("settings.notify.enable")).on_click(set_notify(|n| n.system = !n.system)))
                                            .child(toggle("n-approval", prefs.notify.approval, tr!("settings.notify.approval")).on_click(set_notify(|n| n.approval = !n.approval)))
                                            .child(toggle("n-user", prefs.notify.user, tr!("settings.notify.user")).on_click(set_notify(|n| n.user = !n.user)))
                                            // #215 新增的两项（Tauri 版没有）：不给开关的话「已完成」横幅和提示音就关不掉
                                            .child(toggle("n-completed", prefs.notify.completed, tr!("settings.notify.completed")).on_click(set_notify(|n| n.completed = !n.completed)))
                                            .child(toggle("n-sound", prefs.notify.sound, tr!("settings.notify.sound")).on_click(set_notify(|n| n.sound = !n.sound))),
                                    )
                                    .child(hint(&tr!("settings.notify.hint")))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .text_size(px(11.0))
                                            .text_color(theme.fg_muted)
                                            .mt(px(6.0))
                                            .child(tr!("settings.notify.permission"))
                                            .map(|d| match permission {
                                                Some(true) => d.child(div().font_weight(FontWeight::BOLD).child(tr!("settings.notify.allowed"))),
                                                Some(false) => d
                                                    .child(div().font_weight(FontWeight::BOLD).child(tr!("settings.notify.denied")))
                                                    .child(tr!("settings.notify.denied_hint"))
                                                    .child(
                                                        div()
                                                            .id("req-perm")
                                                            .text_color(accent_text)
                                                            .underline()
                                                            .cursor_pointer()
                                                            .child(tr!("settings.notify.request"))
                                                            .on_click(cx.listener(|_, _, window, cx| {
                                                                if let Some(h) = cx.try_global::<NotifyHooks>().cloned() {
                                                                    (h.request_permission)(window, cx);
                                                                }
                                                            })),
                                                    ),
                                                None => d.child(tr!("settings.notify.loading")),
                                            }),
                                    )
                                    .child(action_btn(&theme, "send-test", tr!("settings.notify.send_test")).mt(px(8.0)).on_click(cx.listener(|_, _, window, cx| {
                                        match cx.try_global::<NotifyHooks>().cloned() {
                                            Some(h) => (h.send_test)(window, cx),
                                            None => message(window, cx, PromptLevel::Warning, &tr!("settings.notify.send_failed"), &tr!("settings.notify.not_wired")),
                                        }
                                    })))
                                    .child(hint(&tr!("settings.notify.test_hint")))
                                    .child(action_btn(&theme, "install-hook", tr!("settings.hook.install")).mt(px(8.0)).on_click(cx.listener(|this, _, window, cx| this.install_hook(window, cx))))
                                    .child(hint(&tr!("settings.hook.hint"))),
                            )
                            // 诊断（#254）：出问题时把日志目录和诊断信息交出去
                            .child(
                                section()
                                    .child(label(&tr!("settings.diagnostics.title")))
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(8.0))
                                            .child(action_btn(&theme, "open-logs", tr!("settings.diagnostics.open_logs")).on_click(|_, _, cx| {
                                                if let Some(dir) = crate::logging::log_dir() {
                                                    let _ = std::fs::create_dir_all(&dir);
                                                    cx.reveal_path(&dir);
                                                }
                                            }))
                                            .child(action_btn(&theme, "copy-diagnostics", tr!("settings.diagnostics.copy")).on_click(|_, _, cx| {
                                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(crate::logging::diagnostics_text()));
                                                super::show_toast(tr!("settings.diagnostics.copied"), super::toast::COPY_OK, cx);
                                            })),
                                    )
                                    .child(hint(&tr!("settings.diagnostics.hint")))
                                    // 环境检查（#283）
                                    .child(
                                        div()
                                            .mt(px(10.0))
                                            .flex()
                                            .gap(px(8.0))
                                            .child(
                                                action_btn(
                                                    &theme,
                                                    "run-doctor",
                                                    if self.doctor_running { tr!("settings.doctor.running") } else { tr!("settings.doctor.run") },
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| this.run_doctor(cx))),
                                            )
                                            .when_some(self.doctor.clone(), |d, checks| {
                                                d.child(action_btn(&theme, "copy-doctor", tr!("settings.doctor.copy")).on_click(move |_, _, cx| {
                                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(crate::logging::doctor_text(&checks)));
                                                    super::show_toast(tr!("settings.doctor.copied"), super::toast::COPY_OK, cx);
                                                }))
                                            }),
                                    )
                                    .when_some(self.doctor.as_ref(), |d, checks| d.child(doctor_results(&theme, checks)))
                                    .child(hint(&tr!("settings.doctor.hint"))),
                            )
                            // Updates (#200)
                            .child(
                                section()
                                    .child(label(&tr!("settings.update.title")))
                                    .child(div().flex().child(
                                        action_btn(&theme, "check-update", tr!("settings.update.check")).on_click(|_, _, cx| crate::update::check_now(true, cx)),
                                    ))
                                    .child(hint(&tr!("settings.update.hint"))),
                            )
                            // 关于（#199）：提 issue 时要报版本号
                            .child(
                                section()
                                    .child(label(&tr!("settings.about.title")))
                                    .child(div().text_size(px(12.0)).text_color(theme.fg).child(concat!("makit ", env!("CARGO_PKG_VERSION"))))
                                    .child(hint(&tr!("settings.about.hint")))
                                    // #356: bring the first-run quick setup card back
                                    .child(
                                        action_btn(&theme, "reopen-onboarding", tr!("settings.about.reopen_onboarding"))
                                            .mt(px(8.0))
                                            .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.onboarding_done = false)))),
                                    ),
                            )
                            // 对话视图（#231）
                            .child(
                                section()
                                    .child(label(&tr!("settings.reflow.title")))
                                    .child(toggle("reflow-view", prefs.reflow_view, tr!("settings.reflow.toggle")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.reflow_view = !p.reflow_view)))))
                                    .child(hint(&tr!("settings.reflow.hint"))),
                            )
                            // 本机会话接口（#299）
                            .child(
                                section()
                                    .child(label(&tr!("settings.link.title")))
                                    .child(toggle("link-enabled", prefs.link_enabled, tr!("settings.link.toggle")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.link_enabled = !p.link_enabled)))))
                                    .child(hint(&tr!("settings.link.hint")))
                                    .child(toggle("link-write-enabled", prefs.link_write_enabled, tr!("settings.link.write_toggle")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.link_write_enabled = !p.link_write_enabled)))))
                                    .child(hint(&tr!("settings.link.write_hint"))),
                            )
                            // Sessions started from makit (#351): an opt-in note about makit for their context
                            .child(
                                section()
                                    .child(label(&tr!("settings.session.title")))
                                    .child(toggle("session-context", prefs.session_context, tr!("settings.session.toggle")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.state.update(cx, |s, cx| s.update_prefs(cx, |p| p.session_context = !p.session_context));
                                        crate::app::refresh_session_settings(&this.state, cx);
                                    })))
                                    .child(hint(&tr!("settings.session.hint")))
                                    // What the switch really does right now: on alone does not prove the note file is there
                                    .child({
                                        use makit_core::statusline_store::NoteStatus;
                                        let status = dirs::home_dir().map(|h| makit_core::statusline_store::note_status(&h, prefs.session_context)).unwrap_or(NoteStatus::Off);
                                        let (text, color) = match status {
                                            NoteStatus::Ready => (tr!("settings.session.state_ready"), theme.fg),
                                            NoteStatus::Missing => (tr!("settings.session.state_missing"), theme.accent),
                                            NoteStatus::Off => (tr!("settings.session.state_off"), theme.fg_muted),
                                        };
                                        div().id("session-note-status").text_size(px(11.0)).text_color(color).mt(px(6.0)).child(text)
                                    }),
                            )
                            // 会话资源上限 + 置换策略（#316/#D-2090）
                            .child({
                                let cap = prefs.capacity.clone();
                                let (min_a, max_a, step_a) = capacity::MAX_ACTIVE_RANGE;
                                let (min_m, max_m, step_m) = capacity::MIN_FREE_MEM_PERCENT_RANGE;
                                let (min_l, max_l, step_l) = capacity::MAX_LOAD_1M_RANGE;
                                let policy_name = ts!(CAPACITY_POLICIES.iter().find(|(id, _)| *id == cap.eviction_policy).unwrap_or(&CAPACITY_POLICIES[1]).1);
                                section()
                                    .child(label(&tr!("settings.capacity.title")))
                                    .child(stepper_row(
                                        &theme,
                                        &tr!("settings.capacity.max_active"),
                                        action_btn(&theme, "cap-active-dec", "－")
                                            .on_click(cx.listener(move |this, _, _, cx| this.adjust_capacity(|p| p.max_active = capacity::step_u32(p.max_active, -step_a, min_a, max_a), cx))),
                                        cap.max_active.to_string(),
                                        action_btn(&theme, "cap-active-inc", "＋")
                                            .on_click(cx.listener(move |this, _, _, cx| this.adjust_capacity(|p| p.max_active = capacity::step_u32(p.max_active, step_a, min_a, max_a), cx))),
                                    ))
                                    .child(stepper_row(
                                        &theme,
                                        &tr!("settings.capacity.min_free_mem"),
                                        action_btn(&theme, "cap-mem-dec", "－").on_click(cx.listener(move |this, _, _, cx| {
                                            this.adjust_capacity(|p| p.min_free_mem_percent = capacity::step_u32(p.min_free_mem_percent, -step_m, min_m, max_m), cx)
                                        })),
                                        format!("{}%", cap.min_free_mem_percent),
                                        action_btn(&theme, "cap-mem-inc", "＋").on_click(cx.listener(move |this, _, _, cx| {
                                            this.adjust_capacity(|p| p.min_free_mem_percent = capacity::step_u32(p.min_free_mem_percent, step_m, min_m, max_m), cx)
                                        })),
                                    ))
                                    .child(stepper_row(
                                        &theme,
                                        &tr!("settings.capacity.max_load"),
                                        action_btn(&theme, "cap-load-dec", "－")
                                            .on_click(cx.listener(move |this, _, _, cx| this.adjust_capacity(|p| p.max_load_1m = capacity::step_f32(p.max_load_1m, -step_l, min_l, max_l), cx))),
                                        format!("{:.1}", cap.max_load_1m),
                                        action_btn(&theme, "cap-load-inc", "＋")
                                            .on_click(cx.listener(move |this, _, _, cx| this.adjust_capacity(|p| p.max_load_1m = capacity::step_f32(p.max_load_1m, step_l, min_l, max_l), cx))),
                                    ))
                                    .child(div().mt(px(10.0)).child(select_box(&theme, "capacity-policy-select", policy_name).on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.open_capacity_policy_menu(ev, window, cx)))))
                                    .child(hint(&tr!("settings.capacity.hint")))
                            })
                            // Hover 详情卡片
                            .child(
                                section()
                                    .child(label(&tr!("settings.hover.title")))
                                    .child(select_box(&theme, "hover-select", hover_name).on_click(cx.listener(|this, ev: &ClickEvent, window, cx| this.open_hover_menu(ev, window, cx))))
                                    .child(hint(&tr!("settings.hover.hint"))),
                            )
                            // 快捷键（读唯一的快捷键表）
                            .child(section().child(label(&tr!("settings.shortcuts.title"))).child(shortcut_head).children(shortcut_groups_el))
                            )
                            .child(self.scrollbar.clone()),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_icon_sets_have_nine_or_none() {
        for s in PANE_ICON_SETS {
            assert!(s.icons.len() == 9 || (s.id == "none" && s.icons.is_empty()), "{}", s.id);
        }
        assert_eq!(pane_icons_for("code")[0], "glyph:terminal");
        assert_eq!(pane_icons_for("???")[0], "glyph:terminal", "认不出的回到默认套");
    }

    #[test]
    fn imported_theme_same_name_overwrites_in_place() {
        let t = |id: &str, bg: &str| ThemeSource { id: id.into(), name: id.into(), bg: bg.into(), fg: "#fff".into(), ansi: vec![], selection: None };
        let list = vec![t("imported:a", "#000"), t("imported:b", "#111")];
        let out = upsert_imported(&list, t("imported:a", "#222"));
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].bg, "#222", "同名覆盖、位置不变");
        let out = upsert_imported(&list, t("imported:c", "#333"));
        assert_eq!(out.last().unwrap().id, "imported:c");
    }

    fn imported(id: &str) -> ThemeSource {
        ThemeSource { id: id.into(), name: id.into(), bg: "#000000".into(), fg: "#ffffff".into(), ansi: vec![], selection: None }
    }

    /// 为什么要测：删掉正在用的导入主题后，错了在界面上就是回到一个莫名其妙的主题（以前总是回到第一个深色），或者指向已被删掉的 id 导致配色错乱
    #[test]
    fn deleting_current_imported_theme_falls_back_to_the_one_above() {
        let list = [imported("imported:a"), imported("imported:b"), imported("imported:c")];
        let order = theme_menu_order(&list);
        assert_eq!(theme_after_delete(&order, "imported:b", "imported:b"), "imported:a", "上面是上一个导入的");
        assert_eq!(theme_after_delete(&order, "imported:c", "imported:c"), "imported:b");
        let above_first = theme_after_delete(&order, "imported:a", "imported:a");
        let light_last = order[order.iter().position(|i| i == "imported:a").unwrap() - 1].clone();
        assert_eq!(above_first, light_last, "第一个导入的上面是浅色内置的最后一套");
        assert!(!above_first.starts_with("imported:"));
    }

    #[test]
    fn deleting_another_imported_theme_keeps_the_current_one() {
        let list = [imported("imported:a"), imported("imported:b")];
        let order = theme_menu_order(&list);
        assert_eq!(theme_after_delete(&order, "dracula", "imported:b"), "dracula");
        assert_eq!(theme_after_delete(&order, "imported:a", "imported:b"), "imported:a");
    }

    /// 为什么要测：跟随系统时删一个导入的主题，如果被当成「选了新主题」，自动模式就悄悄变成固定了
    #[test]
    fn deleting_a_theme_only_switches_when_the_current_chosen_one_goes() {
        let order = theme_menu_order(&[imported("imported:a"), imported("imported:b")]);
        assert_eq!(switch_after_delete(&order, true, "imported:b", "imported:b"), Some("imported:a".to_string()), "选了它又删了它：切到上面那个");
        assert_eq!(switch_after_delete(&order, true, "nord", "imported:b"), None, "删的不是当前主题：不动");
        assert_eq!(switch_after_delete(&order, false, "imported:b", "imported:b"), None, "跟随系统时存着的 id 不是实际在用的：不动，自动模式保持");
        assert_eq!(switch_after_delete(&order, false, "nord", "imported:a"), None);
    }
}
