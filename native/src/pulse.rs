//! Shared clock for pulse (breathing) animations.
//!
//! Why not GPUI's `with_animation(.. .repeat())`: an endless animation requests the next frame every frame, so the window
//! redraws at the display refresh rate (60Hz) nonstop, and each frame resubmits the whole window (all terminal glyphs included). Measured (Intel Mac, release, window visible):
//! a sidebar with just 1 busy session took **26% CPU** (0.5% with no busy session), and it also pushed up WindowServer, making the whole machine stutter.
//!
//! Instead this does "value from time + low-rate refresh":
//! - Value: `opacity(now_ms, period_ms, min)`, a smoothed triangle wave, with time quantized to `STEP_MS` (5 steps per second, still reads as breathing)
//! - Refresh: a pulse dot calls `want_ticks()` while rendering to declare "I'm on screen"; a global timer checks every `STEP_MS` and refreshes windows only if someone declared.
//!   When no pulse dot is visible it does **nothing**, and CPU drops to zero.
//!
//! Why test this separately: a wrong value shows up as "breathing frozen / harsh flashing"; a wrong clock shows up as "CPU is up again".

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::App;

/// Refresh interval / value quantization step (ms). 200ms = 5 redraws per second, about 1/12 of the old 60Hz
pub const STEP_MS: u64 = 200;

static WANT: AtomicBool = AtomicBool::new(false);
static EPOCH: OnceLock<Instant> = OnceLock::new();

/// Monotonic milliseconds within the process (time base for the pulse phase)
pub fn now_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Opacity: between 1.0 and `min`, one round trip per `period_ms` (0 → 1.0, half period → `min`).
/// Time is quantized to `STEP_MS` first, so repeated calls within one step return the same value
pub fn opacity(now_ms: u64, period_ms: u64, min: f32) -> f32 {
    let t = now_ms / STEP_MS * STEP_MS; // quantize to the step
    let phase = (t % period_ms.max(1)) as f32 / period_ms.max(1) as f32; // 0..1
    let tri = if phase < 0.5 { phase * 2.0 } else { (1.0 - phase) * 2.0 }; // triangle wave 0→1→0
    let eased = tri * tri * (3.0 - 2.0 * tri); // smoothstep: slow at the ends, fast in the middle (close to CSS ease-in-out)
    1.0 - (1.0 - min) * eased
}

/// Called by a pulse dot while rendering: declares "I'm on screen now and need the next refresh"
pub fn want_ticks() {
    WANT.store(true, Ordering::Relaxed);
}

/// Called by the timer once per step: whether anyone declared a need to refresh since the last step (cleared on read)
pub fn take_want() -> bool {
    WANT.swap(false, Ordering::Relaxed)
}

/// Whether to redraw this step: a pulse dot asked for a refresh **and** the window is in the foreground (#343).
/// When the window is not in the foreground (the user works in another app, makit only peeks out or is covered) breathing stops and dots stay solid --
/// otherwise the whole window (all terminals included) is recomputed 5 times a second; measured makit idling at about 22% CPU, slowing builds machine-wide.
/// Coming back to the foreground redraws the window anyway; pulse dots declare again in that render and breathing resumes naturally.
pub fn should_repaint(wanted: bool, window_active: bool) -> bool {
    wanted && window_active
}

/// Start the global pulse clock (call once at app startup)
pub fn start(cx: &mut App) {
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(Duration::from_millis(STEP_MS)).await;
        // Read and clear this step's declaration whether or not we redraw
        let wanted = take_want();
        let _ = cx.update(|cx| {
            let active = wanted && cx.windows().into_iter().any(|w| w.update(cx, |_, window, _| window.is_window_active()).unwrap_or(false));
            if should_repaint(wanted, active) {
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opacity_swings_between_one_and_min_over_one_period() {
        assert_eq!(opacity(0, 2000, 0.4), 1.0, "周期起点不透明");
        let mid = opacity(1000, 2000, 0.4);
        assert!((mid - 0.4).abs() < 1e-4, "半周期最淡：{mid}");
        assert!((opacity(2000, 2000, 0.4) - 1.0).abs() < 1e-4, "走完一周期回到起点");
        for t in (0..4000).step_by(50) {
            let o = opacity(t, 2000, 0.4);
            assert!((0.4 - 1e-4..=1.0 + 1e-4).contains(&o), "t={t} 超出范围：{o}");
        }
    }

    /// Why test (#343): get this backwards and either a backgrounded window still redraws 5 times a second (22% CPU idle), or breathing freezes in the foreground
    #[test]
    fn the_pulse_repaints_only_for_a_visible_pulse_in_the_active_window() {
        assert!(should_repaint(true, true));
        assert!(!should_repaint(true, false), "窗口不在前台：不重绘");
        assert!(!should_repaint(false, true), "没有脉冲点在屏上：不重绘");
        assert!(!should_repaint(false, false));
    }

    #[test]
    fn values_are_stepped_not_continuous() {
        // Constant within one step (STEP_MS) -- otherwise the value still jitters after the redraw rate drops, which defeats the point
        assert_eq!(opacity(400, 2000, 0.4), opacity(400 + STEP_MS - 1, 2000, 0.4));
        assert_ne!(opacity(400, 2000, 0.4), opacity(400 + STEP_MS, 2000, 0.4), "换一档就变");
    }

    #[test]
    fn breathing_is_symmetric_around_half_period() {
        for k in 1..5u64 {
            let (a, b) = (opacity(k * STEP_MS, 2000, 0.3), opacity(2000 - k * STEP_MS, 2000, 0.3));
            assert!((a - b).abs() < 1e-4, "档 {k}：前半周期 {a} 和后半周期 {b} 应对称");
        }
    }

    #[test]
    fn shorter_periods_still_work() {
        // Tab dot with a 1.2s period: the 600ms half period lands exactly on a step
        assert!((opacity(600, 1200, 0.3) - 0.3).abs() < 1e-4);
    }

    #[test]
    fn nobody_wanting_ticks_means_no_refresh() {
        // Global flag; tests would interfere with each other, so check it in order within one test
        let _ = take_want();
        assert!(!take_want(), "没人声明：不刷新");
        want_ticks();
        assert!(take_want(), "有人声明：刷新一次");
        assert!(!take_want(), "读完清零：不声明就不再刷新");
    }
}
