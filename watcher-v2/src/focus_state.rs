//! Pure focus state machine - the cross-platform testable half. The macOS
//! half (ax_observer.rs) feeds it raw notifications.

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FocusTracker {
    pub app_name: Option<String>,
    pub ax_role: Option<String>,
    pub had_edit_in_same_field: bool,
}

impl FocusTracker {
    pub fn on_focus(&mut self, app_name: &str, ax_role: &str) {
        let same = self.app_name.as_deref() == Some(app_name)
            && self.ax_role.as_deref() == Some(ax_role);
        self.had_edit_in_same_field = same;
        self.app_name = Some(app_name.to_string());
        self.ax_role = Some(ax_role.to_string());
    }

    /// Mirrors FieldRole::from_ax + blocklist Verdicts: secure fields and
    /// unknown/terminal roles never watched; web areas watched for
    /// suggestions (writes go to the browser extension, Sprint 4).
    pub fn watchable_role(ax_role: &str) -> bool {
        matches!(ax_role, "AXTextArea" | "AXTextField" | "AXWebArea" | "AXHTML" | "AXSearchField")
    }

    pub fn watchable(&self) -> bool {
        self.ax_role.as_deref().map(Self::watchable_role).unwrap_or(false)
    }
}
