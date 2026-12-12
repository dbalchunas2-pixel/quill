use serde::{Deserialize, Serialize};

/// What kind of text field the watcher is looking at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldRole {
    /// Plain editable text area / text field.
    Text,
    /// Rich text / web area (AXWebArea and friends) - read-only view for us.
    WebArea,
    /// Something we can read but never write back to.
    ReadOnly,
    /// Role we do not recognize.
    Unknown(String),
}

impl FieldRole {
    pub fn from_ax(role: &str) -> Self {
        match role {
            "AXTextArea" | "AXTextField" | "AXSearchField" => FieldRole::Text,
            "AXWebArea" | "AXHTML" => FieldRole::WebArea,
            "AXStaticText" => FieldRole::ReadOnly,
            other => FieldRole::Unknown(other.to_string()),
        }
    }
}

/// Everything the watcher knows about the currently focused field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldSnapshot {
    /// Running-application identifier, e.g. "com.apple.Safari".
    pub app_id: String,
    /// Human-visible app name, e.g. "Safari".
    pub app_name: String,
    /// AX role of the focused element, mapped to a FieldRole.
    pub role: FieldRole,
    /// Raw AX role string, kept for the panel's diagnostics.
    pub ax_role: String,
    /// Current text content (may be empty for secure fields - those never
    /// reach this struct; the blocklist filters them upstream).
    pub text: String,
    /// Selection as (start, end) character offsets into `text`.
    pub selection: Option<(usize, usize)>,
}

/// A suggestion the panel renders. Field names deliberately mirror the
/// engine's CheckSuggestion JSON so the engine output plugs in 1:1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelSuggestion {
    pub rule_id: String,
    pub message: String,
    pub char_start: usize,
    pub char_end: usize,
    /// Each fix replaces [char_start, char_end) with `value`.
    pub fixes: Vec<PanelFix>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelFix {
    pub value: String,
}

/// Events the watcher emits; the panel consumes these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WatcherEvent {
    /// Focus moved to a new field.
    Focused(FieldSnapshot),
    /// Text or selection changed in the focused field.
    Changed(FieldSnapshot),
    /// Focus left every field.
    Blurred,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_mapping_text() {
        assert_eq!(FieldRole::from_ax("AXTextArea"), FieldRole::Text);
        assert_eq!(FieldRole::from_ax("AXTextField"), FieldRole::Text);
    }

    #[test]
    fn role_mapping_web_and_unknown() {
        assert_eq!(FieldRole::from_ax("AXWebArea"), FieldRole::WebArea);
        assert!(matches!(FieldRole::from_ax("AXSplitGroup"), FieldRole::Unknown(_)));
    }

    #[test]
    fn suggestion_roundtrips_through_json() {
        let s = PanelSuggestion {
            rule_id: "agreement".into(),
            message: "Subject-verb agreement".into(),
            char_start: 4,
            char_end: 7,
            fixes: vec![PanelFix { value: "were".into() }],
        };
        let json = serde_json::to_string(&s).unwrap();
        let back: PanelSuggestion = serde_json::from_str(&json).unwrap();
        assert_eq!(back.fixes[0].value, "were");
    }

    #[test]
    fn watcher_event_roundtrips() {
        let snap = FieldSnapshot {
            app_id: "com.apple.Notes".into(),
            app_name: "Notes".into(),
            role: FieldRole::Text,
            ax_role: "AXTextArea".into(),
            text: "hello".into(),
            selection: Some((0, 5)),
        };
        for ev in [WatcherEvent::Focused(snap.clone()), WatcherEvent::Changed(snap), WatcherEvent::Blurred] {
            let json = serde_json::to_string(&ev).unwrap();
            let back: WatcherEvent = serde_json::from_str(&json).unwrap();
            assert_eq!(back, ev);
        }
    }
}
