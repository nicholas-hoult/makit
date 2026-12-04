//! The part of Claude Code's status line JSON that makit keeps (#340).
//!
//! Why this is its own module with tests: a wrong parse shows up as a wrong number in the UI (a 0% that really means
//! "no data yet", or a stale usage window that never goes away). The input comes from Claude Code and changes between
//! versions, so every field is optional and **a missing or null field is `None`, never 0**.
//!
//! Two real samples are checked in under `tests/fixtures/` (Claude Code 2.1.327): the call made when a session starts
//! (no `rate_limits`, null context) and the one after the first response (everything present).

use serde_json::{json, Map, Value};

/// One rate-limit window (`five_hour` or `seven_day`).
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// 0..=100
    pub used_pct: f64,
    /// Unix seconds when the window resets.
    pub resets_at: i64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub session_id: String,
    pub model: Option<String>,
    /// An API-price estimate, not what a subscription is billed.
    pub cost_usd: Option<f64>,
    /// Lines Claude changed in this session (not `git diff`).
    pub lines_added: Option<u64>,
    pub lines_removed: Option<u64>,
    pub duration_ms: Option<u64>,
    pub ctx_pct: Option<f64>,
    pub ctx_tokens: Option<u64>,
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
    /// When makit-statusline saw it (unix ms). 0 when parsed straight from Claude Code's JSON.
    pub at_ms: u64,
}

fn window(v: Option<&Value>) -> Option<Window> {
    let v = v?;
    let used_pct = v.get("used_percentage")?.as_f64()?;
    let r = v.get("resets_at")?;
    let resets_at = r.as_i64().or_else(|| r.as_f64().map(|f| f as i64))?;
    Some(Window { used_pct, resets_at })
}

/// `(percent, tokens)` of the context window. `used_percentage` wins; when it is null but the token counts are there
/// the percentage is derived from them; with neither, both are `None`.
pub fn context_of(v: &Value) -> (Option<f64>, Option<u64>) {
    let cw = match v.get("context_window") {
        Some(c) => c,
        None => return (None, None),
    };
    let tokens = cw.get("current_usage").filter(|u| u.is_object()).map(|u| {
        ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
            .iter()
            .map(|k| u.get(*k).and_then(Value::as_u64).unwrap_or(0))
            .sum::<u64>()
    });
    let size = cw.get("context_window_size").and_then(Value::as_u64).filter(|s| *s > 0);
    let pct = cw
        .get("used_percentage")
        .and_then(Value::as_f64)
        .or_else(|| match (tokens, size) {
            (Some(t), Some(s)) => Some(t as f64 * 100.0 / s as f64),
            _ => None,
        });
    (pct, tokens)
}

/// Parse the JSON Claude Code writes to a status line command's stdin. `None` for invalid JSON or a missing `session_id`.
pub fn parse_statusline(input: &str) -> Option<Snapshot> {
    let v: Value = serde_json::from_str(input).ok()?;
    let session_id = v.get("session_id")?.as_str()?.to_string();
    if session_id.is_empty() {
        return None;
    }
    let model = v
        .pointer("/model/display_name")
        .and_then(Value::as_str)
        .or_else(|| v.pointer("/model/id").and_then(Value::as_str))
        .map(str::to_string);
    let (ctx_pct, ctx_tokens) = context_of(&v);
    Some(Snapshot {
        session_id,
        model,
        cost_usd: v.pointer("/cost/total_cost_usd").and_then(Value::as_f64),
        lines_added: v.pointer("/cost/total_lines_added").and_then(Value::as_u64),
        lines_removed: v.pointer("/cost/total_lines_removed").and_then(Value::as_u64),
        duration_ms: v.pointer("/cost/total_duration_ms").and_then(Value::as_u64),
        ctx_pct,
        ctx_tokens,
        five_hour: window(v.pointer("/rate_limits/five_hour")),
        seven_day: window(v.pointer("/rate_limits/seven_day")),
        at_ms: 0,
    })
}

/// Marker in the one-line message sent to makit, so the hook socket can tell it apart from a hook payload.
pub const ENVELOPE_KEY: &str = "_makit";
pub const ENVELOPE_KIND: &str = "statusline";

