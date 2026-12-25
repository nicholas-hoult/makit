//! Notifications (package E, #215 plan): hook server, dedup of the two sources, on-screen check, system notifications, Dock badge, the ⌘I notification center, the bell, the window flash.
//!
//! | File | Contents |
//! |---|---|
//! | `model` | The four notification kinds `Kind`, the signal `Signal` (pure data) |
//! | `classify` | hook event / status-file change -> signal; the two-source primary/secondary `Arbiter` (pure functions + tests) |
//! | `deliver` | Delivery decision + on-screen check (pure functions + tests) |
//! | `book` | Notification record reducer: one per session, mark read, withdraw, unread count, no re-send on restore (pure logic + tests) |
//! | `center` | The `Notifier` entity: wires the above together, starts the hook server, owns the drawer state |
//! | `system` | UNUserNotificationCenter (banner / click / withdraw / authorization) + Dock badge |
//! | `ui` | Drawer, bell, window flash |
//! | `selftest` | `MAKIT_NATIVE_SELFTEST=notify` unattended self-test |
//!
//! ## hook ownership (decided 2026-09-27)
//!
//! When the Tauri version and the GPUI version are open together, **whichever starts later gets the hook**, same as the current behavior: `makit_core::hook::start`
//! removes the old socket before binding `~/.claude/makit/hook.sock`. The earlier starter stays attached to the unlinked old socket,
//! gets no error but never receives hooks again, and falls back to the status file (waits still notify). See `center::start_hook_server`.
//! Test instances use a fake HOME (the socket is in the fake directory, no stealing), or set `MAKIT_NATIVE_NO_HOOK=1` to skip starting it.
//!
//! ## Interfaces for other packages
//!
//! - C workspace: `.child(crate::notify::bell(cx))` in the title bar; subscribe to `NotifyEvent::FlashPane` to flash the landing marker on that pane
//! - B sidebar: subscribe to `NotifyEvent::RevealSession` to locate it in the sidebar (locate only, do not open)
//! - A terminal: when the user types in a session's terminal, `Notifier::global(cx).update(cx, |n, cx| n.mark_session_read(sid, cx))`
//! - D settings: `n.read(cx).permission` (`Permission::label()`), `request_permission()`, `refresh_permission()`,
//!   `send_test(cx)`; the switches are in `prefs.notify` (system / approval / user / completed / sound)

pub mod book;
pub mod center;
pub mod classify;
pub mod deliver;
pub mod model;
#[cfg(unix)]
pub mod selftest;
pub mod system;
pub mod ui;

use gpui::{App, WindowHandle};

pub use center::{Notifier, NotifyEvent};
pub use system::Permission;
pub use ui::{bell, layer};

/// Call after opening the window: tracks window focus (needed by the on-screen check; when the window returns to front, marks the session in front of the user as read)
pub fn attach_window(handle: WindowHandle<crate::app::Root>, cx: &mut App) {
    let Some(n) = Notifier::try_global(cx) else { return };
    let _ = handle.update(cx, |_, window, cx| {
        let n2 = n.clone();
        cx.observe_window_activation(window, move |_, window, cx| {
            let active = window.is_window_active();
            n2.update(cx, |x, cx| x.set_window_active(active, cx));
        })
        .detach();
        let active = window.is_window_active();
        n.update(cx, |x, cx| x.set_window_active(active, cx));
    });
}
