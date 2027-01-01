//! The 「正在启动…」 (starting…) hint of a terminal that has not printed anything yet.
//!
//! perf.log's `terminal-open` records show the wait is the shell and the tool starting, not makit drawing: 0.65–2.4 s to the first
//! output for a resumed session, 3.3–3.7 s for a new one, then 20–50 ms to paint it. Meanwhile the pane was a blank rectangle, which
//! reads as "stuck". A quiet line in the middle says something is happening. It waits `DELAY` first, so a shell that answers quickly
//! never flashes it, and it goes away with the first byte of output (or when the start is blocked / the process has already ended,
//! both of which show their own message).
//!
//! Why test it separately: each condition wrong is visible in the UI, as a hint stuck over a live shell or flashing on every tab open.

use std::time::Duration;

/// How long a terminal may stay silent before the hint shows
pub const DELAY: Duration = Duration::from_millis(400);

pub fn visible(since_created: Duration, has_output: bool, blocked: bool, exited: bool) -> bool {
    since_created >= DELAY && !has_output && !blocked && !exited
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATE: Duration = Duration::from_millis(900);

    #[test]
    fn a_quick_shell_never_shows_it() {
        assert!(!visible(Duration::from_millis(150), false, false, false), "within the delay: nothing, so it cannot flash");
    }

    #[test]
    fn a_silent_terminal_shows_it_after_the_delay() {
        assert!(visible(DELAY, false, false, false), "from the delay on");
        assert!(visible(LATE, false, false, false));
    }

    #[test]
    fn the_first_output_or_a_blocked_or_ended_start_hides_it() {
        assert!(!visible(LATE, true, false, false), "output arrived: the terminal speaks for itself");
        assert!(!visible(LATE, false, true, false), "a blocked start shows its own message");
        assert!(!visible(LATE, false, false, true), "an ended process shows its own message");
    }
}
