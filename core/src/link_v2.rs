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
pub const FEATURES: &[&str] = &["identity", "session_events", "open_v2"];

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


// ---------- `open` for the brain (#344, P0-b) ----------

/// A random version-4 uuid. Used as the id a new claude session is told to take (`claude --session-id`), so makit knows the id
/// before the tool has written anything.
pub fn new_uuid_v4() -> String {
    let h = random_hex(16);
    let variant = ['8', '9', 'a', 'b'][usize::from_str_radix(&h[16..17], 16).unwrap_or(0) % 4];
    format!("{}-{}-4{}-{}{}-{}", &h[0..8], &h[8..12], &h[13..16], variant, &h[17..20], &h[20..32])
}

/// What an `open` asks for beyond the old `tool` + `cwd`.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenPlan {
    pub request_id: String,
    /// `"minion"` or `"boss"`
    pub role: String,
    pub minion_id: Option<String>,
}

const MAX_ID_LEN: usize = 200;

fn id_field(req: &Value, key: &str) -> Result<Option<String>, String> {
    match req.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.is_empty() && s.len() <= MAX_ID_LEN && !s.chars().any(char::is_control) => Ok(Some(s.clone())),
        Some(_) => Err(format!("bad {key}")),
    }
}

/// `None` = an old-style `open` (nothing about the brain in it): behaviour is exactly what it always was.
/// A `role` needs a `request_id` (`missing request_id`); a `request_id` alone means `minion`.
pub fn plan_open_request(req: &Value) -> Result<Option<OpenPlan>, String> {
    let request_id = id_field(req, "request_id")?;
    let minion_id = id_field(req, "minion_id")?;
    let role = match req.get("role") {
        None | Some(Value::Null) => None,
        Some(Value::String(r)) if r == "minion" || r == "boss" => Some(r.clone()),
        Some(_) => return Err("unknown role".into()),
    };
    match (request_id, role) {
        (None, None) => Ok(None),
        (None, Some(_)) => Err("missing request_id".into()),
        (Some(request_id), role) => Ok(Some(OpenPlan { request_id, role: role.unwrap_or_else(|| "minion".into()), minion_id })),
    }
}

/// A repeated `open` with the same `request_id` inside this window opens nothing and gets the first answer again.
pub const IDEMPOTENCY_WINDOW_MS: u64 = 10 * 60 * 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct CachedOpen {
    pub session_id: Option<String>,
    pub started_at: i64,
}

#[derive(Debug, Default)]
pub struct OpenCache {
    map: HashMap<String, (u64, CachedOpen)>,
}

impl OpenCache {
    pub fn get(&mut self, request_id: &str, now_ms: u64) -> Option<CachedOpen> {
        self.map.retain(|_, (at, _)| now_ms.saturating_sub(*at) < IDEMPOTENCY_WINDOW_MS);
        self.map.get(request_id).map(|(_, c)| c.clone())
    }

    pub fn put(&mut self, request_id: &str, now_ms: u64, open: CachedOpen) {
        self.map.insert(request_id.to_string(), (now_ms, open));
    }
}

/// The open cache of the running app, and the lock that lets one `open` at a time through (they are rare, and two with the
/// same `request_id` must not both start a session).
pub fn open_state() -> &'static Mutex<OpenCache> {
    static C: OnceLock<Mutex<OpenCache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(OpenCache::default()))
}

/// Events pushed by calls (`open` announces its session at once) for every subscription to pick up on its next look.
#[derive(Debug, Default)]
pub struct Bus {
    seq: u64,
    ring: std::collections::VecDeque<(u64, Value)>,
}

const BUS_CAP: usize = 100;

impl Bus {
    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn push(&mut self, v: Value) {
        self.seq += 1;
        self.ring.push_back((self.seq, v));
        while self.ring.len() > BUS_CAP {
            self.ring.pop_front();
        }
    }

    /// What was pushed after `last`, and the new position to ask from next time.
    pub fn since(&self, last: u64) -> (Vec<Value>, u64) {
        (self.ring.iter().filter(|(n, _)| *n > last).map(|(_, v)| v.clone()).collect(), self.seq)
    }
}

pub fn shared_bus() -> &'static Mutex<Bus> {
    static B: OnceLock<Mutex<Bus>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(Bus::default()))
}

/// The `session_opened` event for a session an `open` call has just started.
pub fn opened_by_call(session_id: &str, tool: &str, cwd: &str, plan: &OpenPlan, device_id: &str, ts: u64) -> Value {
    json!({
        "event": "session_opened", "session_id": session_id, "tool": tool, "cwd": cwd, "branch": "", "title": "",
        "role": plan.role, "request_id": plan.request_id, "device_id": device_id, "ts": ts,
    })
}


