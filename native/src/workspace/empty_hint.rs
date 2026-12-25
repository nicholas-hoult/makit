//! The hint at the top of the welcome card on first open / when there are no sessions yet (#197): tells the user whether "Claude Code / Codex is not installed" or "installed but never used",
//! and what to do next.
//!
//! Why this is tested on its own: wrong text here misleads the user at first glance — saying nothing was found although it is installed (they think makit is broken), or telling them to "new session" when it is not installed.
//! Also **it must not say "not installed"**: we can only detect whether the command is in common locations and whether the session directory exists; not detecting it does not mean not installed (it may be in a path set by the shell config).

use crate::ts;
use makit_core::environment::{ErrKind, ToolPresence};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptyHint {
    pub title: String,
    /// Explanation, one paragraph per entry
    pub lines: Vec<String>,
    /// One line of detection results, e.g. "Claude Code: detected  Codex: not detected  OpenCode: not detected" (labels per locale)
    pub status: String,
}

fn mark(found: bool) -> String {
    if found { ts!("hint.detected") } else { ts!("hint.not_detected") }
}

/// Not shown when not yet loaded or when there are already sessions. `new_tab_key` is the keycap text of "new terminal" (taken from the shortcut table, not hard-coded)
pub fn empty_hint(tools: &ToolPresence, session_count: usize, loaded: bool, new_tab_key: &str) -> Option<EmptyHint> {
    if !loaded || session_count > 0 {
        return None;
    }
    let status = format!("Claude Code：{}　Codex：{}　OpenCode：{}", mark(tools.claude()), mark(tools.codex()), mark(tools.opencode()));
    // Unreadable takes top priority: "no sessions" would be misleading then (#256 B1). When the cause is unknown only say "read failed", do not assert it is permissions
    let unreadable = tools.unreadable_dirs();
    if !unreadable.is_empty() {
        let lines = unreadable
            .iter()
            .map(|(path, kind)| match kind {
                ErrKind::PermissionDenied => ts!("hint.read_denied", path = path),
                ErrKind::Other => ts!("hint.read_failed", path = path),
            })
            .collect();
        return Some(EmptyHint { title: ts!("sidebar.empty.unreadable").into(), lines, status });
    }
    if !tools.any() {
        return Some(EmptyHint {
            title: ts!("hint.not_found.title").into(),
            lines: vec![
                ts!("hint.not_found.line1").into(),
                ts!("hint.not_found.line2").into(),
                ts!("hint.not_found.line3").into(),
            ],
            status,
        });
    }
    Some(EmptyHint {
        title: ts!("hint.no_sessions.title").into(),
        lines: vec![ts!("hint.no_sessions.line", key = new_tab_key)],
        status,
    })
}

#[cfg(test)]
mod unreadable_tests {
    use super::*;
    use makit_core::environment::{DirState, ErrKind};

    /// Why this is tested (#256 B1): if the directory is unreadable and the UI says "no sessions", the user will think they have none,
    /// instead of knowing the system refused the read and they should check permissions
    #[test]
    fn unreadable_dir_is_explained_not_called_empty() {
        let t = ToolPresence { claude_dir: DirState::Unreadable(ErrKind::PermissionDenied), ..Default::default() };
        let h = empty_hint(&t, 0, true, "⌘T").unwrap();
        assert_eq!(h.title, "读不了会话目录");
        let all = h.lines.join("\n");
        assert!(all.contains("~/.claude/projects") && all.contains("权限"), "{all}");
        assert!(!h.title.contains("没有会话") && !all.contains("还没有会话"), "不能说成没有会话：{h:?}");
    }

    #[test]
    fn other_read_errors_do_not_claim_permission() {
        let t = ToolPresence { codex_dir: DirState::Unreadable(ErrKind::Other), ..Default::default() };
        let h = empty_hint(&t, 0, true, "⌘T").unwrap();
        let all = h.lines.join("\n");
        assert!(all.contains("~/.codex/sessions") && all.contains("读取失败"), "{all}");
        assert!(!all.contains("权限"), "原因不明时别断言是权限：{all}");
    }

