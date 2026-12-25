//! Types shared by every platform's system-notification backend (#215, #184).

use crate::ts;

/// System notification authorization status (read by the settings panel, package D)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// Not queried yet
    Unknown,
    /// Never asked (the prompt appears the first time a banner is to be sent)
    NotDetermined,
    /// The user refused, or the build is unsigned / not in the Applications folder (#215 phase 0: in both cases the system refuses outright, no prompt)
    Denied,
    Granted,
    /// No app identity (bare binary / cargo run): the native notification framework is unusable, only the notification center is recorded
    Unavailable,
}

impl Permission {
    pub fn label(self) -> String {
        match self {
            Permission::Unknown => ts!("notify.permission.unknown"),
            Permission::NotDetermined => ts!("notify.permission.not_determined"),
            Permission::Denied => ts!("notify.permission.denied"),
            Permission::Granted => ts!("notify.permission.granted"),
            Permission::Unavailable => ts!("notify.permission.unavailable"),
        }
    }
}

/// System callback → Notifier
#[derive(Clone, Debug, PartialEq)]
pub enum SysEvent {
    /// A banner was clicked (session id)
    Clicked(String),
    Permission(Permission),
}