/// An `open` of a tool that cannot be told its session id (codex, opencode): the session is found afterwards, by tool, directory
/// and start time, and gets its tag then.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingOpen {
    pub tool: String,
    pub cwd: String,
    pub started_at_ms: i64,
    pub plan: OpenPlan,
}

/// Matches running, untagged sessions to pending opens (oldest first), tags them and removes the pending entries. Returns
/// `(request_id, session_id)` of what it matched. Pending entries older than the idempotency window are dropped.
pub fn claim_pending(pending: &mut Vec<PendingOpen>, sessions: &[SessionInfo], tags: &mut Tags, now_ms: u64) -> Vec<(String, String)> {
    pending.retain(|p| (now_ms as i64) - p.started_at_ms < IDEMPOTENCY_WINDOW_MS as i64);
    let mut claimed = Vec::new();
    let mut i = 0;
    while i < pending.len() {
        let p = &pending[i];
        // `mtime` is in seconds; a second of slack because the tool's first write can land in the same second as the call
        let found = sessions
            .iter()
            .filter(|s| s.running && s.tool == p.tool && s.cwd == p.cwd && s.mtime * 1000 + 1000 >= p.started_at_ms && tags.get(&s.session_id).is_none())
            .max_by_key(|s| s.mtime);
        match found {
            Some(s) => {
                tags.set(&s.session_id, Tag { role: p.plan.role.clone(), request_id: Some(p.plan.request_id.clone()), minion_id: p.plan.minion_id.clone() });
                claimed.push((p.plan.request_id.clone(), s.session_id.clone()));
                pending.remove(i);
            }
            None => i += 1,
        }
    }
    claimed
}

pub fn pending_opens() -> &'static Mutex<Vec<PendingOpen>> {
    static P: OnceLock<Mutex<Vec<PendingOpen>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(Vec::new()))
}

/// Writes the tags to disk, except in unit tests (they must not leave test sessions in the user's real file).
pub fn persist_tags(tags: &Tags) {
    #[cfg(not(test))]
    if let Some(h) = dirs::home_dir() {
        tags.save(&tags_file(&h));
    }
    #[cfg(test)]
    let _ = tags;
}

