//! Runner: backend selection + coalescer + stdout (contract identical to
//! watcher-poc -> live-check).
use crate::ax_observer::AxObserverBackend;
use crate::bridge::OsascriptBridgeBackend;
use crate::events::{Coalescer, EditSignal, WatchReason};
use crate::focus_state::FocusTracker;
use crate::poller::SafetyPoller;
use crate::Backend;
use quill_everywhere_common::protocol::WatcherEvent;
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
        use std::io::Write;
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
        let bytes = line.as_bytes();
        let len = (bytes.len() as u32).to_be_bytes();
        if stream.write_all(&len).is_err() || stream.write_all(bytes).is_err() {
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

    // Backend selection: native AXObserver first; PERMANENT fallback to the
    // osascript bridge on first AX denial (macOS 27 TCC battle record).
    let mut backend = Backend::OsascriptBridge;
    match AxObserverBackend::start(tx.clone()) {
        Ok(_native) => {
            backend = Backend::AxObserver;
            eprintln!("quill: native AXObserver backend ACTIVE (frontmost-app scope)");
        }
        Err(code) => {
            eprintln!("quill: native AX denied (code {code}) - falling back to osascript bridge");
            OsascriptBridgeBackend::start(tx.clone(), 250, 1000);
            eprintln!("quill: osascript bridge started (250ms typing / 1000ms idle)");
        }
    }
    SafetyPoller::start(tx.clone()); // 1s change-only net, always on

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
    let mut pending_snapshot: Option<quill_everywhere_common::protocol::FieldSnapshot> = None;
    for signal in rx {
        // Track freshest snapshot + focus state as signals arrive.
        match &signal {
            EditSignal::TextChanged(snap) => pending_snapshot = Some(snap.clone()),
            EditSignal::FocusChanged { app_id: _, app_name, ax_role } => {
                tracker.on_focus(app_name, ax_role);
                // Poller focus changes carry no text - read the real
                // snapshot natively so the Focused emit has content.
                if pending_snapshot.is_none() {
                    pending_snapshot = crate::ax_observer::read_focused_snapshot_native();
                }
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
                // Internal heartbeat stays on the wire for the GUI socket,
                // not on the stdout WatcherEvent contract.
            }
        }
    }
    Ok(())
}

fn emit(out: &std::io::Stdout, link: &mut WidgetLink, event: WatcherEvent) {
    if let Ok(line) = serde_json::to_string(&event) {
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
