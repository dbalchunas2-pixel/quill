//! osascript/System Events bridge - port of the proven E1 path, with one
//! upgrade: ADAPTIVE interval. 250ms while typing in a watchable field
//! (edit seen < 3s ago), 1000ms idle. Adaptivity cuts ~80% of spawns without
//! needing AXObserver to work at all.

use crate::events::EditSignal;
use crate::focus_state::FocusTracker;
use quill_everywhere_common::blocklist::Verdict;
use quill_everywhere_common::protocol::{FieldRole, FieldSnapshot};
use quill_everywhere_common::Blocklist;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const DEFAULT_ACTIVE_MS: u64 = 250;
pub const DEFAULT_IDLE_MS: u64 = 1000;
pub const TYPING_WINDOW: Duration = Duration::from_secs(3);

/// AppleScript executed via `osascript -e` on macOS to read the frontmost
/// application's focused element in `appname\nAXRole\ntext` format.
#[cfg(any(target_os = "macos", test))]
pub const OSASCRIPT_SCRIPT: &str = r#"tell application "System Events"
    set frontApp to first application process whose frontmost is true
    set appName to name of frontApp
    set focusedElem to value of attribute "AXFocusedUIElement" of frontApp
    set axRole to value of attribute "AXRole" of focusedElem
    set axText to ""
    try
        set rawVal to value of attribute "AXValue" of focusedElem
        if rawVal is missing value then
            set axText to "missing value"
        else
            set axText to rawVal as text
        end if
    end try
    return appName & linefeed & axRole & linefeed & axText
end tell"#;

/// Pure adaptive-interval decision:
/// returns `active_ms` (default 250ms) when the focused field is watchable and
/// an edit was seen strictly less than 3 seconds ago; otherwise `idle_ms`
/// (default 1000ms).
pub fn next_poll_interval(
    last_edit_instant: Option<Instant>,
    now: Instant,
    last_focus_role_was_watchable: bool,
    active_ms: u64,
    idle_ms: u64,
) -> Duration {
    if last_focus_role_was_watchable {
        if let Some(last_edit) = last_edit_instant {
            if now.saturating_duration_since(last_edit) < TYPING_WINDOW {
                return Duration::from_millis(active_ms);
            }
        }
    }
    Duration::from_millis(idle_ms)
}

/// Convenience wrapper using the standard 250ms active / 1000ms idle timings.
pub fn decide_interval(
    last_edit_instant: Option<Instant>,
    now: Instant,
    last_focus_role_was_watchable: bool,
) -> Duration {
    next_poll_interval(
        last_edit_instant,
        now,
        last_focus_role_was_watchable,
        DEFAULT_ACTIVE_MS,
        DEFAULT_IDLE_MS,
    )
}

/// Parsed 3-part output from the `osascript` System Events probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeRead {
    pub app_name: String,
    pub ax_role: String,
    /// `None` when the text read was `"missing value"` (e.g. Finder false-read).
    pub text: Option<String>,
}

/// Parse `appname\nAXRole\ntext` output from `osascript`.
/// Rejects malformed output, missing app/role, and marks `"missing value"`
/// text reads as `text: None` so Finder false-reads never emit `TextChanged`.
pub fn parse_osascript_output(raw: &str) -> Option<BridgeRead> {
    let trimmed = raw.strip_suffix('\n').unwrap_or(raw);
    let trimmed = trimmed.strip_suffix('\r').unwrap_or(trimmed);

    let mut parts = trimmed.splitn(3, '\n');
    let app_name = parts.next()?.trim();
    let ax_role = parts.next()?.trim();
    let raw_text = parts.next()?;

    if app_name.is_empty()
        || ax_role.is_empty()
        || app_name == "missing value"
        || ax_role == "missing value"
    {
        return None;
    }

    let text = if raw_text.trim() == "missing value" {
        None
    } else {
        Some(raw_text.to_string())
    };

    Some(BridgeRead {
        app_name: app_name.to_string(),
        ax_role: ax_role.to_string(),
        text,
    })
}

/// Pure stateful bridge evaluator: turns raw osascript outputs into
/// `EditSignal`s and tracks `last_edit_instant` + `last_focus_role_was_watchable`
/// for adaptive interval selection.
#[derive(Debug)]
pub struct BridgeState {
    blocklist: Blocklist,
    last_focus: Option<(String, String)>,
    last_text: Option<String>,
    last_edit_instant: Option<Instant>,
    last_focus_role_was_watchable: bool,
}

impl Default for BridgeState {
    fn default() -> Self {
        Self::new(Blocklist::default())
    }
}

impl BridgeState {
    pub fn new(blocklist: Blocklist) -> Self {
        Self {
            blocklist,
            last_focus: None,
            last_text: None,
            last_edit_instant: None,
            last_focus_role_was_watchable: false,
        }
    }

    pub fn last_edit_instant(&self) -> Option<Instant> {
        self.last_edit_instant
    }