impl Snapshot {
    /// The single line (no trailing newline) sent to makit over `hook.sock`. Absent fields are left out.
    pub fn to_line(&self, now_ms: u64) -> String {
        let mut o = Map::new();
        o.insert(ENVELOPE_KEY.into(), json!(ENVELOPE_KIND));
        o.insert("session_id".into(), json!(self.session_id));
        o.insert("at_ms".into(), json!(now_ms));
        if let Some(m) = &self.model {
            o.insert("model".into(), json!(m));
        }
        if let Some(x) = self.cost_usd {
            o.insert("cost_usd".into(), json!(x));
        }
        if let Some(x) = self.lines_added {
            o.insert("lines_added".into(), json!(x));
        }
        if let Some(x) = self.lines_removed {
            o.insert("lines_removed".into(), json!(x));
        }
        if let Some(x) = self.duration_ms {
            o.insert("duration_ms".into(), json!(x));
        }
        if let Some(x) = self.ctx_pct {
            o.insert("ctx_pct".into(), json!(x));
        }
        if let Some(x) = self.ctx_tokens {
            o.insert("ctx_tokens".into(), json!(x));
        }
        for (k, w) in [("five_hour", &self.five_hour), ("seven_day", &self.seven_day)] {
            if let Some(w) = w {
                o.insert(k.into(), json!({ "used_pct": w.used_pct, "resets_at": w.resets_at }));
            }
        }
        Value::Object(o).to_string()
    }

