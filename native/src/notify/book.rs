//! Notification record reducer (pure logic, #215 section 4).
//!
//! - **At most one record per session**; a new one replaces the old (following the reference product's "one entry per pane, latest only"); the same unhandled event does not pop up again
//! - **Names are not stored**: looked up from the session list by session_id at render time (#8: a rename shows up in the notification)
//! - Mark-read / withdraw / clear all return "which system banners to withdraw", for the caller to hand to the system notification layer
//! - Persistence stores records only; they are restored at startup, but **banners are not re-sent** (`from_saved` produces no Effects)
//!
//! Why this is tested on its own: when wrong, the UI shows "the bell dot stuck on a stale unread" (#215 problem 6),
//! "a banner popped up but the center was not updated / its time did not change" (problem 3), "one burst of banners per restart" (problem 2),
//! "the banner is still in the system notification center after being read", "after upgrading to the GPUI version the Tauri version's notification records are gone".

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::deliver::Delivery;
use super::model::Kind;

pub const MAX_RECORDS: usize = 100;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Record {
    pub session_id: String,
    pub kind: Kind,
    /// Claude's own words (only from hooks; empty on the status-file path)
    #[serde(default)]
    pub message: String,
    /// Timestamp in milliseconds
    pub at: i64,
    pub read: bool,
}

/// A banner to hand to the system notification layer (identifier = session id; a newer one for the same session replaces the old)
#[derive(Clone, Debug, PartialEq)]
pub struct Banner {
    pub session_id: String,
    pub kind: Kind,
    pub message: String,
    pub sound: bool,
}

