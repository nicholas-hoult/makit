//! makit's own status line (#340). Used when the user has no status line command of their own, when that command is the
//! helper itself, or when forwarding to it failed and there is no cached output.
//!
//! Claude Code reserves a row for the status line as soon as a command is configured, even when the command prints nothing
//! (checked on a real session), so printing nothing would only waste that row. Plain text on purpose: the configurable,
//! coloured version comes with the status bar settings (#340, phase 2).

use crate::snapshot::{Snapshot, Window};

fn live(w: &Option<Window>, now_secs: i64) -> Option<&Window> {
    w.as_ref().filter(|w| w.resets_at > now_secs)
}

/// One line, fields separated by ` · `, omitting anything that is not known. A usage window past its reset time is
/// omitted too (Claude Code stops sending it, and a cached value must not outlive its window).
pub fn default_line(s: &Snapshot, now_secs: i64) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(m) = &s.model {
        parts.push(m.clone());
    }
    if let Some(p) = s.ctx_pct {
        parts.push(format!("ctx {}%", p.round() as i64));
    }
    if let Some(c) = s.cost_usd {
        parts.push(format!("${c:.2}估"));
    }
    if let Some(w) = live(&s.five_hour, now_secs) {
        parts.push(format!("5h {}%", w.used_pct.round() as i64));
    }
    if let Some(w) = live(&s.seven_day, now_secs) {
        parts.push(format!("周 {}%", w.used_pct.round() as i64));
    }
    if parts.is_empty() {
        "makit".to_string()
    } else {
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::parse_statusline;

    const AFTER: &str = include_str!("../tests/fixtures/sample-2-after-first-response.json");
    const START: &str = include_str!("../tests/fixtures/sample-1-session-start.json");

    #[test]
    fn a_full_snapshot_shows_model_context_cost_and_both_windows() {
        let s = parse_statusline(AFTER).unwrap();
        let line = default_line(&s, 1_796_400_000);
        assert!(line.starts_with("Opus 5.5 · ctx 6% · $0.2"), "{line}");
        assert!(line.contains("5h 35%") && line.contains("周 43%"), "{line}");
        assert!(!line.contains('\n'));
    }

    #[test]
    fn nothing_is_invented_for_missing_data() {
        let s = parse_statusline(START).unwrap();
        let line = default_line(&s, 1_796_400_000);
        assert!(!line.contains("ctx"), "null context must not print as 0%: {line}");
        assert!(!line.contains("5h") && !line.contains("周"), "no usage before the first response: {line}");
        assert!(line.starts_with("Opus 5.5"), "{line}");
    }

    #[test]
    fn a_window_past_its_reset_time_is_left_out() {
        let s = parse_statusline(AFTER).unwrap();
        // after five_hour resets (1796422200) but before seven_day (1796878800)
        let line = default_line(&s, 1_796_422_201);
        assert!(!line.contains("5h"), "{line}");
        assert!(line.contains("周 43%"), "{line}");
    }

    #[test]
    fn an_empty_snapshot_still_prints_something() {
        let s = Snapshot { session_id: "a".into(), ..Default::default() };
        assert_eq!(default_line(&s, 0), "makit");
    }
}
