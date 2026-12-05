//! What the status line helper reports to makit (#340).
//!
//! `makit-statusline` sends one JSON line per refresh over `hook.sock` (see `makit_statusline::snapshot`). This module keeps
//! the newest report of every session and the account-wide usage windows (the 5-hour and 7-day limits are per account, not
//! per session, so the newest report from *any* session wins). The account usage is saved to `usage.json`, so the numbers
//! are there right after makit starts, before any session has refreshed.
//!
//! Why it is tested on its own: a wrong rule here shows up as a wrong percentage in the UI. The two that matter: a window that
//! has already reset must not be shown as still full, and an old report arriving late must not overwrite a newer one.

use makit_statusline::snapshot::{Snapshot, Window};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The account-wide rate limit windows, as last reported.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Account {
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
    /// When the newest of the two was reported (unix ms).
    pub at_ms: u64,
}

impl Account {
    /// A window that has passed its reset time describes the previous period, so it is dropped rather than shown as full.
    pub fn live(&self, now_secs: i64) -> Account {
        let keep = |w: &Option<Window>| w.clone().filter(|w| w.resets_at > now_secs);
        Account { five_hour: keep(&self.five_hour), seven_day: keep(&self.seven_day), at_ms: self.at_ms }
    }

    fn to_json(&self) -> Value {
        let w = |w: &Option<Window>| w.as_ref().map(|w| json!({ "used_pct": w.used_pct, "resets_at": w.resets_at }));
        let mut o = serde_json::Map::new();
        o.insert("at_ms".into(), json!(self.at_ms));
        if let Some(x) = w(&self.five_hour) {
            o.insert("five_hour".into(), x);
        }
        if let Some(x) = w(&self.seven_day) {
            o.insert("seven_day".into(), x);
        }
        Value::Object(o)
    }

    fn from_json(v: &Value) -> Account {
        let w = |k: &str| -> Option<Window> {
            let x = v.get(k)?;
            Some(Window { used_pct: x.get("used_pct")?.as_f64()?, resets_at: x.get("resets_at")?.as_i64()? })
        };
        Account { five_hour: w("five_hour"), seven_day: w("seven_day"), at_ms: v.get("at_ms").and_then(Value::as_u64).unwrap_or(0) }
    }
}

/// What one received line changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub session_id: String,
    pub account_changed: bool,
}

#[derive(Debug, Default)]
pub struct Store {
    sessions: HashMap<String, Snapshot>,
    account: Account,
}

impl Store {
    pub fn with_account(account: Account) -> Store {
        Store { sessions: HashMap::new(), account }
    }

    /// Feed one line received on `hook.sock`. `None` when it is not a status line report (a normal hook payload).
    pub fn apply_line(&mut self, line: &str) -> Option<Applied> {
        let snap = Snapshot::from_line(line)?;
        let session_id = snap.session_id.clone();
        let mut account_changed = false;
        // A late, older report must not overwrite newer data. Per window, because the first report of a session has none.
        if snap.at_ms >= self.account.at_ms {
            for (mine, theirs) in [(&mut self.account.five_hour, &snap.five_hour), (&mut self.account.seven_day, &snap.seven_day)] {
                if let Some(w) = theirs {
                    if mine.as_ref() != Some(w) {
                        *mine = Some(w.clone());
                        account_changed = true;
                    }
                }
            }
            if account_changed {
                self.account.at_ms = snap.at_ms;
            }
        }
        let newer = self.sessions.get(&session_id).map_or(true, |old| snap.at_ms >= old.at_ms);
        if newer {
            self.sessions.insert(session_id.clone(), snap);
        }
        Some(Applied { session_id, account_changed })
    }

