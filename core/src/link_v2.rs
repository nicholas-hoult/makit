//! The extra surface of the local session interface for UBot (#344): who this device is, which sessions were started on
//! the brain's behalf (role, request id), and the `session_opened` / `session_ended` events.
//!
//! Everything here is additive: a client that knows nothing about it sees the same answers as before plus a few extra
//! fields. The pieces are pure functions and small stores so they can be tested without a socket.
//!
//! Why it is tested on its own: a wrong event is a minion card that never appears (or appears twice) in UBot, and a
//! `device_id` that changes between starts splits one machine into two in the brain's roster.

use crate::link::SessionInfo;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// What `hello.features` lists. A feature is added here only when the part of the interface it names is really there.
pub const FEATURES: &[&str] = &["identity", "session_events"];

/// Who this makit is, as told to the brain in `hello`.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    /// Stable across restarts (and reinstalls: it lives in `~/.claude/makit/`), changes only on another machine or home.
    pub device_id: String,
    /// The computer's name as the user sees it.
    pub device_name: String,
    /// New on every start: the brain takes a change as "makit restarted, re-check what is pending".
    pub boot_id: String,
}

fn random_hex(bytes: usize) -> String {
    use std::hash::{BuildHasher, Hasher};
    // `RandomState` is seeded randomly per process by the standard library; two hashers give distinct streams
    let mut out = String::new();
    let mut n = 0u64;
    while out.len() < bytes * 2 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(n);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        out.push_str(&format!("{:016x}", h.finish()));
        n += 1;
    }
    out.truncate(bytes * 2);
    out
}

pub fn new_device_id() -> String {
    format!("dev_{}", random_hex(8))
}

pub fn device_file(home: &Path) -> PathBuf {
    home.join(".claude").join("makit").join("device.json")
}

/// The saved device id, or a new one saved now. A damaged file is replaced rather than trusted.
pub fn load_or_create_device_id(path: &Path, make: impl FnOnce() -> String) -> String {
    if let Some(id) = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("device_id").and_then(Value::as_str).map(str::to_string))
        .filter(|id| id.starts_with("dev_") && id.len() > 4)
    {
        return id;
    }
    let id = make();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, json!({ "device_id": id }).to_string());
    id
}

/// The computer's name. `scutil` knows the name the user set in System Settings; `hostname` is the fallback.
fn system_device_name() -> String {
    let run = |prog: &str, args: &[&str]| {
        std::process::Command::new(prog).args(args).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty())
    };
    run("scutil", &["--get", "ComputerName"]).or_else(|| run("hostname", &[])).unwrap_or_else(|| "this computer".into())
}

/// This process's identity: computed once.
pub fn identity() -> &'static Identity {
    static ID: OnceLock<Identity> = OnceLock::new();
    ID.get_or_init(|| {
        let device_id = match dirs::home_dir() {
            Some(h) => load_or_create_device_id(&device_file(&h), new_device_id),
            None => new_device_id(),
        };
        Identity { device_id, device_name: system_device_name(), boot_id: random_hex(8) }
    })
}

/// What makit knows about a session it started for the brain (or that the brain told it about).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tag {
    /// `"boss"` | `"minion"`; sessions without a tag have no role (`""` in the answers).
    pub role: String,
    pub request_id: Option<String>,
    pub minion_id: Option<String>,
}

const MAX_TAGS: usize = 500;

/// session id -> tag. Saved to disk so that after a restart the answers still say which session is the boss.
#[derive(Debug, Default)]
pub struct Tags {
    map: HashMap<String, Tag>,
    /// insertion order, oldest first, so the oldest are dropped when the file would grow without bound
    order: Vec<String>,
}

impl Tags {
    pub fn get(&self, session_id: &str) -> Option<&Tag> {
        self.map.get(session_id)
    }

    pub fn set(&mut self, session_id: &str, tag: Tag) {
        if self.map.insert(session_id.to_string(), tag).is_none() {
            self.order.push(session_id.to_string());
        }
        while self.order.len() > MAX_TAGS {
            let old = self.order.remove(0);
            self.map.remove(&old);
        }
    }

