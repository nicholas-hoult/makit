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

/// What a session gets besides the status line when it is started from a makit terminal (#351).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionExtras {
    /// Carry the notification hooks (`hook::HOOK_EVENTS`) in the session itself, so makit's notifications work without the
    /// hook having been installed into the user's global `~/.claude/settings.json`. Skipped when it is installed there (the same
    /// events would fire twice and every notification would show up twice).
    pub hooks: bool,
    /// A `SessionStart` hook that hands Claude a short note about makit ([`SESSION_CONTEXT`]). On by default in makit (the user can turn it off in Settings); the helper that builds the file takes it as a plain flag.
    pub context: bool,
}

/// The note the `SessionStart` hook adds to the session's context. Facts only: nothing here may promise a feature makit
/// does not have, because the model will repeat it to the user.
pub const SESSION_CONTEXT: &str = "This session runs inside makit, a desktop app that lists and manages Claude Code, Codex and OpenCode sessions (terminals, split panes, live status). \
Useful facts: if the environment variable MAKIT_SESSION_ID is set it holds this session's id. makit shows the session's state \
(running, waiting for approval, idle) and notifies the user when it needs approval or an answer and when it finishes, so you do not \
need to announce either. The user can resume this session later from makit's sidebar, so when you finish a long task end with one \
line saying where things stand. The terminal you run in is owned by makit: do not close or kill its process. \
If the user asks how to change something in makit itself: Settings opens with Cmd+, (or the gear button at the top of the sidebar) and \
has these sections: Language; Theme (any iTerm2 colour scheme can be imported); System notifications (approval needed, waiting for \
an answer, task done; optional sound); Pane landing icon (shown when switching panes with Option+Cmd and an arrow or a number); \
Conversation view (reflowable, experimental); Local session link (off by default: lets other programs on this Mac read the \
sessions through ~/.makit/link.sock, and with a second switch reply, approve or stop in them); Session capacity (caps how many \
sessions run at once); Hover detail card; Diagnostics (logs in ~/.claude/makit/logs, copy diagnostics, environment check); \
Updates; Keyboard shortcuts (a table of every shortcut).";

/// The settings sections the note names, spelled as the Settings page titles them: a test checks each against the English locale, so
/// renaming a section there cannot leave the note sending the model to a heading that no longer exists.
#[cfg(test)]
const SETTINGS_SECTIONS: [&str; 10] = [
    "Language", "Theme", "System notifications", "Pane landing icon", "Conversation view", "Local session link", "Session capacity",
    "Hover detail card", "Diagnostics", "Updates",
];

/// `~/.claude/makit/session-context.json`: what the `SessionStart` hook prints (Claude Code reads `additionalContext` from it).
pub fn context_path(home: &Path) -> PathBuf {
    home.join(".claude").join("makit").join("session-context.json")
}

pub fn context_json() -> String {
    json!({ "hookSpecificOutput": { "hookEventName": "SessionStart", "additionalContext": SESSION_CONTEXT } }).to_string()
}

/// What Settings shows under the note's switch.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum NoteStatus {
    /// The switch is off: new sessions get no note.
    Off,
    /// On, and the file the hook prints holds the current note.
    Ready,
    /// On, but the file is absent or outdated (it is rewritten when the app starts and when the switch changes).
    Missing,
}

pub fn note_status(home: &Path, on: bool) -> NoteStatus {
    if !on {
        return NoteStatus::Off;
    }
    match std::fs::read_to_string(context_path(home)) {
        Ok(text) if text == context_json() => NoteStatus::Ready,
        _ => NoteStatus::Missing,
    }
}

/// Single-quote a path for the shell command Claude Code runs a hook with.
fn sh_quote(p: &Path) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"))
}