    pub fn session(&self, id: &str) -> Option<&Snapshot> {
        self.sessions.get(id)
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    /// Forget a session that ended, so the map does not grow for the whole run.
    pub fn forget(&mut self, id: &str) {
        self.sessions.remove(id);
    }
}

/// The one store of the running app. Reports arrive on the `hook.sock` connection threads, and the local session interface
/// reads it from its own threads, so it sits behind a lock instead of in UI state.
pub fn shared() -> &'static std::sync::Mutex<Store> {
    static STORE: std::sync::OnceLock<std::sync::Mutex<Store>> = std::sync::OnceLock::new();
    STORE.get_or_init(|| {
        let account = dirs::home_dir().and_then(|h| load_account(&usage_path(&h))).unwrap_or_default();
        std::sync::Mutex::new(Store::with_account(account))
    })
}

/// Called for every line received on `hook.sock`. `true` when the line was a status line report (it is then fully handled and
/// must not go on to the notification code); changed account usage is saved to `usage.json`.
pub fn ingest(line: &str) -> bool {
    // cheap pre-check: hook payloads are far more frequent than reports and must not pay for a parse
    if !line.contains(makit_statusline::snapshot::ENVELOPE_KIND) {
        return false;
    }
    let mut guard = match shared().lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    match guard.apply_line(line) {
        Some(applied) => {
            if applied.account_changed {
                if let Some(h) = dirs::home_dir() {
                    save_account(&usage_path(&h), guard.account());
                }
            }
            true
        }
        None => false,
    }
}

pub fn usage_path(home: &Path) -> PathBuf {
    home.join(".claude").join("makit").join("usage.json")
}

/// `None` for a missing or unreadable file: no data yet, never an error.
pub fn load_account(path: &Path) -> Option<Account> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    Some(Account::from_json(&v))
}

/// Writes only when the content changed (this runs after every status line refresh).
pub fn save_account(path: &Path, account: &Account) {
    let text = account.to_json().to_string();
    if std::fs::read_to_string(path).ok().as_deref() == Some(text.as_str()) {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, text);
}

/// The settings file given to `claude --settings`: it makes the helper the status line command for that session.
pub fn settings_path(home: &Path) -> PathBuf {
    home.join(".claude").join("makit").join("statusline-settings.json")
}

pub fn settings_json(helper: &Path) -> String {
    json!({ "statusLine": { "type": "command", "command": helper.to_string_lossy() } }).to_string()
}

