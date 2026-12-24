//! Performance instrumentation (#221): writes the same `~/.claude/makit/perf.log` as the Tauri version (reusing `makit_core::perf`),
//! with an extra `"app": "gpui"` field to tell them apart. The startup timeline takes process start (the time the kernel recorded) as 0,
//! the same yardstick as the Tauri version's `startup` record.

use std::sync::Mutex;

/// Writes one perf.log entry, always adding `build` (debug / release): debug frame times are an order of magnitude above release,
/// and if the two can't be told apart in one log there is no way to judge whether "laggy" is a code problem or just no optimization
pub fn record(mut v: serde_json::Value) {
    if let Some(o) = v.as_object_mut() {
        o.entry("build").or_insert(serde_json::json!(if cfg!(debug_assertions) { "debug" } else { "release" }));
    }
    makit_core::perf::record(v);
}
use makit_core::perf::{now_epoch_ms, process_start_epoch_ms};

static MARKS: Mutex<Vec<(String, f64)>> = Mutex::new(Vec::new());

pub fn mark(stage: &str) {
    process_start_epoch_ms();
    if let Ok(mut m) = MARKS.lock() {
        m.push((stage.to_string(), now_epoch_ms()));
    }
    if std::env::var_os("MAKIT_TIMING").is_some() {
        log::info!(target: "startup", "{stage} {:.0}ms", now_epoch_ms() - process_start_epoch_ms());
    }
}

/// Called after the sidebar is first drawn with data: writes one startup record
pub fn report_startup(sessions: usize) {
    let start = process_start_epoch_ms();
    let marks = MARKS.lock().map(|m| m.clone()).unwrap_or_default();
    let stages: Vec<serde_json::Value> = marks
        .iter()
        .map(|(k, t)| serde_json::json!([k, (t - start).round()]))
        .collect();
    let ms = marks.last().map(|(_, t)| (t - start).round()).unwrap_or(0.0);
    record(serde_json::json!({
        "kind": "startup",
        "app": "gpui",
        "ms": ms,
        "sessions": sessions,
        "stages": stages,
    }));
}
