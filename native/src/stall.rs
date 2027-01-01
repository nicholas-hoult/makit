//! Main-thread stall log (#376): when the UI thread is held long enough to be felt, record what it was busy with.
//!
//! perf.log already shows that output often waits over 100 ms to reach the screen (`terminal-burst.max_latency_ms`), but not
//! what the main thread was doing meanwhile, so any fix would be a guess. Two pieces:
//! - a watchdog on the main thread wakes every `TICK`; how late it wakes is how long the thread was held;
//! - `section("name")` guards at the entry of suspected work add (name, ms) to a per-thread list when they end.
//! A late wake writes one `frame-stall` record naming the sections that took the time since the previous wake.
//!
//! Why test it separately: the record is only useful if it names the right culprit. Getting the sum / ordering / clearing wrong
//! shows up as a log that blames the wrong view, and we would go and optimise the wrong code.

use std::cell::RefCell;
use std::time::{Duration, Instant};

/// How often the watchdog wakes. 16 ms would wake an idle makit 60 times a second for nothing; the stalls worth finding are
/// over 50 ms, which a 250 ms tick still measures exactly (the lateness is measured, not sampled)
pub const TICK: Duration = Duration::from_millis(250);
/// Lateness from which a wake counts as a stall: three frames at 60 Hz, the point where a pause is plainly visible
pub const STALL_MS: f64 = 50.0;
/// Sections shorter than this are not kept: they cannot explain a 50 ms stall and would only crowd the list
const MIN_SECTION_MS: f64 = 2.0;
/// Sections named in one record
const TOP: usize = 5;
/// A wake this late is the machine having slept (lid closed) or the app being napped, not makit being busy: not recorded
pub const SLEEP_MS: f64 = 10_000.0;

thread_local! {
    static SECTIONS: RefCell<Vec<(&'static str, f64)>> = const { RefCell::new(Vec::new()) };
}

/// Times one piece of main-thread work until it is dropped
pub struct Section {
    name: &'static str,
    start: Instant,
}

pub fn section(name: &'static str) -> Section {
    Section { name, start: Instant::now() }
}

impl Drop for Section {
    fn drop(&mut self) {
        let ms = self.start.elapsed().as_secs_f64() * 1000.0;
        if ms >= MIN_SECTION_MS {
            SECTIONS.with(|s| s.borrow_mut().push((self.name, ms)));
        }
    }
}

/// Takes (and clears) the sections recorded on this thread since the last call
pub fn take_sections() -> Vec<(&'static str, f64)> {
    SECTIONS.with(|s| std::mem::take(&mut *s.borrow_mut()))
}

/// The record for one wake, or None when it was not late enough to matter. `top` = per name: [name, total ms, count], largest first
pub fn stall_record(late_ms: f64, sections: &[(&'static str, f64)]) -> Option<serde_json::Value> {
    if !(STALL_MS..SLEEP_MS).contains(&late_ms) {
        return None;
    }
    let mut by_name: Vec<(&'static str, f64, u32)> = Vec::new();
    for &(name, ms) in sections {
        match by_name.iter_mut().find(|(n, _, _)| *n == name) {
            Some(e) => {
                e.1 += ms;
                e.2 += 1;
            }
            None => by_name.push((name, ms, 1)),
        }
    }
    // What the named sections add up to; the rest of `late_ms` went to GPUI's own layout / paint or to work not yet named
    let named: f64 = by_name.iter().map(|e| e.1).sum();
    by_name.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    by_name.truncate(TOP);
    let top: Vec<serde_json::Value> = by_name.iter().map(|(n, ms, c)| serde_json::json!([n, (ms * 10.0).round() / 10.0, c])).collect();
    Some(serde_json::json!({ "kind": "frame-stall", "app": "gpui", "late_ms": late_ms.round(), "named_ms": named.round(), "top": top }))
}

/// Starts the watchdog. A foreground task: it resumes on the main thread, so how late it resumes is how long that thread was held,
/// and it reads the sections that thread recorded
pub fn start(cx: &mut gpui::App) {
    cx.spawn(async move |cx| loop {
        let t0 = Instant::now();
        cx.background_executor().timer(TICK).await;
        let late_ms = (t0.elapsed().as_secs_f64() - TICK.as_secs_f64()) * 1000.0;
        let sections = take_sections();
        if let Some(v) = stall_record(late_ms, &sections) {
            crate::perf::record(v);
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_delay_is_not_a_stall() {
        assert!(stall_record(49.0, &[("sidebar-render", 40.0)]).is_none());
        assert!(stall_record(50.0, &[]).is_some(), "at the threshold it counts, even with nothing named");
        assert!(stall_record(12_000.0, &[]).is_none(), "a 12 s gap is the Mac sleeping, not makit stalling");
    }

    #[test]
    fn sections_are_summed_by_name_largest_first() {
        let secs = [("terminal-render", 10.0), ("sidebar-render", 30.0), ("terminal-render", 25.0), ("merge-running", 4.0)];
        let v = stall_record(120.0, &secs).unwrap();
        assert_eq!(v["kind"], "frame-stall");
        assert_eq!(v["late_ms"], 120.0);
        assert_eq!(v["named_ms"], 69.0, "what the named sections account for; the other 51 ms went unnamed");
        assert_eq!(v["top"][0], serde_json::json!(["terminal-render", 35.0, 2]), "two terminal renders add up and lead");
        assert_eq!(v["top"][1], serde_json::json!(["sidebar-render", 30.0, 1]));
        assert_eq!(v["top"][2], serde_json::json!(["merge-running", 4.0, 1]));
    }

    #[test]
    fn only_the_top_five_are_kept() {
        let secs = [("a", 1.0), ("b", 2.0), ("c", 3.0), ("d", 4.0), ("e", 5.0), ("f", 6.0)];
        let v = stall_record(80.0, &secs).unwrap();
        let names: Vec<&str> = v["top"].as_array().unwrap().iter().map(|e| e[0].as_str().unwrap()).collect();
        assert_eq!(names, vec!["f", "e", "d", "c", "b"]);
    }

    #[test]
    fn taking_the_sections_clears_them_and_tiny_ones_are_dropped() {
        let _ = take_sections();
        {
            let _s = section("quick");
        }
        SECTIONS.with(|s| s.borrow_mut().push(("slow", 12.0)));
        let got = take_sections();
        assert_eq!(got, vec![("slow", 12.0)], "a section under 2 ms is not kept");
        assert!(take_sections().is_empty(), "the next wake starts from an empty list");
    }
}
