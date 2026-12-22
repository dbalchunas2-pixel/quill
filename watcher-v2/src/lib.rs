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
pub mod framing;
pub mod poller;
#[cfg(target_os = "macos")]
pub mod runner;

pub use events::{EditSignal, WatchReason};
pub use focus_state::FocusTracker;

/// Environment variable selecting the watcher backend (`observer|bridge|poll`).
pub const BACKEND_ENV_VAR: &str = "QUILL_WATCHER_BACKEND";

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    AxObserver,
    OsascriptBridge,
    SafetyPoll,
}

impl Backend {
    /// Canonical value string for `QUILL_WATCHER_BACKEND`.
    pub fn as_flag_str(self) -> &'static str {
        match self {
            Backend::AxObserver => "observer",
            Backend::OsascriptBridge => "bridge",
            Backend::SafetyPoll => "poll",
        }
    }

    /// Parse a `QUILL_WATCHER_BACKEND` value (`observer|bridge|poll`).
    ///
    /// Unset, empty, or whitespace-only values default to `OsascriptBridge`
    /// with no warning. Any other invalid value falls back to `OsascriptBridge`
    /// and returns a warning line suitable for stderr.
    pub fn parse_flag(raw: Option<&str>) -> (Self, Option<String>) {
        let Some(raw) = raw else {
            return (Backend::OsascriptBridge, None);
        };
        let normalized = raw.trim().to_ascii_lowercase();
        if normalized.is_empty() {
            return (Backend::OsascriptBridge, None);
        }
        match normalized.as_str() {
            "observer" => (Backend::AxObserver, None),
            "bridge" => (Backend::OsascriptBridge, None),
            "poll" => (Backend::SafetyPoll, None),
            _ => (
                Backend::OsascriptBridge,
                Some(format!(
                    "quill: warning: invalid {BACKEND_ENV_VAR}={raw:?} (expected observer|bridge|poll); falling back to bridge"
                )),
            ),
        }
    }

    /// Read `QUILL_WATCHER_BACKEND` from the process environment.
    pub fn from_env() -> (Self, Option<String>) {
        let raw = std::env::var(BACKEND_ENV_VAR).ok();
        Self::parse_flag(raw.as_deref())
    }
}
