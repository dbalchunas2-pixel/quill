//! E2 live check: consumes the E1 watcher's JSON event stream from stdin,
//! debounces changes, runs the quill engine in-process, and emits one JSON
//! line per check for the floating panel.
//!
//! stdin:   lines of [seq, WatcherEvent]  (as printed by watcher-poc)
//! stdout:  lines of LiveCheck { seq, app, ax_role, suggestions }

use quill::engine::{CheckSuggestion, Engine};
use quill_everywhere_common::protocol::{PanelFix, PanelSuggestion};
use quill_everywhere_common::blocklist::Verdict;
use quill_everywhere_common::{Blocklist, Debouncer, WatcherEvent};
use serde::Serialize;
use std::io::{BufRead, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// One check result for the panel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LiveCheck {
    pub seq: u64,
    pub app: String,
    pub ax_role: String,
    pub suggestions: Vec<PanelSuggestion>,
}

struct Pending {
    seq: u64,
    app: String,
    ax_role: String,
    text: String,
}

/// Event stream -> engine -> panel suggestions, testable without macOS.
pub struct LiveChecker {
    engine: Engine,
    blocklist: Blocklist,
    debouncer: Debouncer,
    pending: Option<Pending>,
}

impl Default for LiveChecker {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveChecker {
    pub fn new() -> Self {
        Self {
            engine: Engine::new(),
            blocklist: Blocklist::default(),
            debouncer: Debouncer::new(Duration::from_millis(400), Duration::from_millis(1200)),
            pending: None,
        }
    }

    /// Feed one watcher event. A check is emitted later, from poll().
    pub fn on_event(&mut self, seq: u64, ev: &WatcherEvent, now: Instant) {
        let snap = match ev {
            WatcherEvent::Blurred => {
                self.pending = None;
                self.debouncer.flush();
                return;
            }
            WatcherEvent::Focused(snap) | WatcherEvent::Changed(snap) => snap,
        };
        // Defense in depth: the watcher already filters, we never trust it.
        if matches!(self.blocklist.verdict(&snap.app_id, &snap.ax_role), Verdict::Deny) {
            self.pending = None;
            self.debouncer.flush();
            return;
        }
        self.pending = Some(Pending {
            seq,
            app: snap.app_name.clone(),
            ax_role: snap.ax_role.clone(),
            text: snap.text.clone(),
        });
        self.debouncer.changed(now);
    }

    /// Emit a check when the debouncer is due; None most ticks.
    pub fn poll(&mut self, now: Instant) -> Option<LiveCheck> {
        if !self.debouncer.is_pending() || !self.debouncer.should_flush(now) {
            return None;
        }
        let p = self.pending.take()?;
        self.debouncer.flush();
        let suggestions = map_suggestions(self.engine.check(&p.text));
        Some(LiveCheck {
            seq: p.seq,
            app: p.app,
            ax_role: p.ax_role,
            suggestions,
        })
    }

