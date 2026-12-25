//! Delivery decision (pure function, #215 section 3) + the "on screen" check (checklist G).
//!
//! Why this is tested on its own: when wrong, the UI shows "a banner still pops up for the session being watched / the bell keeps a red dot",
//! or the reverse, "a glance without handling, then walking away, never reminds again" (the bug fixed in the Tauri version's flashedRef),
//! "a pane hidden by a maximized pane counts as visible", "completion also dings".

use crate::persist::state::NotifyPrefs;
use crate::workspace::model::{find_container, WorkspaceState};

use super::model::Kind;

/// Which effects one signal should produce
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Delivery {
    /// Goes into the notification center (one per session)
    pub record: bool,
    /// Recorded as unread (bell dot, Dock badge)
    pub unread: bool,
    /// System banner
    pub banner: bool,
    /// Banner with sound
    pub sound: bool,
    /// Flash the window (a session being watched enters a wait)
    pub flash: bool,
}

/// `quiet` = the state seen for the first time at startup (goes into the notification center only, no banner; checklist G "first poll after startup", #215 "no re-send on restart").
/// `has_body` = whether there is anything that can go in the banner body (a completion without Claude's original words does not pop up, nothing is made up, following the reference product).
///
/// | kind | on screen | not on screen |
/// |---|---|---|
/// | approval / answer | flash the window only, not into the center | center + unread + banner + sound |
/// | completed | nothing | center + unread + banner (silent, only if there is a body) |
/// | error | center + unread, no banner | center + unread + banner + sound (not governed by the per-kind switch) |
///
/// The banner is also governed by the master switch `system`, the sound by `sound`.
pub fn deliver(kind: Kind, on_screen: bool, has_body: bool, quiet: bool, p: &NotifyPrefs) -> Delivery {
    let enabled = match kind {
        Kind::NeedsPermission => p.approval,
        Kind::NeedsInput => p.user,
        Kind::TurnComplete => p.completed,
        Kind::Error => true,
    };
    if !enabled {
        return Delivery::default();
    }
    if on_screen {
        return match kind {
            Kind::NeedsPermission | Kind::NeedsInput => Delivery { flash: true, ..Default::default() },
            Kind::TurnComplete => Delivery::default(),
            Kind::Error => Delivery { record: true, unread: true, ..Default::default() },
        };
    }
    let banner = p.system && !quiet && (has_body || kind != Kind::TurnComplete);
    let rings = kind != Kind::TurnComplete;
    Delivery { record: true, unread: true, banner, sound: banner && rings && p.sound, flash: false }
}

/// "This session is in front of the user": window focused + it is the active tab of the active pane + not hidden by another pane's maximize (checklist G)
pub fn is_on_screen(ws: &WorkspaceState, window_active: bool, session_id: &str) -> bool {
    on_screen_session(ws, window_active) == Some(session_id)
}

/// The session in front of the user (None if there is none). Used to mark it read on window focus / tab switch
pub fn on_screen_session(ws: &WorkspaceState, window_active: bool) -> Option<&str> {
    if !window_active {
        return None;
    }
    if ws.maximized_container_id.as_deref().is_some_and(|m| m != ws.active_container_id) {
        return None;
    }
    let c = find_container(&ws.root, &ws.active_container_id)?;
    c.tabs.iter().find(|t| t.id == c.active_tab_id)?.session_id.as_deref()
}

/// What to do when a system banner is to be sent, given the current permission state (same as postSystem in the Tauri useNotifications.ts)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostPlan {
    /// Authorized: send directly
    Now,
    /// Never asked / not looked up yet: show the system permission dialog first, then send this one after it is granted. The system silently drops banners of unauthorized apps without an error,
    /// so without asking the first notification would quietly vanish and the user would not know to click "request permission" in settings
    AskThenPost,
    /// Denied / no app identity: sending is useless (the system will not prompt again); the notification center and badge work as usual
    Skip,
}

