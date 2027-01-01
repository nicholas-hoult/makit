//! makit's native GPUI UI (#226). Business logic lives in makit-core; this crate holds only the UI and UI-related pure logic.
//!
//! ## Module boundaries (each package only adds things in its own directory; changes to shared structures go through state / actions)
//!
//! | Directory | Contents | Owner |
//! |---|---|---|
//! | `state/` | `AppState` global entity (session list, workspace model, persisted prefs) + incremental session merge | F0 (shared) |
//! | `actions/` | All actions + **the single shortcut table** | F0 (shared, each package adds its own rows) |
//! | `persist/` | `native-state.json` read/write (debounced, atomic writes) + first-launch import from WebKit localStorage | F0 (shared, each package adds fields) |
//! | `theme/` | `Theme` global, derivation for the built-in themes, .itermcolors | F0 |
//! | `workspace/` | Recursive split-tree model (pure logic) + workspace view | package C (workspace) |
//! | `sidebar/` | Sidebar view + grouping / title pure logic | package B (sidebar) |
//! | `terminal/` | alacritty terminal view + key mapping / grid / palette pure logic | package A (terminal) |
//! | `overlays/` | ⌘K, search bar, details, settings, toast, context menu | package D (overlays) |
//! | `notify/` | hook, notification center, system notifications | package E (notifications) |
//! | `scrollbar.rs` | Shared thin scrollbar for overlays (appears while scrolling, fades out after 900ms) | shared |
//! | `assets.rs` | Icons embedded in the binary (AssetSource); each package adds rows in its own section | shared |
//! | `app.rs` | Startup flow + root view (where global actions land) | F0 |
//! | `selftest.rs` | Unattended self-test (`MAKIT_NATIVE_SELFTEST`) | F0 |
//!
//! All pure logic comes with tests (`cargo test --manifest-path native/Cargo.toml`).

pub mod actions;
pub mod app;
pub mod assets;
pub mod i18n;
pub mod link_switch;
pub mod logging;
pub mod notify;
pub mod onboarding;
pub mod overlays;
pub mod perf;
pub mod persist;
pub mod pulse;
pub mod scrollbar;
pub mod search_index;
pub mod selftest;
pub mod stall;
pub mod sidebar;
pub mod state;
pub mod tooltip;
pub mod ui_scale;
pub mod window_placement;
pub mod terminal;
pub mod theme;
pub mod update;
pub mod transcript_view;
pub mod workspace;

// UI strings (#71): `locales/{zh,en}.json`, looked up with `t!("key")`. Chinese is the fallback so a missing English key never shows a raw key.
rust_i18n::i18n!("locales", fallback = "zh");