/// Write the settings file for the helper next to the app. Returns the file's path, or `None` when the helper is not there
/// (a development build): without the helper nothing may point at it.
pub fn install_settings(home: &Path, app_exe: &Path) -> Option<PathBuf> {
    let helper = app_exe.parent()?.join(makit_statusline::guard::BIN_NAME);
    let path = settings_path(home);
    if !helper.is_file() {
        let _ = std::fs::remove_file(&path); // a stale file from an earlier install must not point at a missing program
        return None;
    }
    let text = settings_json(&helper);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&path, text).ok()?;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("makit-slstore-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn snap(id: &str, at: u64, five: Option<(f64, i64)>) -> Snapshot {
        Snapshot {
            session_id: id.into(),
            at_ms: at,
            five_hour: five.map(|(p, r)| Window { used_pct: p, resets_at: r }),
            ..Snapshot::default()
        }
    }

    #[test]
    fn a_status_line_report_is_stored_and_a_normal_hook_payload_is_ignored() {
        let mut st = Store::default();
        assert_eq!(st.apply_line(r#"{"hook_event_name":"Stop","session_id":"s1"}"#), None);
        assert_eq!(st.apply_line("not json"), None);
        let a = st.apply_line(&snap("s1", 100, None).to_line(100)).unwrap();
        assert_eq!(a, Applied { session_id: "s1".into(), account_changed: false });
        assert!(st.session("s1").is_some());
    }

    #[test]
    fn the_account_takes_usage_from_whichever_session_reported_it() {
        let mut st = Store::default();
        let a = st.apply_line(&snap("s1", 100, Some((35.0, 5000))).to_line(100)).unwrap();
        assert!(a.account_changed);
        // a second session that has no usage yet (before its first response) must not erase it
        st.apply_line(&snap("s2", 200, None).to_line(200));
        assert_eq!(st.account().five_hour, Some(Window { used_pct: 35.0, resets_at: 5000 }));
    }

    #[test]
    fn a_late_older_report_does_not_overwrite_newer_usage() {
        let mut st = Store::default();
        st.apply_line(&snap("s1", 200, Some((50.0, 5000))).to_line(200));
        let a = st.apply_line(&snap("s2", 100, Some((10.0, 5000))).to_line(100)).unwrap();
        assert!(!a.account_changed);
        assert_eq!(st.account().five_hour.as_ref().unwrap().used_pct, 50.0);
    }

    #[test]
    fn the_same_numbers_again_are_not_a_change() {
        // the caller saves usage.json only on a change: every refresh repeats most numbers
        let mut st = Store::default();
        st.apply_line(&snap("s1", 100, Some((35.0, 5000))).to_line(100));
        let a = st.apply_line(&snap("s1", 150, Some((35.0, 5000))).to_line(150)).unwrap();
        assert!(!a.account_changed);
    }

    #[test]
    fn a_window_that_has_reset_is_not_shown() {
        let acc = Account { five_hour: Some(Window { used_pct: 97.0, resets_at: 1000 }), seven_day: Some(Window { used_pct: 40.0, resets_at: 9000 }), at_ms: 1 };
        let live = acc.live(2000);
        assert_eq!(live.five_hour, None, "its period is over; showing 97% would be wrong");
        assert!(live.seven_day.is_some());
    }

    #[test]
    fn an_older_report_of_the_same_session_does_not_replace_a_newer_one() {
        let mut st = Store::default();
        st.apply_line(&Snapshot { cost_usd: Some(2.0), ..snap("s1", 200, None) }.to_line(200));
        st.apply_line(&Snapshot { cost_usd: Some(1.0), ..snap("s1", 100, None) }.to_line(100));
        assert_eq!(st.session("s1").unwrap().cost_usd, Some(2.0));
    }

    #[test]
    fn usage_survives_a_restart() {
        let dir = tmp("usage");
        let path = usage_path(&dir);
        assert_eq!(load_account(&path), None, "no file yet: no data, not an error");
        let acc = Account { five_hour: Some(Window { used_pct: 35.5, resets_at: 5000 }), seven_day: None, at_ms: 77 };
        save_account(&path, &acc);
        assert_eq!(load_account(&path), Some(acc.clone()));
        std::fs::write(&path, "garbage").unwrap();
        assert_eq!(load_account(&path), None, "a damaged file counts as no data");
    }

    #[test]
    fn forgetting_a_session_drops_only_that_session() {
        let mut st = Store::default();
        st.apply_line(&snap("s1", 1, None).to_line(1));
        st.apply_line(&snap("s2", 1, None).to_line(1));
        st.forget("s1");
        assert!(st.session("s1").is_none() && st.session("s2").is_some());
    }

    #[test]
    fn the_settings_file_points_claude_at_the_helper_next_to_the_app() {
        let home = tmp("settings-home");
        let app = tmp("settings-app");
        let exe = app.join("makit-native");
        // development build: no helper beside the executable -> nothing is written, a stale file is removed
        std::fs::create_dir_all(settings_path(&home).parent().unwrap()).unwrap();
        std::fs::write(settings_path(&home), "stale").unwrap();
        assert_eq!(install_settings(&home, &exe), None);
        assert!(!settings_path(&home).exists());
        // packaged build
        let helper = app.join("makit-statusline");
        std::fs::write(&helper, "x").unwrap();
        let p = install_settings(&home, &exe).expect("helper is there");
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["statusLine"]["type"], "command");
        assert_eq!(v["statusLine"]["command"], helper.to_string_lossy().as_ref());
    }
}
