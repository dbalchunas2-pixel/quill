//! 1s safety-net poll: change-only, skipped for 5s after any native event.

use crate::events::EditSignal;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const SAFETY_POLL_INTERVAL: Duration = Duration::from_secs(1);
pub const NATIVE_QUIET_WINDOW: Duration = Duration::from_secs(5);

/// Pure skip decision: returns `false` when a native AXObserver event arrived
/// strictly less than 5 seconds ago; `true` otherwise.
pub fn should_poll(last_native_event: Option<Instant>, now: Instant) -> bool {
    match last_native_event {
        Some(last) => now.saturating_duration_since(last) >= NATIVE_QUIET_WINDOW,
        None => true,
    }
}

fn focus_hash(app_name: &str, ax_role: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    app_name.hash(&mut hasher);
    ax_role.hash(&mut hasher);
    hasher.finish()
}

/// Pure change-only state for the safety poller.
#[derive(Debug, Default)]
pub struct PollerState {
    last_hash: Option<u64>,
}

impl PollerState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Compare `(app_name, ax_role)` hash to previous; emit `FocusChanged` on
    /// change only.
    pub fn on_sample(&mut self, app_name: &str, ax_role: &str) -> Option<EditSignal> {
        let hash = focus_hash(app_name, ax_role);
        if self.last_hash == Some(hash) {
            return None;
        }
        self.last_hash = Some(hash);
        Some(EditSignal::FocusChanged {
            app_id: app_name.to_string(),
            app_name: app_name.to_string(),
            ax_role: ax_role.to_string(),
        })
    }

    /// One safety-poll step: skips probing altogether when a native event
    /// arrived `< 5s` ago; otherwise runs `probe` and emits only on change.
    pub fn poll_step<F>(
        &mut self,
        last_native_event: Option<Instant>,
        now: Instant,
        probe: F,
    ) -> Option<EditSignal>
    where
        F: FnOnce() -> Option<(String, String)>,
    {
        if !should_poll(last_native_event, now) {
            return None;
        }
        let (app_name, ax_role) = probe()?;
        self.on_sample(&app_name, &ax_role)
    }
}

pub struct SafetyPoller {
    #[allow(dead_code)]
    tx: Sender<EditSignal>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl SafetyPoller {
    pub fn start(tx: Sender<EditSignal>) -> Self {
        Self::start_with_native_clock(tx, Arc::new(Mutex::new(None)))
    }

    pub fn start_with_native_clock(
        tx: Sender<EditSignal>,
        last_native_event: Arc<Mutex<Option<Instant>>>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let handle = Self::spawn_loop(&tx, &stop, last_native_event);
        Self { tx, stop, handle }
    }

    #[cfg(target_os = "macos")]
    // MAC-COMPILE: spawns 1s macOS safety-poll thread calling osascript; untested on Linux.
    fn spawn_loop(
        tx: &Sender<EditSignal>,
        stop: &Arc<AtomicBool>,
        last_native_event: Arc<Mutex<Option<Instant>>>,
    ) -> Option<JoinHandle<()>> {
        let tx = tx.clone();
        let stop = Arc::clone(stop);
        std::thread::Builder::new()
            .name("safety-poller".into())
            .spawn(move || {
                let mut state = PollerState::new();
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(SAFETY_POLL_INTERVAL);
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let last_native = last_native_event.lock().ok().and_then(|g| *g);
                    let probe = || {
                        crate::ax_observer::probe_focus_native()
                            .or_else(crate::bridge::probe_focus_app_and_role)
                    };
                    if let Some(sig) = state.poll_step(last_native, Instant::now(), probe) {
                        if tx.send(sig).is_err() {
                            return;
                        }
                    }
                }
            })
            .ok()
    }

    #[cfg(not(target_os = "macos"))]
    fn spawn_loop(
        _tx: &Sender<EditSignal>,
        _stop: &Arc<AtomicBool>,
        _last_native_event: Arc<Mutex<Option<Instant>>>,
    ) -> Option<JoinHandle<()>> {
        None
    }
}

impl Drop for SafetyPoller {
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
    fn should_poll_skips_within_five_seconds_and_resumes_at_boundary() {
        let t0 = Instant::now();
        assert!(should_poll(None, t0));
        assert!(!should_poll(Some(t0), t0));
        assert!(!should_poll(Some(t0), t0 + Duration::from_millis(4999)));
        assert!(should_poll(Some(t0), t0 + Duration::from_secs(5)));
        assert!(should_poll(Some(t0), t0 + Duration::from_secs(10)));
    }

    #[test]
    fn poller_state_emits_only_on_change() {
        let mut state = PollerState::new();
        let first = state.on_sample("Notes", "AXTextArea");
        assert_eq!(
            first,
            Some(EditSignal::FocusChanged {
                app_id: "Notes".into(),
                app_name: "Notes".into(),
                ax_role: "AXTextArea".into(),
            })
        );
        // Same (app, role) -> None.
        assert_eq!(state.on_sample("Notes", "AXTextArea"), None);
        // Role changes in same app -> FocusChanged.
        assert_eq!(
            state.on_sample("Notes", "AXTextField"),
            Some(EditSignal::FocusChanged {
                app_id: "Notes".into(),
                app_name: "Notes".into(),
                ax_role: "AXTextField".into(),
            })
        );
    }

    #[test]
    fn poll_step_does_not_invoke_probe_during_native_quiet_window() {
        let mut state = PollerState::new();
        let t0 = Instant::now();
        let mut probed = false;

        let res = state.poll_step(Some(t0), t0 + Duration::from_secs(2), || {
            probed = true;
            Some(("Notes".into(), "AXTextArea".into()))
        });
        assert_eq!(res, None);
        assert!(!probed, "probe must not be called while native events are fresh");

        let res = state.poll_step(Some(t0), t0 + Duration::from_secs(5), || {
            probed = true;
            Some(("Notes".into(), "AXTextArea".into()))
        });
        assert!(probed);
        assert!(matches!(res, Some(EditSignal::FocusChanged { .. })));
    }
}