/// The settings file's content: the status line (when the helper is there) and the hooks asked for.
pub fn settings_json(helper: Option<&Path>, hook_cmd: Option<&str>, context_cmd: Option<&str>) -> String {
    let mut v = json!({});
    if let Some(h) = helper {
        v["statusLine"] = json!({ "type": "command", "command": h.to_string_lossy() });
    }
    let mut hooks = serde_json::Map::new();
    if let Some(cmd) = hook_cmd {
        for ev in crate::hook::HOOK_EVENTS {
            hooks.insert(ev.to_string(), json!([{ "hooks": [{ "type": "command", "command": cmd }] }]));
        }
    }
    if let Some(cmd) = context_cmd {
        hooks.insert("SessionStart".into(), json!([{ "hooks": [{ "type": "command", "command": cmd }] }]));
    }
    if !hooks.is_empty() {
        v["hooks"] = Value::Object(hooks);
    }
    v.to_string()
}

/// Is makit's hook already in the user's global Claude Code settings (installed from Settings, #215)?
fn global_hook_installed(home: &Path) -> bool {
    let raw = std::fs::read_to_string(home.join(".claude").join("settings.json")).ok();
    matches!(crate::doctor::hook_config_of(raw.as_deref()), crate::doctor::HookConfig::Installed(n) if n > 0)
}