    pub fn last_focus_role_was_watchable(&self) -> bool {
        self.last_focus_role_was_watchable
    }

    pub fn process_output(&mut self, raw: &str, now: Instant) -> Vec<EditSignal> {
        let Some(read) = parse_osascript_output(raw) else {
            return Vec::new();
        };
        self.process_read(read, now)
    }

    pub fn process_read(&mut self, read: BridgeRead, now: Instant) -> Vec<EditSignal> {
        let app_id = read.app_name.clone();
        let denied = self.blocklist.verdict(&app_id, &read.ax_role) == Verdict::Deny;
        let text = if denied { None } else { read.text };
        let focus_key = (read.app_name.clone(), read.ax_role.clone());

        if self.last_focus.as_ref() != Some(&focus_key) {
            self.last_focus = Some(focus_key);
            self.last_text = text;
            self.last_edit_instant = None;
            self.last_focus_role_was_watchable =
                !denied && FocusTracker::watchable_role(&read.ax_role);

            return vec![EditSignal::FocusChanged {
                app_id,
                app_name: read.app_name,
                ax_role: read.ax_role,
            }];
        }

        let Some(new_text) = text else {
            // Guard: reject 'missing value' text reads and denied fields.
            return Vec::new();
        };

        let text_changed = match self.last_text.as_deref() {
            Some(prev) => prev != new_text,
            None => !new_text.is_empty(),
        };
        if !text_changed {
            return Vec::new();
        }

        self.last_text = Some(new_text.clone());
        self.last_edit_instant = Some(now);

        vec![EditSignal::TextChanged(FieldSnapshot {
            app_id,
            app_name: read.app_name,
            role: FieldRole::from_ax(&read.ax_role),
            ax_role: read.ax_role,
            text: new_text,
            selection: None,
        })]
    }
}

#[cfg(target_os = "macos")]
// MAC-COMPILE: invokes macOS `osascript` against System Events; untested on Linux.
fn run_osascript_once() -> Option<String> {
    use std::sync::atomic::AtomicUsize;
    static FAIL_LOGGED: AtomicUsize = AtomicUsize::new(0);
    let out = match std::process::Command::new("osascript")
        .arg("-e")
        .arg(OSASCRIPT_SCRIPT)
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            if FAIL_LOGGED.load(Ordering::Relaxed) < 3 {
                eprintln!("quill-bridge: osascript spawn failed: {e}");
                FAIL_LOGGED.fetch_add(1, Ordering::Relaxed);
            }
            return None;
        }
    };
    if !out.status.success() {
        // Surface TCC denials etc. (rate-limited: polls run 1-4x/sec).
        if FAIL_LOGGED.load(Ordering::Relaxed) < 3 {
            let err = String::from_utf8_lossy(&out.stderr);
            eprintln!("quill-bridge: osascript failed ({ }): {err}", out.status);
            FAIL_LOGGED.fetch_add(1, Ordering::Relaxed);
        }
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(target_os = "macos")]
// MAC-COMPILE: lightweight focus probe for SafetyPoller using the same osascript bridge.
pub(crate) fn probe_focus_app_and_role() -> Option<(String, String)> {
    let raw = run_osascript_once()?;
    let read = parse_osascript_output(&raw)?;
    Some((read.app_name, read.ax_role))
}

pub struct OsascriptBridgeBackend {
    #[allow(dead_code)]
    tx: Sender<EditSignal>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl OsascriptBridgeBackend {
    pub fn start(tx: Sender<EditSignal>, active_ms: u64, idle_ms: u64) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let handle = Self::spawn_loop(&tx, &stop, active_ms, idle_ms);
        Self { tx, stop, handle }
    }

    #[cfg(target_os = "macos")]
    // MAC-COMPILE: spawns background thread polling macOS `osascript`; untested on Linux.
    fn spawn_loop(
        tx: &Sender<EditSignal>,
        stop: &Arc<AtomicBool>,
        active_ms: u64,
        idle_ms: u64,
    ) -> Option<JoinHandle<()>> {
        let tx = tx.clone();
        let stop = Arc::clone(stop);
        std::thread::Builder::new()
            .name("osascript-bridge".into())
            .spawn(move || {
                let mut state = BridgeState::default();
                while !stop.load(Ordering::Relaxed) {
                    let now = Instant::now();
                    if let Some(raw) = run_osascript_once() {
                        for sig in state.process_output(&raw, now) {
                            if tx.send(sig).is_err() {
                                return;
                            }
                        }
                    }
                    let sleep_for = next_poll_interval(
                        state.last_edit_instant(),
                        Instant::now(),
                        state.last_focus_role_was_watchable(),
                        active_ms,
                        idle_ms,
                    );
                    std::thread::sleep(sleep_for);
                }
            })
            .ok()
    }

    #[cfg(not(target_os = "macos"))]
    fn spawn_loop(
        _tx: &Sender<EditSignal>,
        _stop: &Arc<AtomicBool>,
        _active_ms: u64,
        _idle_ms: u64,
    ) -> Option<JoinHandle<()>> {
        None
    }
}