    pub fn is_pending(&self) -> bool {
        self.debouncer.is_pending()
    }
}

/// Engine output -> panel structs. Only fixes that are safe to apply make it
/// into `fixes`; informational suggestions keep an empty fixes list.
pub fn map_suggestions(sugs: Vec<CheckSuggestion>) -> Vec<PanelSuggestion> {
    sugs.into_iter()
        .map(|s| {
            let fixes = s
                .fixes
                .into_iter()
                .filter_map(|f| match f {
                    quill::engine::FixAction::Replace(v) | quill::engine::FixAction::Edit(v) => {
                        Some(PanelFix { value: v })
                    }
                    quill::engine::FixAction::Remove => Some(PanelFix { value: String::new() }),
                    quill::engine::FixAction::Suggest => None,
                })
                .collect();
            PanelSuggestion {
                rule_id: s.rule_id,
                message: s.message,
                char_start: s.char_start,
                char_end: s.char_end,
                span_text: s.text,
                fixes,
            }
        })
        .collect()
}

fn main() {
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            if tx.send(line.unwrap_or_default()).is_err() {
                break;
            }
        }
    });
    let mut checker = LiveChecker::new();
    let mut seq_counter: u64 = 0;
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => {
                // Accept both the watcher-poc [seq, WatcherEvent] tuple format
                // and the bare WatcherEvent JSON that watcher-v2 emits.
                if let Ok((seq, ev)) = serde_json::from_str::<(u64, WatcherEvent)>(&line) {
                    checker.on_event(seq, &ev, Instant::now());
                } else if let Ok(ev) = serde_json::from_str::<WatcherEvent>(&line) {
                    checker.on_event(seq_counter, &ev, Instant::now());
                    seq_counter += 1;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                // Watcher gone: flush what is pending, then exit.
                if let Some(lc) = checker.poll(Instant::now()) {
                    writeln!(out, "{}", serde_json::to_string(&lc).unwrap()).ok();
                    out.flush().ok();
                }
                if !checker.is_pending() {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if let Some(lc) = checker.poll(Instant::now()) {
            writeln!(out, "{}", serde_json::to_string(&lc).unwrap()).ok();
            out.flush().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_everywhere_common::protocol::{FieldRole, FieldSnapshot};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn snap(app: &str, role: &str, text: &str) -> FieldSnapshot {
        FieldSnapshot {
            app_id: format!("bridge-{app}"),
            app_name: app.to_string(),
            role: FieldRole::from_ax(role),
            ax_role: role.to_string(),
            text: text.to_string(),
            selection: None,
        }
    }

    #[test]
    fn typing_then_quiet_emits_one_check() {
        let t0 = Instant::now();
        let mut lc = LiveChecker::new();
        lc.on_event(1, &WatcherEvent::Focused(snap("Notes", "AXTextArea", "Hell")), t0);
        lc.on_event(2, &WatcherEvent::Changed(snap("Notes", "AXTextArea", "Hello worl")), t0 + ms(100));
        assert!(lc.is_pending());
        assert!(lc.poll(t0 + ms(200)).is_none(), "not due yet");
        let out = lc.poll(t0 + ms(600));
        assert!(out.is_some(), "flush due after quiet period");
        let out = out.unwrap();
        assert_eq!(out.seq, 2);
        assert_eq!(out.app, "Notes");
        assert_eq!(out.ax_role, "AXTextArea");
        assert!(!lc.is_pending());
    }

    #[test]
    fn secure_field_never_reaches_engine() {
        let t0 = Instant::now();
        let mut lc = LiveChecker::new();
        lc.on_event(1, &WatcherEvent::Focused(snap("Notes", "AXSecureTextField", "hunter2")), t0);
        assert!(!lc.is_pending(), "denied snapshot must not pend");
        assert!(lc.poll(t0 + ms(600)).is_none());
    }

    #[test]
    fn blur_cancels_pending_check() {
        let t0 = Instant::now();
        let mut lc = LiveChecker::new();
        lc.on_event(1, &WatcherEvent::Changed(snap("Notes", "AXTextArea", "partial")), t0);
        lc.on_event(2, &WatcherEvent::Blurred, t0 + ms(50));
        assert!(!lc.is_pending());
        assert!(lc.poll(t0 + ms(600)).is_none());
    }

    #[test]
    fn map_suggestions_drops_informational_fixes() {
        let sugs = vec![CheckSuggestion {
            rule_id: "spelling".into(),
            message: "Possible spelling mistake".into(),
            level: "error".into(),
            char_start: 0,
            char_end: 4,
            text: "teh".into(),
            fixes: vec![
                quill::engine::FixAction::Replace("the".into()),
                quill::engine::FixAction::Suggest,
            ],
        }];
        let mapped = map_suggestions(sugs);
        assert_eq!(mapped.len(), 1);
        assert_eq!(mapped[0].rule_id, "spelling");
        assert_eq!(mapped[0].char_start, 0);
        assert_eq!(mapped[0].char_end, 4);
        assert_eq!(mapped[0].fixes.len(), 1);
        assert_eq!(mapped[0].fixes[0].value, "the");
    }

    #[test]
    fn live_check_serializes_for_panel() {
        let lc = LiveCheck {
            seq: 7,
            app: "Safari".into(),
            ax_role: "AXTextArea".into(),
            suggestions: vec![PanelSuggestion {
                rule_id: "agreement".into(),
                message: "Subject-verb agreement".into(),
                char_start: 4,
                char_end: 7,
                span_text: "is".into(),
                fixes: vec![PanelFix { value: "were".into() }],
            }],
        };
        let json = serde_json::to_string(&lc).unwrap();
        assert!(json.contains("\"seq\":7"));
        assert!(json.contains("\"value\":\"were\""));
    }
}
