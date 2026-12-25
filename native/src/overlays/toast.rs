//! Toast durations (UI checklist section N, following the setTimeout values scattered through App.tsx). In milliseconds.

/// Copy succeeded ("Copied / Path copied / Command copied")
pub const COPY_OK: u64 = 1400;
/// Copy failed
pub const COPY_FAIL: u64 = 2000;
/// Session located
pub const REVEALED: u64 = 1500;
/// Launch directory recovered (shows the detail)
pub const RECOVERED: u64 = 4000;
/// After recovery the panel has to be closed and reopened
pub const RECOVER_REOPEN: u64 = 5000;
/// Archive failed
pub const ARCHIVE_FAIL: u64 = 2000;
/// Reveal in Finder failed (the Tauri version swallowed this silently; here we show one line, same duration as other failures)
pub const REVEAL_FAIL: u64 = 2000;
/// batch archive / unarchive done (#294): long enough to read the count and the pinned-skipped note
pub const BATCH_ARCHIVED: u64 = 3000;
/// The local session interface wrote into a terminal (#299): tells the user this input came from an external program
pub const REMOTE_INPUT: u64 = 2000;
/// Hit the session resource cap, can't open (#D-2090): a bit longer than ordinary toasts so the user has time to read the reason
pub const CAPACITY_BLOCKED: u64 = 3000;
/// A link clicked in the terminal could not be opened (the path is gone, ...): the error text carries the path, so it stays a little longer (#348)
pub const OPEN_LINK_FAIL: u64 = 3000;
