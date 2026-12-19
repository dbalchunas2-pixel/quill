//! Event types + cross-platform coalescing logic (unit-tested on Linux).
//! Contract: quill-everywhere-common::protocol::WatcherEvent
//! (Focused(FieldSnapshot) / Changed(FieldSnapshot) / Blurred).
use quill_everywhere_common::protocol::{FieldRole, FieldSnapshot, WatcherEvent};

/// A raw signal from any backend, before coalescing.
#[derive(Debug, Clone, PartialEq)]
pub enum EditSignal {
    /// Focused element changed (app switch or field switch).
    FocusChanged { app_id: String, app_name: String, ax_role: String },
    /// Text in the focused element changed; backends attach the freshest
    /// snapshot they have (text/selection may still lag one poll on the
    /// osascript bridge - live-check re-reads the field anyway).
    TextChanged(FieldSnapshot),
    /// Heartbeat so the GUI can show backend + last-event age.
    BackendPing { backend: crate::Backend },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
/// Ranked low to high: Heartbeat < Edit < Focus.
pub enum WatchReason { Heartbeat, Edit, Focus }

/// Folds a burst of signals into at most one emission per `window_ms`,
/// preserving the highest-priority reason (Focus > Edit > Heartbeat).
/// Focus emits immediately: the widget must reposition NOW.
pub struct Coalescer {
    window_ms: u64,
    pending: Option<Pending>,
}

#[derive(Debug)]
struct Pending { reason: WatchReason, first_at_ms: u64 }

impl Coalescer {
    pub fn new(window_ms: u64) -> Self {
        Self { window_ms, pending: None }
    }

    pub fn feed(&mut self, signal: EditSignal, now_ms: u64) -> Option<WatchReason> {
        let incoming = match signal {
            EditSignal::FocusChanged { .. } => WatchReason::Focus,
            EditSignal::TextChanged(_) => WatchReason::Edit,
            EditSignal::BackendPing { .. } => WatchReason::Heartbeat,
        };
        match &mut self.pending {
            None => {
                if incoming == WatchReason::Focus {
                    return Some(WatchReason::Focus);
                }
                self.pending = Some(Pending { reason: incoming, first_at_ms: now_ms });
                None
            }
            Some(_) if incoming == WatchReason::Focus => {
                // Focus always emits immediately, even mid-burst: the widget
                // must reposition NOW. The pending edit is dropped on purpose
                // - live-check re-reads the field on the Focus event anyway.
                self.pending = None;
                Some(WatchReason::Focus)
            }
            Some(p) if now_ms - p.first_at_ms >= self.window_ms => {
                let reason = p.reason.max(incoming);
                self.pending = None;
                Some(reason)
            }
            Some(p) => {
                p.reason = p.reason.max(incoming);
                None
            }
        }
    }

    pub fn flush(&mut self) -> Option<WatchReason> {
        self.pending.take().map(|p| p.reason)
    }
}


/// Build the stdout line for live-check.rs - contract identical to watcher-poc.
/// FocusChanged builds an empty-text snapshot; live-check re-reads the real
/// field content before checking (same as watcher-poc behavior).
pub fn to_watcher_event(signal: &EditSignal) -> Option<WatcherEvent> {
    match signal {
        EditSignal::FocusChanged { app_id, app_name, ax_role } => {
            Some(WatcherEvent::Focused(FieldSnapshot {
                app_id: app_id.clone(),
                app_name: app_name.clone(),
                role: FieldRole::from_ax(ax_role),
                ax_role: ax_role.clone(),
                text: String::new(),
                selection: None,
            }))
        }
        EditSignal::TextChanged(snapshot) => Some(WatcherEvent::Changed(snapshot.clone())),
        EditSignal::BackendPing { .. } => None,
    }
}
