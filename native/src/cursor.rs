//! Hiding the system pointer while a drawn pointer replaces it (#349).
//!
//! The split resize handle is drawn by the app (two arrows around a grip). With the system's own resize cursor on top of it you
//! would see two pointers stacked, so while the pointer is over the handle the system one is hidden. `NSCursor` hide / unhide
//! are counted calls, so this keeps its own flag and only ever calls each once per change: an unbalanced hide would leave the
//! pointer invisible for the whole session, which is why callers also clear it whenever the handle goes away or the window
//! loses focus. GPUI has no "no cursor" style, hence the direct call. Not done in tests, which must never touch the real pointer.

use std::sync::atomic::{AtomicBool, Ordering};

static HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn is_hidden() -> bool {
    HIDDEN.load(Ordering::SeqCst)
}

/// Hide (`true`) or show (`false`) the system pointer. Idempotent.
pub fn set_hidden(hide: bool) {
    if HIDDEN.swap(hide, Ordering::SeqCst) == hide {
        return;
    }
    #[cfg(all(target_os = "macos", not(test)))]
    {
        use objc2::{class, msg_send};
        let cls = class!(NSCursor);
        // SAFETY: `+[NSCursor hide]` / `+[NSCursor unhide]` take no arguments and return nothing; the calls are balanced by the flag above.
        unsafe {
            if hide {
                let _: () = msg_send![cls, hide];
            } else {
                let _: () = msg_send![cls, unhide];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why test: hide and unhide must stay balanced. Calling hide twice for one hover would need two unhides, and the user would be left
    /// without a pointer until they restart the app.
    #[test]
    fn the_flag_makes_hide_and_unhide_idempotent() {
        set_hidden(false);
        assert!(!is_hidden());
        set_hidden(true);
        set_hidden(true);
        assert!(is_hidden());
        set_hidden(false);
        set_hidden(false);
        assert!(!is_hidden(), "one unhide is enough after any number of hides");
    }
}
