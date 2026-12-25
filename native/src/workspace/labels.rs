//! Titlebar text, tab titles, tab status dots (pure logic).
//!
//! A port of `titlebarText` / `stableGetTabTitle` / `stableGetTabStatus` from `App.tsx`.
//! Why test it separately: the fallback chain of these three (has a session → no session → shell → kind) has four or five levels each,
//! and one wrong level shows up in the UI as a tab / titlebar reading "resume", blank, or another session's name.

use makit_core::SessionMeta;

use super::model::{PaneTab, TabKind};
use crate::sidebar::groups::{run_state, session_title, RunState};

/// The directory shown, in a muted tone, after the active tab's title: the home directory becomes `~`, and a deep
/// path keeps only its last two parts (`~/a/b/c/d` -> `…/c/d`) so it never crowds the title. Empty in, empty out.
pub fn pane_dir_label(cwd: &str, home: &str) -> String {
    let short = makit_core::paths::tilde(cwd.trim_end_matches('/'), home);
    let parts: Vec<&str> = short.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() > 3 {
        format!("…/{}", parts[parts.len() - 2..].join("/"))
    } else {
        short
    }
}

/// The last path segment (`/a/b/` → `b`); returned unchanged when it comes out empty (same as `basename` in App.tsx)
pub fn basename(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rsplit('/').next() {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => path.to_string(),
    }
}

/// Titlebar: "project name · branch" of the active tab. No tab gives "makit"; a tab with no bound session, or whose meta can't be found, gives basename(cwd)
pub fn titlebar_text(tab: Option<&PaneTab>, meta: Option<&SessionMeta>) -> String {
    let Some(tab) = tab else { return "makit".into() };
    if tab.session_id.is_some() {
        if let Some(m) = meta {
            let proj = basename(if m.git_root.is_empty() { &m.cwd } else { &m.git_root });
            if m.git_branch.is_empty() {
                return proj;
            }
            return format!("{proj} · {}", m.git_branch);
        }
    }
    basename(&tab.cwd)
}

/// Tab title: with meta, the session's display name; otherwise the label; a shell is "basename · shell"; otherwise the kind
pub fn tab_title(tab: &PaneTab, meta: Option<&SessionMeta>) -> String {
    if tab.session_id.is_some() {
        if let Some(m) = meta {
            return session_title(&m.display_name, &m.first_user_msg, &m.short_id);
        }
    }
    if !tab.label.is_empty() {
        return tab.label.clone();
    }
    match tab.kind {
        TabKind::Shell => format!("{} · shell", basename(&tab.cwd)),
        TabKind::Resume => "resume".into(),
        TabKind::New => "new".into(),
    }
}

/// Only a running session has a status dot; no bound session / not running → None
pub fn tab_status(tab: &PaneTab, meta: Option<&SessionMeta>) -> Option<RunState> {
    tab.session_id.as_ref()?;
    let m = meta?;
    if !m.running {
        return None;
    }
    Some(run_state(true, &m.status, &m.waiting_for))
}

/// Kind icon (ContainerView `kindIcon`): resume ↻ / new ✦ / shell $
pub fn kind_icon(kind: TabKind) -> &'static str {
    match kind {
        TabKind::Resume => "↻",
        TabKind::New => "✦",
        TabKind::Shell => "$",
    }
}