impl Drop for OsascriptBridgeBackend {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_active_while_typing_in_watchable_field() {
        let t0 = Instant::now();
        let now = t0 + Duration::from_millis(500);
        assert_eq!(decide_interval(Some(t0), now, true), Duration::from_millis(250));
    }

    #[test]
    fn interval_boundary_at_three_seconds_switches_to_idle() {
        let t0 = Instant::now();
        // Strictly < 3s stays active (250ms).
        assert_eq!(
            decide_interval(Some(t0), t0 + Duration::from_millis(2999), true),
            Duration::from_millis(250)
        );
        // Exactly 3s (>= 3s) drops to idle (1000ms).
        assert_eq!(
            decide_interval(Some(t0), t0 + Duration::from_secs(3), true),
            Duration::from_millis(1000)
        );
    }

    #[test]
    fn interval_idle_when_no_edit_or_not_watchable() {
        let t0 = Instant::now();
        assert_eq!(decide_interval(None, t0, true), Duration::from_millis(1000));
        assert_eq!(
            decide_interval(Some(t0), t0 + Duration::from_millis(100), false),
            Duration::from_millis(1000)
        );
    }

    #[test]
    fn parse_valid_multiline_text_preserves_body() {
        let raw = "Notes\nAXTextArea\nline one\nline two\n";
        let read = parse_osascript_output(raw).unwrap();
        assert_eq!(read.app_name, "Notes");
        assert_eq!(read.ax_role, "AXTextArea");
        assert_eq!(read.text.as_deref(), Some("line one\nline two"));
    }

    #[test]
    fn parse_rejects_missing_value_text_from_finder() {
        let raw = "Finder\nAXOutline\nmissing value\n";
        let read = parse_osascript_output(raw).unwrap();
        assert_eq!(read.app_name, "Finder");
        assert_eq!(read.ax_role, "AXOutline");
        assert_eq!(read.text, None);
    }

    #[test]
    fn bridge_state_focus_then_edit_and_reject_missing_value() {
        let mut state = BridgeState::default();
        let t0 = Instant::now();

        let s1 = state.process_output("Notes\nAXTextArea\nhello\n", t0);
        assert_eq!(
            s1,
            vec![EditSignal::FocusChanged {
                app_id: "Notes".into(),
                app_name: "Notes".into(),
                ax_role: "AXTextArea".into(),
            }]
        );
        assert!(state.last_focus_role_was_watchable());
        assert_eq!(state.last_edit_instant(), None);

        // Same content -> no signal.
        assert!(state
            .process_output("Notes\nAXTextArea\nhello\n", t0 + Duration::from_millis(250))
            .is_empty());

        // Real edit -> TextChanged with FieldSnapshot + updates last_edit_instant.
        let t1 = t0 + Duration::from_millis(500);
        let s2 = state.process_output("Notes\nAXTextArea\nhello world\n", t1);
        assert_eq!(
            s2,
            vec![EditSignal::TextChanged(FieldSnapshot {
                app_id: "Notes".into(),
                app_name: "Notes".into(),
                role: FieldRole::Text,
                ax_role: "AXTextArea".into(),
                text: "hello world".into(),
                selection: None,
            })]
        );
        assert_eq!(state.last_edit_instant(), Some(t1));

        // Switch to Finder with "missing value": FocusChanged fires (non-watchable),
        // and subsequent "missing value" reads emit nothing and never produce TextChanged.
        let t2 = t1 + Duration::from_millis(250);
        let s3 = state.process_output("Finder\nAXTextField\nmissing value\n", t2);
        assert_eq!(
            s3,
            vec![EditSignal::FocusChanged {
                app_id: "Finder".into(),
                app_name: "Finder".into(),
                ax_role: "AXTextField".into(),
            }]
        );
        let s4 = state.process_output(
            "Finder\nAXTextField\nmissing value\n",
            t2 + Duration::from_millis(250),
        );
        assert!(s4.is_empty());
        assert_eq!(state.last_edit_instant(), None);
    }

    #[test]
    fn bridge_state_honors_blocklist_for_secure_and_terminal_fields() {
        let mut state = BridgeState::default();
        let t0 = Instant::now();

        let s1 = state.process_output("Safari\nAXSecureTextField\nsuper-secret\n", t0);
        assert_eq!(
            s1,
            vec![EditSignal::FocusChanged {
                app_id: "Safari".into(),
                app_name: "Safari".into(),
                ax_role: "AXSecureTextField".into(),
            }]
        );
        assert!(!state.last_focus_role_was_watchable());

        // Even if text changes in secure field, TextChanged is never emitted.
        let s2 = state.process_output(
            "Safari\nAXSecureTextField\nsuper-secret-2\n",
            t0 + Duration::from_millis(250),
        );
        assert!(s2.is_empty());
    }
}
