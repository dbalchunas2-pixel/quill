//! Runner: backend selection (`QUILL_WATCHER_BACKEND`) + coalescer + stdout
//! (contract identical to watcher-poc -> live-check).
use crate::ax_observer::AxObserverBackend;
use crate::bridge::OsascriptBridgeBackend;
use crate::events::{to_watcher_event, Coalescer, EditSignal, WatchReason};
use crate::focus_state::FocusTracker;
use crate::framing::{encode_event_line, encode_frame};
use crate::poller::SafetyPoller;
use crate::Backend;
use quill_everywhere_common::protocol::{FieldSnapshot, WatcherEvent};
use std::io::Write;
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Forwards emitted events to the widget panel socket (length-prefixed
/// JSON frames). Best-effort: reconnects on next event if the widget
/// is not yet up; stdout contract stays intact regardless.
struct WidgetLink {
    stream: Option<std::os::unix::net::UnixStream>,
}

impl WidgetLink {
    fn new() -> Self {
        Self { stream: None }
    }

    fn send(&mut self, line: &str) {
        if self.stream.is_none() {
            let path = format!(
                "{}/Library/Application Support/Quill/widget.sock",
                std::env::var("HOME").unwrap_or_default()
            );
            self.stream = std::os::unix::net::UnixStream::connect(&path).ok();
        }
        let Some(stream) = self.stream.as_mut() else {
            return;
        };
        let Ok(frame) = encode_frame(line.as_bytes()) else {
            return;
        };
        if stream.write_all(&frame).is_err() {
            self.stream = None; // drop and reconnect on the next event
        } else {
            let _ = stream.flush();
        }
    }
}

pub fn run() -> anyhow::Result<()> {
    let (tx, rx) = mpsc::channel::<EditSignal>();
    let mut coalescer = Coalescer::new(80); // one emission per 80ms burst
    let mut tracker = FocusTracker::default();

    let (requested, warning) = Backend::from_env();
    if let Some(msg) = warning {
        eprintln!("{msg}");
    }

    // Hold backend guards alive for the full lifetime of `run()` so Drop
    // does not stop the worker threads before the event loop begins.
    let mut _native: Option<AxObserverBackend> = None;
    let mut _bridge: Option<OsascriptBridgeBackend> = None;
    let mut _poller: Option<SafetyPoller> = None;

    let backend = match requested {
        Backend::AxObserver => match AxObserverBackend::start(tx.clone()) {
            Ok(native) => {
                _native = Some(native);
                _poller = Some(SafetyPoller::start(tx.clone()));
                eprintln!("quill: native AXObserver backend ACTIVE (frontmost-app hybrid + 1s SafetyPoller)");
                Backend::AxObserver
            }
            Err(code) => {
                eprintln!("quill: native AX denied (code {code}) - falling back to osascript bridge");
                _bridge = Some(OsascriptBridgeBackend::start(tx.clone(), 250, 1000));
                _poller = Some(SafetyPoller::start(tx.clone()));
                eprintln!("quill: osascript bridge started (250ms typing / 1000ms idle)");
                Backend::OsascriptBridge
            }
        },
        Backend::OsascriptBridge => {
            _bridge = Some(OsascriptBridgeBackend::start(tx.clone(), 250, 1000));
            eprintln!("quill: osascript bridge backend ACTIVE (250ms typing / 1000ms idle)");
            Backend::OsascriptBridge
        }
        Backend::SafetyPoll => {
            _poller = Some(SafetyPoller::start(tx.clone()));
            eprintln!("quill: safety poll backend ACTIVE (1s change-only fallback)");
            Backend::SafetyPoll
        }
    };

    // 5s heartbeat so the GUI can show the active backend.
    {
        let hb_tx = tx.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(5));
            if hb_tx
                .send(EditSignal::BackendPing { backend })
                .is_err()
            {
                break;
            }
        });
    }

    let stdout = std::io::stdout();
    let mut widget_link = WidgetLink::new();
    let mut pending_snapshot: Option<FieldSnapshot> = None;
    for signal in rx {
        // Track freshest snapshot + focus state as signals arrive.
        match &signal {
            EditSignal::TextChanged(snap) => pending_snapshot = Some(snap.clone()),
            EditSignal::FocusChanged { app_id: _, app_name, ax_role } => {
                tracker.on_focus(app_name, ax_role);
                // Replace any previous app's snapshot so stale text never leaks
                // into the new focus event. On observer mode, try a native read
                // for immediate content; otherwise fall back to the signal's
                // empty-text FieldSnapshot (live-check / bridge populates text).
                let native = if backend == Backend::AxObserver {
                    crate::ax_observer::read_focused_snapshot_native()
                } else {
                    None
                };
                pending_snapshot = native.or_else(|| match to_watcher_event(&signal) {
                    Some(WatcherEvent::Focused(snap)) => Some(snap),
                    _ => None,
                });
            }
            EditSignal::BackendPing { .. } => {}
        }

        let Some(reason) = coalescer.feed(signal, now_ms()) else {
            continue;
        };
        match reason {
            WatchReason::Focus => {
                // Emit the focus through with the snapshot we just saw.
                if let Some(snap) = pending_snapshot.take() {
                    emit(&stdout, &mut widget_link, WatcherEvent::Focused(snap));
                }
            }
            WatchReason::Edit => {
                if let Some(snap) = pending_snapshot.take() {
                    emit(&stdout, &mut widget_link, WatcherEvent::Changed(snap));
                }
            }
            WatchReason::Heartbeat => {
                // Internal heartbeat stays off the stdout WatcherEvent contract.
            }
        }
    }
    Ok(())
}

fn emit(out: &std::io::Stdout, link: &mut WidgetLink, event: WatcherEvent) {
    if let Ok(line) = encode_event_line(&event) {
        link.send(&line);
        let mut h = out.lock();
        let _ = writeln!(h, "{line}");
        let _ = h.flush();
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
