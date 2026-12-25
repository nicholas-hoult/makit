//! Classification (pure functions, #215 sections 1, 2): hook events / state-file changes → `Signal`, plus which of the two sources wins.
//!
//! Why test separately: misclassification shows in the UI as "waiting-for-answer treated as waiting-for-approval, popping up past a switch that is off by default" (#215 problem 4),
//! "the same wait notified twice" (problem 5), "no alert when a task finishes / 'done' alert while background tasks are still running".
//! When Claude Code changes hook fields later, these cases pin the current fields, and the fallback rules have cases too.

use std::collections::HashSet;

use serde_json::Value;

use super::model::{Kind, Signal};

/// Max characters of banner / Notification Center body text (cut at about 180 like the reference product)
pub const MESSAGE_MAX_CHARS: usize = 180;

/// Collapses whitespace and cuts to `MESSAGE_MAX_CHARS` characters (appending … when longer)
pub fn truncate_message(s: &str) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= MESSAGE_MAX_CHARS {
        return flat;
    }
    let mut t: String = flat.chars().take(MESSAGE_MAX_CHARS).collect();
    t.push('…');
    t
}

/// One hook JSON line → (session id, signal). Unrecognized / not worth notifying returns None.
///
/// | Event | Result |
/// |---|---|
/// | Notification + notification_type=permission_prompt | NeedsPermission |
/// | Notification + idle_prompt / elicitation_dialog / other input-needed types | NeedsInput |
/// | Notification + auth_success | None (nothing for you to handle) |
/// | Notification without notification_type (old versions) | By text: contains permission → NeedsPermission, else NeedsInput |
/// | Stop, stop_hook_active false, no background tasks | TurnComplete (body last_assistant_message) |
/// | Stop, background tasks remain / stop_hook_active | None (a Stop hook doesn't count as "done" while background tasks remain) |
/// | StopFailure, or Stop with error | Error |
/// | UserPromptSubmit / SessionEnd | Clear |
pub fn classify_hook_event(v: &Value) -> Option<(String, Signal)> {
    let str_of = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
    let sid = str_of("session_id");
    if sid.is_empty() {
        return None;
    }
    let notify = |kind, text: &str| Some(Signal::Notify { kind, message: truncate_message(text) });
    let error = str_of("error");
    let signal = match str_of("hook_event_name") {
        "Notification" => {
            let msg = str_of("message");
            match str_of("notification_type") {
                "permission_prompt" => notify(Kind::NeedsPermission, msg),
                "auth_success" => None,
                "" if msg.to_lowercase().contains("permission") => notify(Kind::NeedsPermission, msg),
                _ => notify(Kind::NeedsInput, msg),
            }
        }
        "StopFailure" => notify(Kind::Error, if error.is_empty() { str_of("message") } else { error }),
        "Stop" if !error.is_empty() => notify(Kind::Error, error),
        "Stop" => {
            let hook_active = v.get("stop_hook_active").and_then(Value::as_bool).unwrap_or(false);
            let bg_busy = v.get("background_tasks").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
            if hook_active || bg_busy {
                None
            } else {
                notify(Kind::TurnComplete, str_of("last_assistant_message"))
            }
        }
        "UserPromptSubmit" | "SessionEnd" => Some(Signal::Clear),
        _ => None,
    }?;
    Some((sid.to_string(), signal))
}

/// State file (status / waiting_for from `~/.claude/sessions/<pid>.json`, merged into the session list)
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct RunStatus {
    pub status: String,
    pub waiting_for: String,
}

impl RunStatus {
    pub fn new(status: &str, waiting_for: &str) -> Self {
        // #308: settle "waiting" + "input needed" (just sitting at the prompt) to idle here, at
        // construction, so every consumer below sees it already corrected — including the
        // busy → idle "turn finished" case, which this combination should trigger instead of a
        // false "needs your permission"
        let (status, waiting_for) = makit_core::running::settle_prompt_wait(status, waiting_for);
        Self { status: status.into(), waiting_for: waiting_for.into() }
    }
}