/// Write the settings file `claude --settings` is given in makit terminals. Returns the file's path, or `None` when there is nothing to
/// put in it. The status line needs the helper next to the app (a development build has none: nothing may point at a missing
/// program); the hooks do not need it, they run the app itself.
pub fn install_settings(home: &Path, app_exe: &Path, extras: SessionExtras) -> Option<PathBuf> {
    let path = settings_path(home);
    let helper = app_exe.parent().map(|d| d.join(makit_statusline::guard::BIN_NAME)).filter(|h| h.is_file());
    let sock = home.join(".claude").join("makit").join("hook.sock");
    // `|| echo '{}'`: a hook that cannot reach makit must still look like it ran fine to Claude Code
    let hook_cmd = (extras.hooks && !global_hook_installed(home)).then(|| format!("{} hook {} || echo '{{}}'", sh_quote(app_exe), sh_quote(&sock)));
    let context_cmd = extras.context.then(|| format!("cat {}", sh_quote(&context_path(home))));
    if helper.is_none() && hook_cmd.is_none() && context_cmd.is_none() {
        let _ = std::fs::remove_file(&path); // a stale file from an earlier install must not point at a missing program
        return None;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if context_cmd.is_some() {
        let ctx = context_json();
        if std::fs::read_to_string(context_path(home)).ok().as_deref() != Some(ctx.as_str()) {
            std::fs::write(context_path(home), ctx).ok()?;
        }
    }
    let text = settings_json(helper.as_deref(), hook_cmd.as_deref(), context_cmd.as_deref());
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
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

    /// Settings shows whether the makit note will really reach new sessions: the switch alone says nothing about the file the
    /// hook prints. Ready only when the switch is on AND the file holds exactly the current note.
    #[test]
    fn note_status_needs_the_switch_and_the_current_file() {
        let home = tmp("note-status");
        assert_eq!(note_status(&home, false), NoteStatus::Off, "off stays off even if a file is lying around");
        assert_eq!(note_status(&home, true), NoteStatus::Missing, "on, but nothing written yet");
        std::fs::create_dir_all(context_path(&home).parent().unwrap()).unwrap();
        std::fs::write(context_path(&home), "{\"stale\":true}").unwrap();
        assert_eq!(note_status(&home, true), NoteStatus::Missing, "an old note from another version does not count");
        std::fs::write(context_path(&home), context_json()).unwrap();
        assert_eq!(note_status(&home, true), NoteStatus::Ready);
        assert_eq!(note_status(&home, false), NoteStatus::Off);
        let _ = std::fs::remove_dir_all(&home);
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
        let none = SessionExtras::default();
        // development build, nothing else asked for: nothing is written, a stale file is removed
        std::fs::create_dir_all(settings_path(&home).parent().unwrap()).unwrap();
        std::fs::write(settings_path(&home), "stale").unwrap();
        assert_eq!(install_settings(&home, &exe, none), None);
        assert!(!settings_path(&home).exists());
        // packaged build
        let helper = app.join("makit-statusline");
        std::fs::write(&helper, "x").unwrap();
        let p = install_settings(&home, &exe, none).expect("helper is there");
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["statusLine"]["type"], "command");
        assert_eq!(v["statusLine"]["command"], helper.to_string_lossy().as_ref());
        assert!(v.get("hooks").is_none(), "no hooks unless asked for");
    }

    /// Why test: a session started from makit should notify without the user having installed the global hook; but when the global hook
    /// is there too, the same event would reach makit twice (two banners for one approval request).
    #[test]
    fn sessions_carry_the_notification_hooks_unless_they_are_installed_globally() {
        let home = tmp("hooks-home");
        let exe = tmp("hooks-app").join("makit-native");
        let on = SessionExtras { hooks: true, context: false };
        let p = install_settings(&home, &exe, on).expect("hooks need no helper, so a development build gets them too");
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert!(v.get("statusLine").is_none(), "no helper, no status line");
        for ev in crate::hook::HOOK_EVENTS {
            let cmd = v["hooks"][ev][0]["hooks"][0]["command"].as_str().unwrap_or_else(|| panic!("{ev} missing"));
            assert!(cmd.contains(" hook ") && cmd.contains("hook.sock") && cmd.ends_with("|| echo '{}'"), "{cmd}");
        }
        // the user already installed the hook globally: do not add it again
        let g = home.join(".claude").join("settings.json");
        std::fs::create_dir_all(g.parent().unwrap()).unwrap();
        let hooks: Value = crate::hook::HOOK_EVENTS.iter().map(|e| (e.to_string(), json!([{ "hooks": [{ "type": "command", "command": "/h/.claude/hooks/makit-hook.sh" }] }]))).collect::<serde_json::Map<_, _>>().into();
        std::fs::write(&g, json!({ "hooks": hooks }).to_string()).unwrap();
        assert_eq!(install_settings(&home, &exe, on), None, "nothing left to write: no helper, hooks already global");
    }

    /// Why test: the context note is opt-in, and when it is on the SessionStart hook has to print JSON Claude Code understands, from a
    /// file that exists. A wrong shape is silently ignored, so the user would think it is on and nothing would happen.
    #[test]
    fn the_context_note_is_opt_in_and_printed_as_session_start_context() {
        let home = tmp("ctx-home");
        let exe = tmp("ctx-app").join("makit-native");
        let off = SessionExtras { hooks: true, context: false };
        let v: Value = serde_json::from_str(&std::fs::read_to_string(install_settings(&home, &exe, off).unwrap()).unwrap()).unwrap();
        assert!(v["hooks"].get("SessionStart").is_none() && !context_path(&home).exists());
        let on = SessionExtras { hooks: true, context: true };
        let v: Value = serde_json::from_str(&std::fs::read_to_string(install_settings(&home, &exe, on).unwrap()).unwrap()).unwrap();
        let cmd = v["hooks"]["SessionStart"][0]["hooks"][0]["command"].as_str().unwrap();
        assert!(cmd.starts_with("cat '") && cmd.contains("session-context.json"), "{cmd}");
        let printed: Value = serde_json::from_str(&std::fs::read_to_string(context_path(&home)).unwrap()).unwrap();
        assert_eq!(printed["hookSpecificOutput"]["hookEventName"], "SessionStart");
        assert!(printed["hookSpecificOutput"]["additionalContext"].as_str().unwrap().contains("makit"));
    }

    /// Why test: the note tells the model where makit's settings are. A section that was renamed or removed would make the model send the
    /// user to a heading that is not there.
    #[test]
    fn the_context_note_only_names_settings_sections_that_exist() {
        let en = include_str!("../../native/locales/en.json");
        for name in SETTINGS_SECTIONS.iter().chain(["Keyboard shortcuts"].iter()) {
            assert!(SESSION_CONTEXT.contains(name), "the note should mention {name}");
            assert!(en.contains(&format!(": \"{name}\"")), "Settings has no section titled {name}");
        }
        assert!(SESSION_CONTEXT.contains("Cmd+,"), "the shortcut that opens Settings");
    }

    #[test]
    fn paths_with_quotes_are_shell_quoted() {
        assert_eq!(sh_quote(Path::new("/a b/it's")), "'/a b/it'\\''s'");
    }
}