    #[test]
    fn unreadable_opencode_dir_is_named() {
        let t = ToolPresence { opencode_dir: DirState::Unreadable(ErrKind::PermissionDenied), ..Default::default() };
        let all = empty_hint(&t, 0, true, "⌘T").unwrap().lines.join("\n");
        assert!(all.contains("~/.local/share/opencode"), "{all}");
    }

    #[test]
    fn only_opencode_installed_is_not_told_nothing_was_found() {
        let t = ToolPresence { opencode_bin: true, ..Default::default() };
        let h = empty_hint(&t, 0, true, "⌘T").unwrap();
        assert!(!h.title.contains("还没有找到"), "{h:?}");
        assert!(h.status.contains("OpenCode：已检测到"), "{}", h.status);
    }

    #[test]
    fn both_unreadable_lists_both() {
        let t = ToolPresence {
            claude_dir: DirState::Unreadable(ErrKind::PermissionDenied),
            codex_dir: DirState::Unreadable(ErrKind::PermissionDenied),
            ..Default::default()
        };
        let all = empty_hint(&t, 0, true, "⌘T").unwrap().lines.join("\n");
        assert!(all.contains("~/.claude/projects") && all.contains("~/.codex/sessions"));
    }

    #[test]
    fn unreadable_is_still_hidden_while_loading_or_when_sessions_exist() {
        let t = ToolPresence { claude_dir: DirState::Unreadable(ErrKind::PermissionDenied), ..Default::default() };
        assert_eq!(empty_hint(&t, 0, false, "⌘T"), None, "还在加载");
        assert_eq!(empty_hint(&t, 5, true, "⌘T"), None, "另一个工具有会话时不打扰用户");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools(claude: bool, codex: bool) -> ToolPresence {
        ToolPresence { claude_bin: claude, codex_bin: codex, ..Default::default() }
    }

    #[test]
    fn nothing_to_show_while_loading_or_when_there_are_sessions() {
        assert_eq!(empty_hint(&tools(false, false), 0, false, "⌘T"), None, "还没加载完：会话可能马上就出来，别先吓人");
        assert_eq!(empty_hint(&tools(true, true), 3, true, "⌘T"), None);
    }

    #[test]
    fn nothing_detected_tells_the_user_to_install_one_first() {
        let h = empty_hint(&tools(false, false), 0, true, "⌘T").unwrap();
        assert!(h.title.contains("还没有找到"), "{h:?}");
        let all = h.lines.join("\n");
        assert!(all.contains("安装") && all.contains("claude") && all.contains("codex"), "{all}");
        assert!(h.status.contains("Claude Code：没检测到") && h.status.contains("Codex：没检测到"), "{}", h.status);
    }

    #[test]
    fn installed_but_no_sessions_yet_points_to_new_terminal() {
        let h = empty_hint(&tools(true, false), 0, true, "⌘T").unwrap();
        assert_eq!(h.title, "还没有会话");
        assert!(h.lines.join("\n").contains("⌘T"), "要说怎么开始：{:?}", h.lines);
        assert!(h.status.contains("Claude Code：已检测到") && h.status.contains("Codex：没检测到"), "{}", h.status);
    }

    #[test]
    fn session_directory_alone_counts_as_installed() {
        let t = ToolPresence { codex_dir: makit_core::environment::DirState::Empty, ..Default::default() };
        let h = empty_hint(&t, 0, true, "⌘T").unwrap();
        assert_eq!(h.title, "还没有会话", "有 ~/.codex/sessions 就说明用过 Codex");
        assert!(h.status.contains("Codex：已检测到"));
    }

    #[test]
    fn never_claims_not_installed() {
        for t in [tools(false, false), tools(true, false), tools(false, true)] {
            let h = empty_hint(&t, 0, true, "⌘T").unwrap();
            let all = format!("{} {} {}", h.title, h.lines.join(" "), h.status);
            assert!(!all.contains("未安装") && !all.contains("没安装") && !all.contains("没有安装"), "检测不到不等于没装：{all}");
        }
    }
}
