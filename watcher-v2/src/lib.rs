//! watcher-v2: event-driven replacement for the 250ms osascript poll (Sprint 1).
//!
//! Three layers, in priority order:
//!   1. AXObserver (macOS): AXFocusedUIElementChanged per app + text-change
//!      notifications on the focused element. Dedicated CFRunLoop thread.
//!      Near-zero idle CPU.
//!   2. osascript/System Events bridge: the proven E1 fallback. PERMANENT
//!      switch on first AX failure (same DIRECT_FAILED pattern as
//!      watcher-poc) - macOS 27 TCC reality makes this first-class.
//!   3. 1s safety poll: catches apps that never post AX notifications.
//!
//! Output contract UNCHANGED: WatcherEvent JSON lines on stdout, consumed
//! by live-check.rs. Protocol types from quill-everywhere-common.

#[cfg(target_os = "macos")]
pub mod ax_observer;
pub mod bridge;
pub mod events;
pub mod focus_state;
pub mod poller;
#[cfg(target_os = "macos")]
pub mod runner;

pub use events::{EditSignal, WatchReason};
pub use focus_state::FocusTracker;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    AxObserver,
    OsascriptBridge,
    SafetyPoll,
}
