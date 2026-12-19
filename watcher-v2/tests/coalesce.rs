use quill_everywhere_common::protocol::{FieldRole, FieldSnapshot};
use watcher_v2::events::{Coalescer, EditSignal, WatchReason};

fn snap(app: &str) -> FieldSnapshot {
    FieldSnapshot {
        app_id: format!("com.apple.{app}"),
        app_name: app.into(),
        role: FieldRole::Text,
        ax_role: "AXTextArea".into(),
        text: "hello".into(),
        selection: Some((0, 5)),
    }
}

#[test]
fn text_bursts_coalesce_to_one_edit() {
    let mut c = Coalescer::new(80);
    assert_eq!(c.feed(EditSignal::TextChanged(snap("Notes")), 0), None);
    assert_eq!(c.feed(EditSignal::TextChanged(snap("Notes")), 20), None);
    assert_eq!(c.feed(EditSignal::TextChanged(snap("Notes")), 79), None);
    assert_eq!(c.feed(EditSignal::TextChanged(snap("Notes")), 80), Some(WatchReason::Edit));
}

#[test]
fn focus_emits_immediately() {
    let mut c = Coalescer::new(80);
    assert_eq!(
        c.feed(EditSignal::FocusChanged { app_id: "com.apple.Notes".into(), app_name: "Notes".into(), ax_role: "AXTextArea".into() }, 0),
        Some(WatchReason::Focus)
    );
}

#[test]
fn focus_outranks_pending_edit() {
    let mut c = Coalescer::new(100);
    c.feed(EditSignal::TextChanged(snap("Notes")), 0);
    assert_eq!(c.feed(EditSignal::TextChanged(snap("Notes")), 10), None);
    assert_eq!(
        c.feed(EditSignal::FocusChanged { app_id: "com.apple.TextEdit".into(), app_name: "TextEdit".into(), ax_role: "AXTextArea".into() }, 20),
        Some(WatchReason::Focus)
    );
    assert_eq!(c.flush(), None, "focus consumed the pending window");
}

#[test]
fn flush_releases_pending_edit() {
    let mut c = Coalescer::new(1000);
    c.feed(EditSignal::TextChanged(snap("Notes")), 0);
    assert_eq!(c.flush(), Some(WatchReason::Edit));
}

#[test]
fn focus_event_carries_empty_snapshot() {
    let ev = watcher_v2::events::to_watcher_event(&EditSignal::FocusChanged {
        app_id: "com.apple.Notes".into(), app_name: "Notes".into(), ax_role: "AXTextArea".into(),
    }).unwrap();
    match ev {
        quill_everywhere_common::protocol::WatcherEvent::Focused(s) => {
            assert_eq!(s.app_name, "Notes");
            assert_eq!(s.role, FieldRole::Text);
            assert!(s.text.is_empty());
        }
        other => panic!("wrong event: {other:?}"),
    }
}