#[cfg(test)]
pub(crate) fn meta(id: &str) -> SessionMeta {
    SessionMeta {
        session_id: id.into(),
        short_id: id.chars().take(8).collect(),
        cwd: "/Users/me/proj/sub".into(),
        last_cwd: String::new(),
        git_branch: "main".into(),
        user_msg_count: 1,
        first_user_msg: "帮我看看".into(),
        last_user_msg: String::new(),
        mtime: 0,
        mtime_display: String::new(),
        humanize: String::new(),
        is_worktree: false,
        git_root: "/Users/me/proj".into(),
        display_name: String::new(),
        name_source: String::new(),
        running: false,
        status: String::new(),
        waiting_for: String::new(),
        pid: 0,
        child_processes: vec![],
        archived: false,
        storage_folder: String::new(),
        pty_id: String::new(),
        tool: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(kind: TabKind, sid: Option<&str>, label: &str, cwd: &str) -> PaneTab {
        PaneTab {
            id: "t_1".into(),
            kind,
            cwd: cwd.into(),
            init_command: None,
            session_id: sid.map(String::from),
            session_short_id: None,
            label: label.into(),
            stopped: false, pinned: false,
        }
    }

    #[test]
    fn pane_dir_label_vectors() {
        assert_eq!(pane_dir_label("/Users/me/code/storefront", "/Users/me"), "~/code/storefront");
        assert_eq!(pane_dir_label("/Users/me", "/Users/me"), "~");
        assert_eq!(pane_dir_label("/Users/me/", "/Users/me"), "~", "trailing slash is dropped");
        assert_eq!(pane_dir_label("/Users/me/a/b/c/d", "/Users/me"), "…/c/d", "a deep path keeps its last two parts");
        assert_eq!(pane_dir_label("/srv/app", "/Users/me"), "/srv/app", "outside home stays as is");
        assert_eq!(pane_dir_label("", "/Users/me"), "");
    }

    #[test]
    fn basename_vectors() {
        assert_eq!(basename("/a/b"), "b");
        assert_eq!(basename("/a/b/"), "b", "尾部斜杠要去掉");
        assert_eq!(basename("~"), "~");
        assert_eq!(basename("/"), "/", "只剩斜杠时原样返回");
    }

    #[test]
    fn titlebar_falls_back_step_by_step() {
        assert_eq!(titlebar_text(None, None), "makit", "没有标签");
        let m = meta("abc");
        let t = tab(TabKind::Resume, Some("abc"), "", "/x/y");
        assert_eq!(titlebar_text(Some(&t), Some(&m)), "proj · main", "项目名取 git 根目录");
        let mut m2 = meta("abc");
        m2.git_root = String::new();
        m2.git_branch = String::new();
        assert_eq!(titlebar_text(Some(&t), Some(&m2)), "sub", "没 git 根用 cwd；没分支不带 ·");
        assert_eq!(titlebar_text(Some(&t), None), "y", "查不到 meta → basename(tab.cwd)");
        let s = tab(TabKind::Shell, None, "", "/Users/me/code/");
        assert_eq!(titlebar_text(Some(&s), Some(&m)), "code", "没绑会话时不看 meta");
    }

    #[test]
    fn tab_title_falls_back_step_by_step() {
        let mut m = meta("abc");
        let t = tab(TabKind::Resume, Some("abc"), "[abc]", "/x");
        assert_eq!(tab_title(&t, Some(&m)), "帮我看看", "display_name 空 → 首条消息");
        m.display_name = "改名了".into();
        assert_eq!(tab_title(&t, Some(&m)), "改名了");
        assert_eq!(tab_title(&t, None), "[abc]", "查不到 meta → label");
        assert_eq!(tab_title(&tab(TabKind::Shell, None, "", "/Users/me/code"), None), "code · shell");
        assert_eq!(tab_title(&tab(TabKind::New, None, "新会话", "/x"), None), "新会话");
        assert_eq!(tab_title(&tab(TabKind::New, None, "", "/x"), None), "new", "最后回退到 kind");
    }

    #[test]
    fn status_only_when_running() {
        let t = tab(TabKind::Resume, Some("abc"), "", "/x");
        let mut m = meta("abc");
        assert_eq!(tab_status(&t, Some(&m)), None, "没在跑 → 没有点");
        m.running = true;
        m.status = "waiting".into();
        assert_eq!(tab_status(&t, Some(&m)), Some(RunState::Waiting));
        m.status = "busy".into();
        assert_eq!(tab_status(&t, Some(&m)), Some(RunState::Busy));
        m.status = "idle".into();
        assert_eq!(tab_status(&t, Some(&m)), Some(RunState::Idle));
        m.status = String::new();
        assert_eq!(tab_status(&t, Some(&m)), Some(RunState::Idle), "未知状态算 idle");
        assert_eq!(tab_status(&tab(TabKind::Shell, None, "", "/x"), Some(&m)), None, "没绑会话 → 没有点");
    }

    #[test]
    fn kind_icons_same_chars_as_tauri() {
        assert_eq!(kind_icon(TabKind::Resume), "↻");
        assert_eq!(kind_icon(TabKind::New), "✦");
        assert_eq!(kind_icon(TabKind::Shell), "$");
    }
}