pub fn plan_post(p: super::system::Permission) -> PostPlan {
    use super::system::Permission::*;
    match p {
        Granted => PostPlan::Now,
        NotDetermined | Unknown => PostPlan::AskThenPost,
        Denied | Unavailable => PostPlan::Skip,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::model::{ContainerNode, Dir, LayoutNode, PaneTab, SplitNode, TabKind};

    fn prefs() -> NotifyPrefs {
        NotifyPrefs { system: true, approval: true, user: true, completed: true, sound: true }
    }
    fn d(record: bool, unread: bool, banner: bool, sound: bool, flash: bool) -> Delivery {
        Delivery { record, unread, banner, sound, flash }
    }

    #[test]
    fn needs_action_off_screen_rings_on_screen_only_flashes() {
        for k in [Kind::NeedsPermission, Kind::NeedsInput] {
            assert_eq!(deliver(k, false, true, false, &prefs()), d(true, true, true, true, false), "{k:?} 没看着");
            assert_eq!(deliver(k, true, true, false, &prefs()), d(false, false, false, false, true), "{k:?} 正看着：只闪");
        }
    }

    #[test]
    fn turn_complete_is_silent_and_skipped_when_watching_or_bodyless() {
        assert_eq!(deliver(Kind::TurnComplete, false, true, false, &prefs()), d(true, true, true, false, false), "静音横幅");
        assert_eq!(deliver(Kind::TurnComplete, false, false, false, &prefs()), d(true, true, false, false, false), "没正文不弹，但记未读");
        assert_eq!(deliver(Kind::TurnComplete, true, true, false, &prefs()), Delivery::default(), "正看着什么都不做");
    }

    #[test]
    fn error_always_records_and_ignores_kind_switches() {
        let off = NotifyPrefs { approval: false, user: false, completed: false, ..prefs() };
        assert_eq!(deliver(Kind::Error, false, true, false, &off), d(true, true, true, true, false));
        assert_eq!(deliver(Kind::Error, true, true, false, &off), d(true, true, false, false, false), "正看着：记未读不弹");
    }

    #[test]
    fn kind_switches() {
        let p = NotifyPrefs { approval: false, ..prefs() };
        assert_eq!(deliver(Kind::NeedsPermission, false, true, false, &p), Delivery::default());
        assert_eq!(deliver(Kind::NeedsPermission, true, true, false, &p), Delivery::default(), "关掉的连闪都不闪");
        let p = NotifyPrefs { user: false, ..prefs() };
        assert_eq!(deliver(Kind::NeedsInput, false, true, false, &p), Delivery::default(), "等待回答默认关");
        assert_eq!(deliver(Kind::NeedsPermission, false, true, false, &p).banner, true);
        let p = NotifyPrefs { completed: false, ..prefs() };
        assert_eq!(deliver(Kind::TurnComplete, false, true, false, &p), Delivery::default());
    }

    #[test]
    fn master_switch_sound_switch_and_quiet_start() {
        let p = NotifyPrefs { system: false, ..prefs() };
        assert_eq!(deliver(Kind::NeedsPermission, false, true, false, &p), d(true, true, false, false, false), "总开关只管横幅，中心照记");
        let p = NotifyPrefs { sound: false, ..prefs() };
        assert_eq!(deliver(Kind::NeedsPermission, false, true, false, &p), d(true, true, true, false, false));
        assert_eq!(deliver(Kind::NeedsPermission, false, true, true, &prefs()), d(true, true, false, false, false), "启动时只进中心");
        assert_eq!(deliver(Kind::Error, false, true, true, &prefs()), d(true, true, false, false, false));
    }

    fn tab(id: &str, sid: Option<&str>) -> PaneTab {
        PaneTab {
            id: id.into(),
            kind: TabKind::Resume,
            cwd: "/tmp".into(),
            init_command: None,
            session_id: sid.map(String::from),
            session_short_id: None,
            label: String::new(),
            stopped: false, pinned: false,
        }
    }
    fn container(id: &str, tabs: Vec<PaneTab>, active: &str) -> LayoutNode {
        LayoutNode::Container(ContainerNode { id: id.into(), tabs, active_tab_id: active.into(), tab_history: vec![] })
    }
    /// Left c1 (t1=s1 active, t2=s2), right c2 (t3=s3)
    fn ws(active: &str, max: Option<&str>) -> WorkspaceState {
        WorkspaceState {
            root: LayoutNode::Split(SplitNode {
                dir: Dir::V,
                ratio: 0.5,
                a: Box::new(container("c1", vec![tab("t1", Some("s1")), tab("t2", Some("s2"))], "t1")),
                b: Box::new(container("c2", vec![tab("t3", Some("s3")), tab("t4", None)], "t3")),
            }),
            active_container_id: active.into(),
            maximized_container_id: max.map(String::from),
        }
    }

    #[test]
    fn on_screen_needs_focus_active_pane_active_tab_and_not_hidden() {
        let w = ws("c1", None);
        assert!(is_on_screen(&w, true, "s1"));
        assert!(!is_on_screen(&w, false, "s1"), "窗口没焦点");
        assert!(!is_on_screen(&w, true, "s2"), "同 pane 的非 active tab");
        assert!(!is_on_screen(&w, true, "s3"), "别的 pane 的 active tab（看得见但不是焦点 pane，同 Tauri 版）");
        assert!(!is_on_screen(&w, true, "nope"));
        assert!(is_on_screen(&ws("c1", Some("c1")), true, "s1"), "自己最大化");
        assert!(!is_on_screen(&ws("c1", Some("c2")), true, "s1"), "被别的 pane 的最大化挡住");
        assert_eq!(on_screen_session(&w, true), Some("s1"));
        assert_eq!(on_screen_session(&ws("c1", Some("c2")), true), None);
        assert_eq!(on_screen_session(&w, false), None);
        let mut w2 = ws("c2", None);
        if let LayoutNode::Split(sp) = &mut w2.root {
            if let LayoutNode::Container(c) = sp.b.as_mut() {
                c.active_tab_id = "t4".into();
            }
        }
        assert_eq!(on_screen_session(&w2, true), None, "shell 标签没绑会话");
    }

    #[test]
    fn first_banner_asks_for_permission_instead_of_being_silently_dropped() {
        use super::super::system::Permission::*;
        assert_eq!(plan_post(Granted), PostPlan::Now);
        assert_eq!(plan_post(NotDetermined), PostPlan::AskThenPost, "没问过：先问再发");
        assert_eq!(plan_post(Unknown), PostPlan::AskThenPost, "状态还没查到：当作没问过");
        assert_eq!(plan_post(Denied), PostPlan::Skip, "拒绝过系统不会再弹框");
        assert_eq!(plan_post(Unavailable), PostPlan::Skip, "没有 app 身份发不了");
    }
}