    /// Inverse of [`Snapshot::to_line`]; `None` when the line is not a statusline message.
    pub fn from_line(line: &str) -> Option<Snapshot> {
        let v: Value = serde_json::from_str(line.trim()).ok()?;
        if v.get(ENVELOPE_KEY)?.as_str()? != ENVELOPE_KIND {
            return None;
        }
        let w = |k: &str| -> Option<Window> {
            let x = v.get(k)?;
            Some(Window { used_pct: x.get("used_pct")?.as_f64()?, resets_at: x.get("resets_at")?.as_i64()? })
        };
        Some(Snapshot {
            session_id: v.get("session_id")?.as_str()?.to_string(),
            model: v.get("model").and_then(Value::as_str).map(str::to_string),
            cost_usd: v.get("cost_usd").and_then(Value::as_f64),
            lines_added: v.get("lines_added").and_then(Value::as_u64),
            lines_removed: v.get("lines_removed").and_then(Value::as_u64),
            duration_ms: v.get("duration_ms").and_then(Value::as_u64),
            ctx_pct: v.get("ctx_pct").and_then(Value::as_f64),
            ctx_tokens: v.get("ctx_tokens").and_then(Value::as_u64),
            five_hour: w("five_hour"),
            seven_day: w("seven_day"),
            at_ms: v.get("at_ms").and_then(Value::as_u64).unwrap_or(0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = include_str!("../tests/fixtures/sample-1-session-start.json");
    const AFTER: &str = include_str!("../tests/fixtures/sample-2-after-first-response.json");

    #[test]
    fn session_start_has_no_usage_and_no_context_percentage() {
        let s = parse_statusline(START).expect("real sample parses");
        assert_eq!(s.five_hour, None, "no rate_limits before the first response");
        assert_eq!(s.seven_day, None);
        assert_eq!(s.ctx_pct, None, "null used_percentage must stay None, not 0");
        assert_eq!(s.ctx_tokens, None, "null current_usage must stay None, not 0");
        assert_eq!(s.model.as_deref(), Some("Opus 5.5"));
    }

    #[test]
    fn after_the_first_response_everything_is_present() {
        let s = parse_statusline(AFTER).expect("real sample parses");
        assert_eq!(s.five_hour, Some(Window { used_pct: 35.0, resets_at: 1796422200 }));
        assert_eq!(s.seven_day, Some(Window { used_pct: 43.0, resets_at: 1796878800 }));
        assert_eq!(s.ctx_pct, Some(6.0));
        // 2 input + 30313 cache creation + 29277 cache read
        assert_eq!(s.ctx_tokens, Some(59592));
        assert!(s.cost_usd.unwrap() > 0.2);
        assert_eq!(s.lines_added, Some(0));
        assert!(s.duration_ms.unwrap() > 0);
    }

    #[test]
    fn invalid_json_and_missing_session_id_are_rejected() {
        assert_eq!(parse_statusline("not json"), None);
        assert_eq!(parse_statusline(""), None);
        assert_eq!(parse_statusline("{}"), None);
        assert_eq!(parse_statusline(r#"{"session_id":""}"#), None);
        assert_eq!(parse_statusline(r#"{"session_id":7}"#), None);
    }

    #[test]
    fn only_one_window_present_is_fine() {
        let s = parse_statusline(r#"{"session_id":"a","rate_limits":{"five_hour":{"used_percentage":12,"resets_at":100}}}"#).unwrap();
        assert_eq!(s.five_hour, Some(Window { used_pct: 12.0, resets_at: 100 }));
        assert_eq!(s.seven_day, None);
    }

    #[test]
    fn a_window_missing_a_field_is_dropped_whole() {
        let s = parse_statusline(r#"{"session_id":"a","rate_limits":{"five_hour":{"used_percentage":12}}}"#).unwrap();
        assert_eq!(s.five_hour, None, "half a window is no window");
    }

    #[test]
    fn float_percentages_and_reset_times_are_accepted() {
        let s = parse_statusline(r#"{"session_id":"a","rate_limits":{"seven_day":{"used_percentage":42.5,"resets_at":1796878800.0}}}"#).unwrap();
        assert_eq!(s.seven_day, Some(Window { used_pct: 42.5, resets_at: 1796878800 }));
    }

    #[test]
    fn context_percentage_falls_back_to_the_token_counts() {
        let v: Value = serde_json::from_str(
            r#"{"context_window":{"used_percentage":null,"context_window_size":200000,
                "current_usage":{"input_tokens":1000,"cache_creation_input_tokens":4000,"cache_read_input_tokens":5000}}}"#,
        )
        .unwrap();
        let (pct, tokens) = context_of(&v);
        assert_eq!(tokens, Some(10000));
        assert_eq!(pct, Some(5.0));
    }

    #[test]
    fn context_with_neither_percentage_nor_usage_is_none() {
        let v: Value = serde_json::from_str(r#"{"context_window":{"used_percentage":null,"current_usage":null}}"#).unwrap();
        assert_eq!(context_of(&v), (None, None));
        let v: Value = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(context_of(&v), (None, None));
    }

    #[test]
    fn model_falls_back_to_the_id() {
        let s = parse_statusline(r#"{"session_id":"a","model":{"id":"claude-x"}}"#).unwrap();
        assert_eq!(s.model.as_deref(), Some("claude-x"));
    }

    #[test]
    fn the_line_sent_to_makit_round_trips_and_is_a_single_line() {
        let s = parse_statusline(AFTER).unwrap();
        let line = s.to_line(1234);
        assert!(!line.contains('\n'), "hook.sock reads exactly one line");
        let back = Snapshot::from_line(&line).expect("round trip");
        assert_eq!(back, Snapshot { at_ms: 1234, ..s });
    }

    #[test]
    fn absent_fields_are_left_out_of_the_line() {
        let s = parse_statusline(START).unwrap();
        let line = s.to_line(1);
        assert!(!line.contains("five_hour"), "{line}");
        assert!(!line.contains("ctx_pct"), "{line}");
    }

    #[test]
    fn a_hook_payload_is_not_mistaken_for_a_statusline_message() {
        assert_eq!(Snapshot::from_line(r#"{"hook_event_name":"Stop","session_id":"a"}"#), None);
        assert_eq!(Snapshot::from_line("garbage"), None);
    }

    #[test]
    fn fixtures_carry_no_personal_paths() {
        for f in [START, AFTER] {
            // Only the placeholder user `/Users/me/` may appear.
            assert!(f.match_indices("/Users/").all(|(i, _)| f[i + 7..].starts_with("me/")), "fixture must be sanitized");
        }
    }
}