/// Side effects of one operation
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Effects {
    /// Records changed (save, redraw, update the Dock badge)
    pub changed: bool,
    pub banner: Option<Banner>,
    /// System banners to withdraw (session ids)
    pub withdraw: Vec<String>,
    /// Flash the window
    pub flash: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Book {
    /// Newest first
    pub records: Vec<Record>,
    /// Sessions that have already flashed the window during this wait (not persisted). Cleared on leaving the wait / Clear,
    /// so the next wait can flash again. **Takes no record slot**: a glance without handling, then switching away, still notifies normally (the lesson of the Tauri version's flashedRef)
    flashed: HashSet<String>,
}

impl Book {
    /// Restore from `NativeState.notifications`. Accepts the new shape (`Record`) and the old shape imported from the Tauri version's localStorage
    /// (`{sessionId, timestamp, isRead, waitingFor, …}`); only the newest entry per session is kept; bad entries are skipped
    pub fn from_saved(values: &[Value]) -> Self {
        let mut all: Vec<Record> = values.iter().filter_map(parse_saved).collect();
        // Newest first; keep only the newest entry per session
        all.sort_by(|a, b| b.at.cmp(&a.at));
        let mut seen = HashSet::new();
        all.retain(|r| seen.insert(r.session_id.clone()));
        all.truncate(MAX_RECORDS);
        Self { records: all, flashed: HashSet::new() }
    }

    pub fn to_saved(&self) -> Vec<Value> {
        self.records.iter().filter_map(|r| serde_json::to_value(r).ok()).collect()
    }

    pub fn unread_count(&self) -> usize {
        self.records.iter().filter(|r| !r.read).count()
    }

    pub fn get(&self, session_id: &str) -> Option<&Record> {
        self.records.iter().find(|r| r.session_id == session_id)
    }

    /// A notification arrived (`d` is the result of `deliver`)
    pub fn notify(&mut self, session_id: &str, kind: Kind, message: &str, at: i64, d: Delivery) -> Effects {
        let mut e = Effects::default();
        if d.flash && self.flashed.insert(session_id.to_string()) {
            e.flash = true;
        }
        if !d.record {
            return e;
        }
        let idx = self.records.iter().position(|r| r.session_id == session_id);
        if let Some(i) = idx {
            let r = &mut self.records[i];
            // The same event is still unhandled (unread, same kind): do not pop up again, just fill in the body
            if !r.read && r.kind == kind {
                if !message.is_empty() && r.message != message {
                    r.message = message.to_string();
                    e.changed = true;
                }
                return e;
            }
            self.records.remove(i);
        }
        self.records.insert(0, Record { session_id: session_id.into(), kind, message: message.into(), at, read: !d.unread });
        self.records.truncate(MAX_RECORDS);
        e.changed = true;
        if d.banner {
            e.banner = Some(Banner { session_id: session_id.into(), kind, message: message.into(), sound: d.sound });
        } else if idx.is_some() {
            // The old banner may still be in the system notification center while this new one is not shown: withdraw it so the two do not describe different events
            e.withdraw.push(session_id.into());
        }
        e
    }

    /// Left the wait: mark the entry that needs action as read and withdraw it; completed / error are left alone
    pub fn resolve(&mut self, session_id: &str) -> Effects {
        self.flashed.remove(session_id);
        match self.get(session_id) {
            Some(r) if r.kind.needs_action() => self.mark_read(session_id),
            _ => Effects::default(),
        }
    }

    /// The user sent another message / the session ended: mark everything read and withdraw
    pub fn clear_session(&mut self, session_id: &str) -> Effects {
        self.flashed.remove(session_id);
        self.mark_read(session_id)
    }

    /// Seen (switched to this tab, clicked the banner, clicked the entry in the notification center)
    pub fn mark_read(&mut self, session_id: &str) -> Effects {
        let mut e = Effects::default();
        if let Some(r) = self.records.iter_mut().find(|r| r.session_id == session_id && !r.read) {
            r.read = true;
            e.changed = true;
            e.withdraw.push(session_id.into());
        }
        e
    }

    pub fn mark_all_read(&mut self) -> Effects {
        let mut e = Effects::default();
        for r in self.records.iter_mut().filter(|r| !r.read) {
            r.read = true;
            e.changed = true;
            e.withdraw.push(r.session_id.clone());
        }
        e
    }

    /// The × on an entry in the notification center
    pub fn remove(&mut self, session_id: &str) -> Effects {
        let mut e = Effects::default();
        if let Some(i) = self.records.iter().position(|r| r.session_id == session_id) {
            self.records.remove(i);
            e.changed = true;
            e.withdraw.push(session_id.into());
        }
        e
    }

    pub fn clear_all(&mut self) -> Effects {
        let mut e = Effects::default();
        if !self.records.is_empty() {
            e.changed = true;
            e.withdraw = self.records.drain(..).map(|r| r.session_id).collect();
        }
        e
    }
}

/// One saved entry -> Record. The new shape is deserialized directly; otherwise it is read as the Tauri version's old shape
fn parse_saved(v: &Value) -> Option<Record> {
    if let Ok(r) = serde_json::from_value::<Record>(v.clone()) {
        return Some(r);
    }
    let sid = v.get("sessionId")?.as_str().filter(|s| !s.is_empty())?;
    let at = v.get("timestamp")?.as_i64()?;
    let read = v.get("isRead").and_then(Value::as_bool).unwrap_or(true);
    let kind = if v.get("waitingFor").and_then(Value::as_str) == Some("user") { Kind::NeedsInput } else { Kind::NeedsPermission };
    Some(Record { session_id: sid.into(), kind, message: String::new(), at, read })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const LOUD: Delivery = Delivery { record: true, unread: true, banner: true, sound: true, flash: false };
    const QUIET: Delivery = Delivery { record: true, unread: true, banner: false, sound: false, flash: false };
    const FLASH: Delivery = Delivery { record: false, unread: false, banner: false, sound: false, flash: true };

    fn banner(sid: &str, kind: Kind, msg: &str, sound: bool) -> Option<Banner> {
        Some(Banner { session_id: sid.into(), kind, message: msg.into(), sound })
    }

    #[test]
    fn one_record_per_session_newest_first() {
        let mut b = Book::default();
        let e = b.notify("a", Kind::NeedsPermission, "用 Bash？", 1000, LOUD);
        assert!(e.changed);
        assert_eq!(e.banner, banner("a", Kind::NeedsPermission, "用 Bash？", true));
        b.notify("b", Kind::NeedsInput, "", 2000, LOUD);
        assert_eq!(b.records.iter().map(|r| r.session_id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
        assert_eq!(b.unread_count(), 2);

        // Same session, different kind: replace the old one, move it to the front, pop up again (same identifier, so the old banner is replaced in the system)
        let e = b.notify("a", Kind::TurnComplete, "好了", 3000, LOUD);
        assert_eq!(b.records.len(), 2);
        assert_eq!(b.records[0], Record { session_id: "a".into(), kind: Kind::TurnComplete, message: "好了".into(), at: 3000, read: false });
        assert!(e.banner.is_some());
    }

    #[test]
    fn same_unread_event_does_not_ring_twice() {
        // #215 problem 3 + checklist G "no duplicate when the same session has an unread": hook and status file each report the same event once
        let mut b = Book::default();
        b.notify("a", Kind::NeedsPermission, "", 1000, LOUD);
        let e = b.notify("a", Kind::NeedsPermission, "Claude needs your permission to use Bash", 1500, LOUD);
        assert_eq!(e.banner, None, "不再弹");
        assert!(e.changed, "但补上了正文");
        assert_eq!(b.records[0].message, "Claude needs your permission to use Bash");
        assert_eq!(b.records[0].at, 1000, "时间还是第一次的");
        let e = b.notify("a", Kind::NeedsPermission, "", 1600, LOUD);
        assert_eq!(e, Effects::default(), "空正文不覆盖已有正文，什么都没变");
        assert_eq!(b.records.len(), 1);
    }

    #[test]
    fn read_record_is_replaced_by_a_new_event() {
        // Checklist G "a session read before the restart may trigger notifications again": a read entry does not block a new one
        let mut b = Book::default();
        b.notify("a", Kind::NeedsPermission, "", 1000, LOUD);
        b.mark_read("a");
        let e = b.notify("a", Kind::NeedsPermission, "", 2000, LOUD);
        assert!(e.banner.is_some());
        assert!(!b.records[0].read);
        assert_eq!(b.records[0].at, 2000);
    }

    #[test]
    fn quiet_delivery_records_without_banner_and_withdraws_stale_one() {
        let mut b = Book::default();
        b.notify("a", Kind::NeedsPermission, "", 1000, LOUD);
        // The old banner is still in the system notification center and the new one shows no banner (e.g. the master switch is off) -> withdraw the old banner so the two do not disagree
        let e = b.notify("a", Kind::TurnComplete, "", 2000, QUIET);
        assert_eq!(e.banner, None);
        assert_eq!(e.withdraw, ["a"]);
        assert_eq!(b.records[0].kind, Kind::TurnComplete);
    }

    #[test]
    fn flash_does_not_take_a_record_and_happens_once_per_wait() {
        let mut b = Book::default();
        let e = b.notify("a", Kind::NeedsPermission, "", 1000, FLASH);
        assert!(e.flash && !e.changed && e.banner.is_none());
        assert!(b.records.is_empty(), "正看着：不进中心");
        assert!(!b.notify("a", Kind::NeedsPermission, "", 1100, FLASH).flash, "同一轮等待只闪一次");
        // Switched away while it is still waiting: notify as usual (the one-way gate that the Tauri version's flashedRef fixed)
        let e = b.notify("a", Kind::NeedsPermission, "", 1200, LOUD);
        assert!(e.banner.is_some());
        // After leaving the wait, the next wait can flash again
        b.resolve("a");
        assert!(b.notify("a", Kind::NeedsPermission, "", 1300, FLASH).flash);
        b.clear_session("a");
        assert!(b.notify("a", Kind::NeedsPermission, "", 1400, FLASH).flash);
    }

    #[test]
    fn resolve_only_touches_needs_action() {
        let mut b = Book::default();
        b.notify("a", Kind::NeedsPermission, "", 1000, LOUD);
        b.notify("c", Kind::TurnComplete, "好了", 1000, LOUD);
        let e = b.resolve("a");
        assert_eq!(e.withdraw, ["a"], "批准了：撤回横幅");
        assert!(b.get("a").unwrap().read, "#215 问题 6：在终端里批准后不再挂着未读");
        let e = b.resolve("c");
        assert_eq!(e, Effects::default(), "已完成不因离开等待而消失");
        assert!(!b.get("c").unwrap().read);
        assert_eq!(b.resolve("nope"), Effects::default());
    }

    #[test]
    fn clear_session_reads_everything_for_that_session() {
        let mut b = Book::default();
        b.notify("c", Kind::TurnComplete, "好了", 1000, LOUD);
        let e = b.clear_session("c");
        assert!(e.changed);
        assert_eq!(e.withdraw, ["c"]);
        assert!(b.get("c").unwrap().read);
        assert_eq!(b.clear_session("c").withdraw, Vec::<String>::new(), "已读的不重复撤回");
    }

    #[test]
    fn read_remove_and_clear_withdraw_banners() {
        let mut b = Book::default();
        b.notify("a", Kind::NeedsPermission, "", 1000, LOUD);
        b.notify("b", Kind::NeedsInput, "", 2000, LOUD);
        b.notify("c", Kind::Error, "e", 3000, LOUD);
        assert_eq!(b.mark_read("a").withdraw, ["a"]);
        assert_eq!(b.mark_read("a"), Effects::default(), "已读再标没变化");
        assert_eq!(b.unread_count(), 2);
        let e = b.mark_all_read();
        assert!(e.changed);
        let mut w = e.withdraw.clone();
        w.sort();
        assert_eq!(w, ["b", "c"], "只撤回原来未读的");
        assert_eq!(b.unread_count(), 0);

        let e = b.remove("b");
        assert!(e.changed);
        assert_eq!(e.withdraw, ["b"], "移除时系统通知中心里的也删掉");
        assert!(b.get("b").is_none());
        let e = b.clear_all();
        let mut w = e.withdraw.clone();
        w.sort();
        assert_eq!(w, ["a", "c"]);
        assert!(b.records.is_empty());
        assert_eq!(b.clear_all(), Effects::default());
    }

    #[test]
    fn capped_at_100() {
        let mut b = Book::default();
        for i in 0..130 {
            b.notify(&format!("s{i}"), Kind::NeedsPermission, "", i, QUIET);
        }
        assert_eq!(b.records.len(), MAX_RECORDS);
        assert_eq!(b.records[0].session_id, "s129");
        assert_eq!(b.records.last().unwrap().session_id, "s30", "挤掉最旧的");
    }

    #[test]
    fn restore_roundtrip_and_tauri_shape() {
        let mut b = Book::default();
        b.notify("a", Kind::NeedsPermission, "m", 1000, LOUD);
        b.notify("b", Kind::TurnComplete, "", 2000, QUIET);
        b.mark_read("a");
        let saved = b.to_saved();
        let back = Book::from_saved(&saved);
        assert_eq!(back.records, b.records, "往返");
        assert_eq!(back.unread_count(), 1);

        // Old shape in the Tauri version's localStorage: one entry per wait, with a name snapshot; one session may have several
        let old = vec![
            json!({"id":"a-3","sessionId":"a","sessionName":"旧名字","projectLabel":"p","timestamp":3000,"isRead":false,"kind":"waiting","source":"hook"}),
            json!({"id":"b-2","sessionId":"b","sessionName":"x","projectLabel":"","timestamp":2000,"isRead":true,"kind":"waiting","waitingFor":"user"}),
            json!({"id":"a-1","sessionId":"a","sessionName":"旧名字","projectLabel":"p","timestamp":1000,"isRead":true,"kind":"waiting"}),
            json!({"坏的": true}),
            json!("也是坏的"),
        ];
        let b = Book::from_saved(&old);
        assert_eq!(
            b.records,
            vec![
                Record { session_id: "a".into(), kind: Kind::NeedsPermission, message: String::new(), at: 3000, read: false },
                Record { session_id: "b".into(), kind: Kind::NeedsInput, message: String::new(), at: 2000, read: true },
            ],
            "每会话留最新一条；waitingFor=user 是等回答；名字不带过来"
        );
    }

    #[test]
    fn restore_sorts_newest_first_and_caps() {
        let vals: Vec<Value> = (0..120)
            .map(|i| serde_json::to_value(Record { session_id: format!("s{i}"), kind: Kind::Error, message: String::new(), at: i, read: true }).unwrap())
            .collect();
        let b = Book::from_saved(&vals);
        assert_eq!(b.records.len(), MAX_RECORDS);
        assert_eq!(b.records[0].at, 119);
    }
}