    pub fn load(path: &Path) -> Tags {
        let mut t = Tags::default();
        let Some(v) = std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()) else { return t };
        for e in v.as_array().into_iter().flatten() {
            let Some(id) = e.get("session_id").and_then(Value::as_str) else { continue };
            t.set(
                id,
                Tag {
                    role: e.get("role").and_then(Value::as_str).unwrap_or("").to_string(),
                    request_id: e.get("request_id").and_then(Value::as_str).map(str::to_string),
                    minion_id: e.get("minion_id").and_then(Value::as_str).map(str::to_string),
                },
            );
        }
        t
    }

    pub fn save(&self, path: &Path) {
        let list: Vec<Value> = self
            .order
            .iter()
            .filter_map(|id| self.map.get(id).map(|t| json!({ "session_id": id, "role": t.role, "request_id": t.request_id, "minion_id": t.minion_id })))
            .collect();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, Value::Array(list).to_string());
    }
}

pub fn tags_file(home: &Path) -> PathBuf {
    home.join(".claude").join("makit").join("link-tags.json")
}

/// The one tag store of the running app.
pub fn shared_tags() -> &'static Mutex<Tags> {
    static TAGS: OnceLock<Mutex<Tags>> = OnceLock::new();
    TAGS.get_or_init(|| Mutex::new(dirs::home_dir().map(|h| Tags::load(&tags_file(&h))).unwrap_or_default()))
}

/// Adds the fields of the interface for the brain to every session object of a `sessions` answer: `device_id`, `title`
/// (the session's name; empty when it has none), `role` (`""` when makit was not told one) and `request_id` (`null`
/// unless the session was opened with one).
pub fn add_identity_fields(sessions: &mut Value, device_id: &str, tag_of: &dyn Fn(&str) -> Option<Tag>) {
    let Some(list) = sessions.as_array_mut() else { return };
    for item in list {
        let id = item.get("session_id").and_then(Value::as_str).unwrap_or("").to_string();
        let title = item.get("name").cloned().unwrap_or(json!(""));
        let tag = tag_of(&id).unwrap_or_default();
        let Some(obj) = item.as_object_mut() else { continue };
        obj.insert("device_id".into(), json!(device_id));
        obj.insert("title".into(), title);
        obj.insert("role".into(), json!(tag.role));
        obj.insert("request_id".into(), json!(tag.request_id));
    }
}

fn opened_event(s: &SessionInfo, tag: Option<&Tag>, device_id: &str, ts: u64, replay: bool) -> Value {
    let tag = tag.cloned().unwrap_or_default();
    let mut v = json!({
        "event": "session_opened", "session_id": s.session_id, "tool": s.tool, "cwd": s.cwd, "branch": s.branch, "title": s.name,
        "role": tag.role, "request_id": tag.request_id, "device_id": device_id, "ts": ts,
    });
    if replay {
        v["replay"] = json!(true);
    }
    v
}

/// The sessions that are running right now are announced when a subscription starts (`replay: true`), so a brain that
/// reconnects does not have to work out what it missed.
pub fn replay_events(running_now: &[SessionInfo], tag_of: &dyn Fn(&str) -> Option<Tag>, device_id: &str, ts: u64) -> Vec<Value> {
    running_now.iter().filter(|s| s.running).map(|s| opened_event(s, tag_of(&s.session_id).as_ref(), device_id, ts, true)).collect()
}

