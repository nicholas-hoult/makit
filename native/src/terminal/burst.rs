//! Frame statistics for one stretch of terminal output (#354). One `terminal-burst` record is written to perf.log when the stretch ends.
//!
//! Why `max_latency_ms` exists next to `max_frame_ms`: `max_frame_ms` is the gap between two painted frames, and while Claude Code streams
//! it repaints its spinner / text at about 10 Hz, so that gap mostly measures how often the program wrote, not how slow makit is
//! (measured on 72 visible bursts: frames / wakeups = 1.14 at the median, wakeups 10.5 per second). What makit controls is the time from
//! "output arrived" to "frame painted". If this is wrong, perf.log makes a healthy renderer look like 12 fps / 330 ms frames.

use std::time::{Duration, Instant};

/// A pause longer than this ends the burst
pub const BURST_GAP: Duration = Duration::from_millis(500);
/// Frames painted this soon after the last output count as streaming frames (later ones are cursor blink / settle repaints)
const STREAMING_WINDOW: Duration = Duration::from_millis(200);

pub struct Burst {
    pub started: Instant,
    pub last_wakeup: Instant,
    pub frames: u32,
    last_frame: Option<Instant>,
    pub max_frame_ms: f64,
    pub wakeups: u32,
    /// Arrival of the oldest output that has not been painted yet
    unpainted_since: Option<Instant>,
    pub max_latency_ms: f64,
}

impl Burst {
    pub fn new(now: Instant) -> Self {
        Self { started: now, last_wakeup: now, frames: 0, last_frame: None, max_frame_ms: 0.0, wakeups: 1, unpainted_since: Some(now), max_latency_ms: 0.0 }
    }

    /// Does an output at `now` still belong to this burst?
    pub fn continues_at(&self, now: Instant) -> bool {
        now.duration_since(self.last_wakeup) < BURST_GAP
    }

    pub fn wakeup(&mut self, now: Instant) {
        self.last_wakeup = now;
        self.wakeups += 1;
        self.unpainted_since.get_or_insert(now);
    }

    pub fn painted(&mut self, now: Instant) {
        if let Some(w) = self.unpainted_since.take() {
            let ms = now.saturating_duration_since(w).as_secs_f64() * 1000.0;
            if ms > self.max_latency_ms {
                self.max_latency_ms = ms;
            }
        }
        if let Some(last) = self.last_frame {
            let dt = now.saturating_duration_since(last).as_secs_f64() * 1000.0;
            if now.saturating_duration_since(self.last_wakeup) < STREAMING_WINDOW && dt > self.max_frame_ms {
                self.max_frame_ms = dt;
            }
        }
        self.last_frame = Some(now);
        self.frames += 1;
    }

    pub fn span_ms(&self) -> f64 {
        self.last_wakeup.duration_since(self.started).as_secs_f64() * 1000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    /// Output every 300 ms, each painted 30 ms after it arrives: the program is slow to write, makit is fast.
    /// The frame gap says 300 ms, the latency must say 30 ms.
    #[test]
    fn slow_writer_and_fast_renderer_shows_small_latency() {
        let t = Instant::now();
        let mut b = Burst::new(at(t, 0));
        b.painted(at(t, 30));
        b.wakeup(at(t, 300));
        b.painted(at(t, 330));
        assert_eq!(b.max_frame_ms.round(), 300.0);
        assert_eq!(b.max_latency_ms.round(), 30.0);
    }

    /// Several outputs arrive before one paint: the wait is counted from the oldest unpainted output
    #[test]
    fn latency_counts_from_the_oldest_unpainted_output() {
        let t = Instant::now();
        let mut b = Burst::new(at(t, 0));
        b.wakeup(at(t, 40));
        b.wakeup(at(t, 80));
        b.painted(at(t, 130));
        assert_eq!(b.max_latency_ms.round(), 130.0);
        assert_eq!(b.frames, 1);
        assert_eq!(b.wakeups, 3);
    }

    /// A repaint with nothing new on screen (cursor blink) is not output latency
    #[test]
    fn paint_without_new_output_leaves_latency_alone() {
        let t = Instant::now();
        let mut b = Burst::new(at(t, 0));
        b.painted(at(t, 20));
        b.painted(at(t, 620));
        assert_eq!(b.max_latency_ms.round(), 20.0);
        assert_eq!(b.max_frame_ms, 0.0, "620 ms after the last output is not a streaming frame");
        assert_eq!(b.frames, 2);
    }

    #[test]
    fn latency_keeps_the_worst_one() {
        let t = Instant::now();
        let mut b = Burst::new(at(t, 0));
        b.painted(at(t, 90));
        b.wakeup(at(t, 100));
        b.painted(at(t, 120));
        assert_eq!(b.max_latency_ms.round(), 90.0);
    }

    #[test]
    fn a_pause_of_500ms_ends_the_burst() {
        let t = Instant::now();
        let b = Burst::new(at(t, 0));
        assert!(b.continues_at(at(t, 499)));
        assert!(!b.continues_at(at(t, 500)));
        assert_eq!(b.span_ms(), 0.0);
    }
}
