//! The data shapes of notifications (pure data, #215 section 2 "four kinds of notifications").

use crate::ts;
use serde::{Deserialize, Serialize};

/// Notifications come in four kinds (#215). "No activity for a long time" is folded into `NeedsInput`
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Waiting for approval (Notification + permission_prompt; status file waiting + waitingFor≠user)
    NeedsPermission,
    /// Waiting for an answer (Notification + idle_prompt etc.; status file waiting + waitingFor=user)
    NeedsInput,
    /// Completed (Stop with no background tasks; status file busy -> idle)
    TurnComplete,
    /// Error (StopFailure / events carrying an error)
    Error,
}

impl Kind {
    /// The name used in notification center rows and banner titles. The first two are word-for-word the same as the Tauri version (checklist G)
    pub fn label(self) -> String {
        match self {
            Kind::NeedsPermission => ts!("status.waiting_approval"),
            Kind::NeedsInput => ts!("status.waiting_user"),
            Kind::TurnComplete => ts!("notify.kind.completed"),
            Kind::Error => ts!("notify.kind.error"),
        }
    }

    /// Needs the user to act (approval / answer): only these two kinds ring, and they are withdrawn when the session leaves the wait
    pub fn needs_action(self) -> bool {
        matches!(self, Kind::NeedsPermission | Kind::NeedsInput)
    }
}

/// One thing a source (hook / status file) says about a session
#[derive(Clone, Debug, PartialEq)]
pub enum Signal {
    /// Produce a notification. `message` is Claude's original words (may be empty; always empty on the status-file path)
    Notify { kind: Kind, message: String },
    /// Left the wait (approved / answered in the terminal): mark the "needs action" entry read and withdraw its banner; completed / error are left alone
    Resolved,
    /// The user sent another message / the session ended: mark all of this session's notifications read and withdraw
    Clear,
}