/// Events for what changed between two looks: a session that is now running and was not is `session_opened` (a new one, or an
/// ended one resumed); one that was running and is not any more, or is gone from the list, is `session_ended`.
/// `announced` holds the ids already announced as open on this connection (by an earlier look or by the open call itself),
/// so the same start is never announced twice; it is updated here.
pub fn events_between(
    prev: &[SessionInfo],
    next: &[SessionInfo],
    announced: &mut HashSet<String>,
    tag_of: &dyn Fn(&str) -> Option<Tag>,
    device_id: &str,
    ts: u64,
) -> Vec<Value> {
    let was_running: HashSet<&str> = prev.iter().filter(|s| s.running).map(|s| s.session_id.as_str()).collect();
    let mut out = Vec::new();
    for s in next.iter().filter(|s| s.running) {
        if !was_running.contains(s.session_id.as_str()) && announced.insert(s.session_id.clone()) {
            out.push(opened_event(s, tag_of(&s.session_id).as_ref(), device_id, ts, false));
        }
    }
    let still_running: HashSet<&str> = next.iter().filter(|s| s.running).map(|s| s.session_id.as_str()).collect();
    for p in prev.iter().filter(|s| s.running) {
        if !still_running.contains(p.session_id.as_str()) {
            announced.remove(&p.session_id);
            out.push(json!({ "event": "session_ended", "session_id": p.session_id, "reason": "exit", "ts": ts }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("makit-linkv2-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn sess(id: &str, running: bool) -> SessionInfo {
        SessionInfo {
            session_id: id.into(),
            tool: "claude".into(),
            name: format!("name-{id}"),
            cwd: "/Users/me/p".into(),
            branch: "main".into(),
            state: if running { "idle" } else { "ended" }.into(),
            waiting_for: String::new(),
            running,
            pid: if running { 7 } else { 0 },
            mtime: 1,
            last_user_msg: String::new(),
            has_tab: false,
            tab_state: "none".into(),
        }
    }

    fn no_tag(_: &str) -> Option<Tag> {
        None
    }

    #[test]
    fn the_device_id_is_kept_across_starts_and_looks_like_one() {
        let dir = tmp("devid");
        let path = device_file(&dir);
        let first = load_or_create_device_id(&path, new_device_id);
        assert!(first.starts_with("dev_") && first.len() == 4 + 16, "{first}");
        assert_eq!(load_or_create_device_id(&path, || panic!("must not create another")), first, "same id on the next start");
        std::fs::write(&path, "garbage").unwrap();
        let again = load_or_create_device_id(&path, new_device_id);
        assert!(again.starts_with("dev_"), "a damaged file is replaced");
        assert_eq!(load_or_create_device_id(&path, || panic!("replaced file is kept")), again);
        assert_ne!(new_device_id(), new_device_id(), "ids are random");
    }

    #[test]
    fn this_process_has_one_identity_with_a_boot_id() {
        let a = identity();
        assert!(a.device_id.starts_with("dev_") && !a.device_name.is_empty() && a.boot_id.len() == 16);
        assert_eq!(identity(), a);
    }

    #[test]
    fn tags_survive_a_restart_and_the_file_stays_bounded() {
        let dir = tmp("tags");
        let path = tags_file(&dir);
        assert!(Tags::load(&path).get("s1").is_none(), "no file: no tags");
        let mut t = Tags::default();
        t.set("s1", Tag { role: "boss".into(), request_id: Some("boss:1".into()), minion_id: None });
        t.save(&path);
        let back = Tags::load(&path);
        assert_eq!(back.get("s1"), Some(&Tag { role: "boss".into(), request_id: Some("boss:1".into()), minion_id: None }));
        std::fs::write(&path, "garbage").unwrap();
        assert!(Tags::load(&path).get("s1").is_none(), "a damaged file means no tags, not a crash");
        let mut many = Tags::default();
        for i in 0..(MAX_TAGS + 20) {
            many.set(&format!("s{i}"), Tag::default());
        }
        assert!(many.get("s0").is_none() && many.get(&format!("s{}", MAX_TAGS + 19)).is_some(), "oldest dropped first");
    }

    #[test]
    fn sessions_answers_get_device_title_role_and_request_id() {
        let mut v = json!([{"session_id": "s1", "name": "My work"}, {"session_id": "s2", "name": ""}]);
        let tag_of = |id: &str| (id == "s1").then(|| Tag { role: "boss".into(), request_id: Some("r1".into()), minion_id: None });
        add_identity_fields(&mut v, "dev_x", &tag_of);
        assert_eq!((v[0]["device_id"].as_str(), v[0]["title"].as_str(), v[0]["role"].as_str(), v[0]["request_id"].as_str()), (Some("dev_x"), Some("My work"), Some("boss"), Some("r1")));
        assert_eq!((v[1]["title"].as_str(), v[1]["role"].as_str()), (Some(""), Some("")), "no tag: empty role");
        assert!(v[1]["request_id"].is_null(), "no tag: null request id, not an empty string");
    }

    /// B1
    #[test]
    fn a_session_that_starts_running_is_announced_once_with_its_tag() {
        let mut announced = HashSet::new();
        let tag_of = |id: &str| (id == "n").then(|| Tag { role: "minion".into(), request_id: Some("r9".into()), minion_id: Some("mn_1".into()) });
        let prev = vec![sess("a", true)];
        let next = vec![sess("a", true), sess("n", true)];
        let ev = events_between(&prev, &next, &mut announced, &tag_of, "dev_x", 5);
        assert_eq!(ev.len(), 1, "{ev:?}");
        let e = &ev[0];
        assert_eq!((e["event"].as_str(), e["session_id"].as_str(), e["tool"].as_str(), e["cwd"].as_str(), e["role"].as_str(), e["request_id"].as_str(), e["device_id"].as_str()), (Some("session_opened"), Some("n"), Some("claude"), Some("/Users/me/p"), Some("minion"), Some("r9"), Some("dev_x")));
        assert!(e.get("replay").is_none(), "only a replay carries replay:true");
        // the next look sees the same state: nothing more
        assert!(events_between(&next, &next, &mut announced, &tag_of, "dev_x", 6).is_empty());
    }

    #[test]
    fn a_session_the_open_call_already_announced_is_not_announced_again() {
        let mut announced: HashSet<String> = ["n".to_string()].into_iter().collect();
        let ev = events_between(&[], &[sess("n", true)], &mut announced, &no_tag, "dev_x", 1);
        assert!(ev.is_empty());
    }

    /// B2
    #[test]
    fn a_new_subscription_replays_only_what_is_running() {
        let list = vec![sess("a", true), sess("old", false), sess("b", true)];
        let ev = replay_events(&list, &no_tag, "dev_x", 9);
        let ids: Vec<&str> = ev.iter().map(|e| e["session_id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert!(ev.iter().all(|e| e["replay"] == true && e["event"] == "session_opened"));
    }

    /// B3
    #[test]
    fn a_session_that_stops_or_disappears_is_reported_ended() {
        let mut announced = HashSet::new();
        let ev = events_between(&[sess("a", true), sess("b", true)], &[sess("a", false)], &mut announced, &no_tag, "dev_x", 3);
        let ended: Vec<(&str, &str)> = ev.iter().map(|e| (e["session_id"].as_str().unwrap(), e["reason"].as_str().unwrap())).collect();
        assert_eq!(ended, [("a", "exit"), ("b", "exit")], "one stopped, one gone from the list");
        assert!(ev.iter().all(|e| e["event"] == "session_ended"));
        // a session that was never running (history) produces nothing when it vanishes
        assert!(events_between(&[sess("h", false)], &[], &mut announced, &no_tag, "dev_x", 4).is_empty());
    }

    #[test]
    fn a_resumed_session_is_announced_again() {
        let mut announced = HashSet::new();
        let tag_of = no_tag;
        events_between(&[], &[sess("a", true)], &mut announced, &tag_of, "d", 1);
        events_between(&[sess("a", true)], &[sess("a", false)], &mut announced, &tag_of, "d", 2);
        let ev = events_between(&[sess("a", false)], &[sess("a", true)], &mut announced, &tag_of, "d", 3);
        assert_eq!(ev.len(), 1, "after it ended, running again is a new start (asked of zbot, Q1)");
    }
}