/// Two consecutive run states of the same session → signal. `None` = the session isn't running (no state file).
///
/// - Entering a wait (or the wait type changed) → Notify (waitingFor=user means waiting for an answer, anything else for approval, as in the Tauri version)
/// - Leaving a wait (including the process going away) → Resolved
/// - busy → idle → Notify TurnComplete (no body: the state file doesn't have Claude's words)
/// - First sighting (prev = None) only counts waits; busy / idle doesn't count as "done"
pub fn classify_status_change(prev: Option<&RunStatus>, now: Option<&RunStatus>) -> Option<Signal> {
    fn waiting(s: Option<&RunStatus>) -> Option<&RunStatus> {
        s.filter(|s| s.status == "waiting")
    }
    match (waiting(prev), waiting(now)) {
        (_, Some(n)) if waiting(prev) != Some(n) => {
            let kind = if n.waiting_for == "user" { Kind::NeedsInput } else { Kind::NeedsPermission };
            Some(Signal::Notify { kind, message: String::new() })
        }
        (_, Some(_)) => None,
        (Some(_), None) => Some(Signal::Resolved),
        (None, None) => match (prev.map(|s| s.status.as_str()), now.map(|s| s.status.as_str())) {
            (Some("busy"), Some("idle")) => Some(Signal::Notify { kind: Kind::TurnComplete, message: String::new() }),
            _ => None,
        },
    }
}

/// The scopes each source covers: waiting (approval / answer) and finished (done / error)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Waiting,
    Done,
}

pub fn category(sig: &Signal) -> Option<Category> {
    match sig {
        Signal::Notify { kind, .. } if kind.needs_action() => Some(Category::Waiting),
        Signal::Notify { .. } => Some(Category::Done),
        _ => None,
    }
}

/// Primary vs secondary (#215 section 1): once a session has received a hook in a category, the hook is authoritative for that category,
/// and the state-file source is only used to "clear" it (Resolved / Clear always pass), producing no more notifications.
///
/// Split per category rather than per whole session: users' global settings currently only have the Notification hook (the Tauri version's "Install hook" button),
/// no Stop — with a whole-session switch, sessions with the old hook would never get a "completed" notification.
#[derive(Default, Debug)]
pub struct Arbiter {
    hook_seen: HashSet<(String, Category)>,
}

impl Arbiter {
    /// Called when a hook signal arrives
    pub fn note_hook(&mut self, session_id: &str, sig: &Signal) {
        if let Some(c) = category(sig) {
            self.hook_seen.insert((session_id.to_string(), c));
        }
    }