/// One look for sessions waiting to be matched (see [`claim_pending`]) against the live state; persists what it tagged.
pub fn claim_pending_shared(sessions: &[SessionInfo], now_ms: u64) -> Vec<(String, String)> {
    let mut pend = pending_opens().lock().unwrap_or_else(|e| e.into_inner());
    if pend.is_empty() {
        return Vec::new();
    }
    let mut tags = shared_tags().lock().unwrap_or_else(|e| e.into_inner());
    let claimed = claim_pending(&mut pend, sessions, &mut tags, now_ms);
    if !claimed.is_empty() {
        persist_tags(&tags);
    }
    claimed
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

    #[test]
    fn a_new_uuid_has_the_shape_claude_accepts() {
        for _ in 0..50 {
            let u = new_uuid_v4();
            let parts: Vec<&str> = u.split('-').collect();
            assert_eq!(parts.iter().map(|p| p.len()).collect::<Vec<_>>(), [8, 4, 4, 4, 12], "{u}");
            assert!(u.chars().all(|c| c == '-' || c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{u}");
            assert!(parts[2].starts_with('4'), "version 4: {u}");
            assert!("89ab".contains(parts[3].chars().next().unwrap()), "variant: {u}");
        }
        assert_ne!(new_uuid_v4(), new_uuid_v4());
    }

    /// C5
    #[test]
    fn open_requests_are_old_style_minion_or_boss_and_a_role_needs_a_request_id() {
        // nothing about the brain: the old path, unchanged
        assert_eq!(plan_open_request(&json!({"op":"open","tool":"claude","cwd":"/x"})), Ok(None));
        // a request id alone means minion
        assert_eq!(plan_open_request(&json!({"request_id":"r1"})), Ok(Some(OpenPlan { request_id: "r1".into(), role: "minion".into(), minion_id: None })));
        assert_eq!(plan_open_request(&json!({"request_id":"r1","role":"boss","minion_id":"mn_1"})), Ok(Some(OpenPlan { request_id: "r1".into(), role: "boss".into(), minion_id: Some("mn_1".into()) })));
        // a role without one is refused
        assert_eq!(plan_open_request(&json!({"role":"minion"})), Err("missing request_id".into()));
        assert_eq!(plan_open_request(&json!({"role":"boss"})), Err("missing request_id".into()));
        // junk is refused rather than guessed at
        assert_eq!(plan_open_request(&json!({"request_id":"r1","role":"admin"})), Err("unknown role".into()));
        assert_eq!(plan_open_request(&json!({"request_id":""})), Err("bad request_id".into()));
        assert_eq!(plan_open_request(&json!({"request_id":7})), Err("bad request_id".into()));
        assert_eq!(plan_open_request(&json!({"request_id":"a".repeat(MAX_ID_LEN + 1)})), Err("bad request_id".into()));
        assert_eq!(plan_open_request(&json!({"request_id":"r\n1"})), Err("bad request_id".into()));
    }

    /// C2
    #[test]
    fn a_repeated_request_id_gets_the_first_answer_for_ten_minutes_only() {
        let mut c = OpenCache::default();
        assert_eq!(c.get("r1", 0), None);
        c.put("r1", 1_000, CachedOpen { session_id: Some("s1".into()), started_at: 5 });
        assert_eq!(c.get("r1", 1_000 + 60_000).unwrap().session_id.as_deref(), Some("s1"));
        assert_eq!(c.get("r2", 1_000 + 60_000), None, "another request id is another request");
        assert_eq!(c.get("r1", 1_000 + IDEMPOTENCY_WINDOW_MS), None, "after the window it is a new request");
    }

    #[test]
    fn the_bus_hands_each_reader_only_what_came_after_its_position() {
        let mut b = Bus::default();
        let start = b.seq();
        b.push(json!({"n": 1}));
        b.push(json!({"n": 2}));
        let (got, pos) = b.since(start);
        assert_eq!(got.len(), 2);
        assert_eq!(b.since(pos).0.len(), 0, "nothing twice");
        b.push(json!({"n": 3}));
        assert_eq!(b.since(pos).0, vec![json!({"n": 3})]);
        for i in 0..(BUS_CAP + 10) {
            b.push(json!({ "i": i }));
        }
        assert!(b.since(0).0.len() <= BUS_CAP, "old events are dropped");
    }

    #[test]
    fn a_session_that_shows_up_later_is_matched_to_the_open_that_started_it() {
        let plan = OpenPlan { request_id: "r1".into(), role: "minion".into(), minion_id: Some("mn_1".into()) };
        let mut pending = vec![PendingOpen { tool: "codex".into(), cwd: "/Users/me/p".into(), started_at_ms: 10_000, plan }];
        let mut tags = Tags::default();
        let mut other = sess("other-dir", true);
        other.tool = "codex".into();
        other.cwd = "/Users/me/q".into();
        other.mtime = 20;
        let mut old = sess("started-before", true);
        old.tool = "codex".into();
        old.mtime = 1; // 1 s: long before the call
        let mut right = sess("right", true);
        right.tool = "codex".into();
        right.mtime = 11; // after the call (10 s)
        assert!(claim_pending(&mut pending, &[other.clone(), old.clone()], &mut tags, 12_000).is_empty(), "wrong directory and too old do not match");
        assert_eq!(pending.len(), 1, "still waiting");
        let got = claim_pending(&mut pending, &[other, old, right], &mut tags, 12_000);
        assert_eq!(got, [("r1".to_string(), "right".to_string())]);
        assert!(pending.is_empty());
        assert_eq!(tags.get("right").unwrap().request_id.as_deref(), Some("r1"));
        assert_eq!(tags.get("right").unwrap().minion_id.as_deref(), Some("mn_1"));
    }

    #[test]
    fn two_pending_opens_in_one_directory_claim_one_session_each() {
        let mk = |r: &str| OpenPlan { request_id: r.into(), role: "minion".into(), minion_id: None };
        let mut pending = vec![
            PendingOpen { tool: "claude".into(), cwd: "/Users/me/p".into(), started_at_ms: 1_000, plan: mk("r1") },
            PendingOpen { tool: "claude".into(), cwd: "/Users/me/p".into(), started_at_ms: 1_000, plan: mk("r2") },
        ];
        let mut tags = Tags::default();
        let (mut a, mut b) = (sess("a", true), sess("b", true));
        a.mtime = 5;
        b.mtime = 6;
        let got = claim_pending(&mut pending, &[a, b], &mut tags, 2_000);
        let sessions: HashSet<&str> = got.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(got.len(), 2);
        assert_eq!(sessions.len(), 2, "one session is never given to two opens");
    }

    #[test]
    fn a_pending_open_is_given_up_after_the_window() {
        let plan = OpenPlan { request_id: "r1".into(), role: "minion".into(), minion_id: None };
        let mut pending = vec![PendingOpen { tool: "codex".into(), cwd: "/x".into(), started_at_ms: 0, plan }];
        claim_pending(&mut pending, &[], &mut Tags::default(), IDEMPOTENCY_WINDOW_MS + 1);
        assert!(pending.is_empty());
    }
}
