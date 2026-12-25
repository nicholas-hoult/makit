//! System layer: the native macOS notification framework `UNUserNotificationCenter` (#215 section 5) + the Dock badge.
//!
//! - Notification identifier = session id → a new banner for the same session replaces the old one; threadIdentifier = session id → stacked per session in the system notification center
//! - Clicking a banner: delegate `didReceiveNotificationResponse` → `SysEvent::Clicked(session id)` → jump to that tab and mark it read
//! - Foreground: delegate `willPresentNotification` still shows the banner (whether to send at all was already decided by the delivery logic)
//! - Withdrawing: `removeDeliveredNotificationsWithIdentifiers`
//! - "Done" uses the passive interruption level (doesn't light the screen, doesn't break Focus mode); sound is only on banners that need action
//!
//! **Without an app identity this framework is never touched**: `UNUserNotificationCenter.currentNotificationCenter` throws an ObjC exception in a process
//! with no bundle id, which takes the process down. `cargo run` / a bare binary is exactly that case — then only the notification center + Dock badge are recorded,
//! and one log line explains it at startup. Measured in phase 0 (#215 TRD): authorization is only granted when the app is ad-hoc signed and placed in the Applications folder;
//! otherwise the authorization status is Denied, and the settings panel hints accordingly.
//!
//! There is no fallback to notify_rust: on macOS it sends under another app's identity (Finder by default), so clicks do nothing, banners can't be withdrawn,
//! and it disagrees with the notification center — worse than not sending (that is where #215 problem 8 came from).
//!
//! Callbacks arrive on arbitrary system threads; they are all pushed into a channel and consumed by `Notifier` on the main thread.

use super::{Permission, SysEvent};
use std::sync::OnceLock;

use block2::RcBlock;
use futures::channel::mpsc::UnboundedSender;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{class, define_class, msg_send, AnyThread};
use objc2_foundation::{NSArray, NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification, UNNotificationInterruptionLevel,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse, UNNotificationSettings, UNNotificationSound,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

static EVENTS: OnceLock<UnboundedSender<SysEvent>> = OnceLock::new();

fn emit(ev: SysEvent) {
    if let Some(tx) = EVENTS.get() {
        let _ = tx.unbounded_send(ev);
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "MakitNotificationDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            // Show in the foreground too: whether to send was already decided by the delivery logic (a session being watched never gets here). Sound only plays when the content carries one
            completion.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, completion: &block2::DynBlock<dyn Fn()>) {
            let id = response.notification().request().identifier().to_string();
            emit(SysEvent::Clicked(id));
            completion.call(());
        }
    }
);

impl Delegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

/// Whether the process has an app identity (bundle id). Without one, don't touch UNUserNotificationCenter
pub fn bundle_id() -> Option<String> {
    NSBundle::mainBundle().bundleIdentifier().map(|s| s.to_string())
}

pub struct System {
    center: Option<Retained<UNUserNotificationCenter>>,
    /// The center's delegate is a weak reference, so someone has to hold it
    _delegate: Option<Retained<Delegate>>,
}

impl System {
    /// Install the delegate and query the authorization status once (the result comes back through `tx`). Call once, on the main thread only
    pub fn start(tx: UnboundedSender<SysEvent>) -> Self {
        let _ = EVENTS.set(tx);
        let Some(bid) = bundle_id() else {
            log::info!(target: "notify", "no app identity (bare binary / cargo run): system banners unavailable, notification center + Dock badge only (#215)");
            emit(SysEvent::Permission(Permission::Unavailable));
            return Self { center: None, _delegate: None };
        };
        log::info!(target: "notify", "app identity {bid}: using the native UNUserNotificationCenter");
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let delegate = Delegate::new();
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        let s = Self { center: Some(center), _delegate: Some(delegate) };
        s.refresh_permission();
        s
    }

    pub fn available(&self) -> bool {
        self.center.is_some()
    }

    /// Query the authorization status (async; the result is `SysEvent::Permission`)
    pub fn refresh_permission(&self) {
        let Some(center) = &self.center else { return };
        let block = RcBlock::new(|settings: std::ptr::NonNull<UNNotificationSettings>| {
            let status = unsafe { settings.as_ref() }.authorizationStatus();
            emit(SysEvent::Permission(map_status(status)));
        });
        center.getNotificationSettingsWithCompletionHandler(&block);
    }

    /// Show the system permission prompt (when not asked yet); the result comes back through `SysEvent::Permission`
    pub fn request_permission(&self) {
        let Some(center) = &self.center else { return };
        let block = RcBlock::new(|granted: Bool, err: *mut NSError| {
            if !err.is_null() {
                let e = unsafe { &*err };
                log::warn!(target: "notify", "requesting notification permission failed: {} (the system refuses outright when the app is unsigned or not in Applications, #215 phase 0)", e.localizedDescription());
            }
            emit(SysEvent::Permission(if granted.as_bool() { Permission::Granted } else { Permission::Denied }));
        });
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound | UNAuthorizationOptions::Badge,
            &block,
        );
    }

    /// Send one banner. identifier = session id (replaces a banner of the same session). `passive` = done (doesn't interrupt)
    pub fn post(&self, id: &str, title: &str, subtitle: &str, body: &str, sound: bool, passive: bool) {
        let Some(center) = &self.center else { return };
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        if !subtitle.is_empty() {
            content.setSubtitle(&NSString::from_str(subtitle));
        }
        content.setBody(&NSString::from_str(body));
        content.setThreadIdentifier(&NSString::from_str(id));
        if sound {
            content.setSound(Some(&UNNotificationSound::defaultSound()));
        }
        content.setInterruptionLevel(if passive { UNNotificationInterruptionLevel::Passive } else { UNNotificationInterruptionLevel::Active });
        let req = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(id), &content, None);
        let done = RcBlock::new(|err: *mut NSError| {
            if !err.is_null() {
                let e = unsafe { &*err };
                log::warn!(target: "notify", "failed to send the banner: {}", e.localizedDescription());
            }
        });
        center.addNotificationRequest_withCompletionHandler(&req, Some(&done));
    }

    /// Withdraw delivered banners
    pub fn withdraw(&self, ids: &[String]) {
        let Some(center) = &self.center else { return };
        if ids.is_empty() {
            return;
        }
        let v: Vec<Retained<NSString>> = ids.iter().map(|s| NSString::from_str(s)).collect();
        let arr = NSArray::from_retained_slice(&v);
        center.removeDeliveredNotificationsWithIdentifiers(&arr);
    }
}

fn map_status(s: UNAuthorizationStatus) -> Permission {
    match s {
        UNAuthorizationStatus::NotDetermined => Permission::NotDetermined,
        UNAuthorizationStatus::Denied => Permission::Denied,
        UNAuthorizationStatus::Authorized | UNAuthorizationStatus::Provisional | UNAuthorizationStatus::Ephemeral => Permission::Granted,
        _ => Permission::Unknown,
    }
}

/// Dock badge (#215: total unread count; 0 = hidden). Needs no notification authorization, works for a bare binary too. Call on the main thread only
pub fn set_dock_badge(n: usize) {
    let label = (n > 0).then(|| NSString::from_str(&n.to_string()));
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        let tile: *mut AnyObject = msg_send![app, dockTile];
        if tile.is_null() {
            return;
        }
        let _: () = msg_send![tile, setBadgeLabel: label.as_deref()];
    }
}