    /// Whether a signal from the state-file source is let through
    pub fn allow_status(&self, session_id: &str, sig: &Signal) -> bool {
        match category(sig) {
            Some(c) => !self.hook_seen.contains(&(session_id.to_string(), c)),
            None => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn notify(kind: Kind, msg: &str) -> Signal {
        Signal::Notify { kind, message: msg.into() }
    }

    #[test]
    fn notification_type_decides_permission_vs_input() {
        let v = json!({"hook_event_name":"Notification","session_id":"s1","notification_type":"permission_prompt","message":"Claude needs your permission to use Bash"});
        assert_eq!(classify_hook_event(&v), Some(("s1".into(), notify(Kind::NeedsPermission, "Claude needs your permission to use Bash"))));
        let v = json!({"hook_event_name":"Notification","session_id":"s1","notification_type":"idle_prompt","message":"Claude is waiting for your input"});
        assert_eq!(classify_hook_event(&v), Some(("s1".into(), notify(Kind::NeedsInput, "Claude is waiting for your input"))));
        let v = json!({"hook_event_name":"Notification","session_id":"s1","notification_type":"elicitation_dialog","message":"q"});
        assert_eq!(classify_hook_event(&v).unwrap().1, notify(Kind::NeedsInput, "q"), "未知的「要输入」类型按等回答");
        let v = json!({"hook_event_name":"Notification","session_id":"s1","notification_type":"auth_success","message":"ok"});
        assert_eq!(classify_hook_event(&v), None, "登录成功不是要你处理的事");
    }

    #[test]
    fn old_notification_without_type_falls_back_to_text() {
        // #215 problem 4: the Tauri version treated everything from hooks as waiting for approval, bypassing the off-by-default "waiting for answer" switch
        let v = json!({"hook_event_name":"Notification","session_id":"s","message":"Claude needs your permission to use Write"});
        assert_eq!(classify_hook_event(&v).unwrap().1, notify(Kind::NeedsPermission, "Claude needs your permission to use Write"));
        let v = json!({"hook_event_name":"Notification","session_id":"s","message":"Claude is waiting for your input"});
        assert_eq!(classify_hook_event(&v).unwrap().1, notify(Kind::NeedsInput, "Claude is waiting for your input"));
        let v = json!({"hook_event_name":"Notification","session_id":"s"});
        assert_eq!(classify_hook_event(&v).unwrap().1, notify(Kind::NeedsInput, ""), "分不出来按等回答");
    }

    #[test]
    fn stop_is_turn_complete_only_when_idle() {
        let v = json!({"hook_event_name":"Stop","session_id":"s","stop_hook_active":false,"last_assistant_message":"改好了，测试全绿。"});
        assert_eq!(classify_hook_event(&v).unwrap().1, notify(Kind::TurnComplete, "改好了，测试全绿。"));
        let v = json!({"hook_event_name":"Stop","session_id":"s","stop_hook_active":true});
        assert_eq!(classify_hook_event(&v), None, "stop hook 自己续跑的那次不算完成");
        let v = json!({"hook_event_name":"Stop","session_id":"s","background_tasks":[{"id":"b1"}]});
        assert_eq!(classify_hook_event(&v), None, "还有后台任务先不发（whenIdle）");
        let v = json!({"hook_event_name":"Stop","session_id":"s","background_tasks":[]});
        assert_eq!(classify_hook_event(&v).unwrap().1, notify(Kind::TurnComplete, ""), "空的后台任务列表 = 空闲");
    }

    #[test]
    fn errors_and_clears() {
        let v = json!({"hook_event_name":"StopFailure","session_id":"s","error":"API Error: 529 overloaded"});
        assert_eq!(classify_hook_event(&v).unwrap().1, notify(Kind::Error, "API Error: 529 overloaded"));
        let v = json!({"hook_event_name":"Stop","session_id":"s","error":"boom"});
        assert_eq!(classify_hook_event(&v).unwrap().1, notify(Kind::Error, "boom"), "带 error 的 Stop 是出错不是完成");
        for ev in ["UserPromptSubmit", "SessionEnd"] {
            let v = json!({"hook_event_name":ev,"session_id":"s"});
            assert_eq!(classify_hook_event(&v), Some(("s".into(), Signal::Clear)), "{ev}");
        }
    }

    #[test]
    fn junk_is_ignored() {
        assert_eq!(classify_hook_event(&json!({"hook_event_name":"Notification"})), None, "没有 session_id");
        assert_eq!(classify_hook_event(&json!({"hook_event_name":"Notification","session_id":""})), None);
        assert_eq!(classify_hook_event(&json!({"hook_event_name":"PreToolUse","session_id":"s"})), None);
        assert_eq!(classify_hook_event(&json!("字符串")), None);
    }

    #[test]
    fn message_is_flattened_and_truncated() {
        assert_eq!(truncate_message("  两行\n\n文字  "), "两行 文字");
        let long: String = "字".repeat(300);
        let t = truncate_message(&long);
        assert_eq!(t.chars().count(), MESSAGE_MAX_CHARS + 1);
        assert!(t.ends_with('…'));
        assert_eq!(truncate_message(&"a".repeat(MESSAGE_MAX_CHARS)), "a".repeat(MESSAGE_MAX_CHARS), "正好 180 不加省略号");
        let v = json!({"hook_event_name":"Stop","session_id":"s","last_assistant_message":long});
        match classify_hook_event(&v).unwrap().1 {
            Signal::Notify { message, .. } => assert_eq!(message.chars().count(), MESSAGE_MAX_CHARS + 1),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn status_changes() {
        let idle = RunStatus::new("idle", "");
        let busy = RunStatus::new("busy", "");
        let wait_perm = RunStatus::new("waiting", "permission");
        let wait_user = RunStatus::new("waiting", "user");
        let c = |p: Option<&RunStatus>, n: Option<&RunStatus>| classify_status_change(p, n);

        assert_eq!(c(Some(&busy), Some(&wait_perm)), Some(notify(Kind::NeedsPermission, "")));
        assert_eq!(c(Some(&busy), Some(&wait_user)), Some(notify(Kind::NeedsInput, "")));
        assert_eq!(c(None, Some(&wait_perm)), Some(notify(Kind::NeedsPermission, "")), "第一次看到就在等待");
        assert_eq!(c(Some(&wait_perm), Some(&wait_perm)), None, "一直在等不重复");
        assert_eq!(c(Some(&wait_perm), Some(&wait_user)), Some(notify(Kind::NeedsInput, "")), "等待类型变了");
        assert_eq!(c(Some(&wait_perm), Some(&busy)), Some(Signal::Resolved), "批准了");
        assert_eq!(c(Some(&wait_user), Some(&idle)), Some(Signal::Resolved));
        assert_eq!(c(Some(&wait_user), None), Some(Signal::Resolved), "进程没了也算离开等待");
        assert_eq!(c(Some(&busy), Some(&idle)), Some(notify(Kind::TurnComplete, "")), "一轮跑完");
        assert_eq!(c(None, Some(&idle)), None, "第一次看到是空闲不算完成");
        assert_eq!(c(None, Some(&busy)), None);
        assert_eq!(c(Some(&busy), None), None, "跑到一半进程没了：不编造完成");
        assert_eq!(c(Some(&idle), Some(&busy)), None);
        assert_eq!(c(None, None), None);
    }

    #[test]
    fn input_needed_is_not_a_waiting_notification() {
        // #308: claude writes waiting_for = "input needed" after every turn, not just real prompts/dialogs.
        // RunStatus::new settles it to idle, so busy -> "input needed" reads as a normal turn-complete,
        // not a false "needs your permission"
        let busy = RunStatus::new("busy", "");
        let settled = RunStatus::new("waiting", "input needed");
        assert_eq!(settled, RunStatus::new("idle", ""), "构造时就该结算成 idle");
        let c = |p: Option<&RunStatus>, n: Option<&RunStatus>| classify_status_change(p, n);
        assert_eq!(c(Some(&busy), Some(&settled)), Some(notify(Kind::TurnComplete, "")), "该报完成，不是等你");
        assert_eq!(c(None, Some(&settled)), None, "第一次看到就是闲着，不算完成也不算等待");
        // a real prompt right after is still caught
        let wait_user = RunStatus::new("waiting", "user");
        assert_eq!(c(Some(&settled), Some(&wait_user)), Some(notify(Kind::NeedsInput, "")));
    }

    #[test]
    fn hook_is_primary_per_category() {
        let mut a = Arbiter::default();
        let perm = notify(Kind::NeedsPermission, "");
        let done = notify(Kind::TurnComplete, "");
        assert!(a.allow_status("s", &perm), "没收到过 hook：状态文件照常");
        assert!(a.allow_status("s", &done));

        a.note_hook("s", &notify(Kind::NeedsInput, "x"));
        assert!(!a.allow_status("s", &perm), "等待类以 hook 为准");
        assert!(!a.allow_status("s", &notify(Kind::NeedsInput, "")));
        assert!(a.allow_status("s", &done), "只装了 Notification hook 的会话，完成仍靠状态文件");
        assert!(a.allow_status("s", &Signal::Resolved), "清除永远放行");
        assert!(a.allow_status("other", &perm), "按会话分");

        a.note_hook("s", &notify(Kind::Error, "e"));
        assert!(!a.allow_status("s", &done), "收到过 Stop / 出错之后，完成也以 hook 为准");
        a.note_hook("t", &Signal::Clear);
        assert!(a.allow_status("t", &perm), "Clear 不算「收到过这一类」");
    }
}
