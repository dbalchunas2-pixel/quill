use serde::{Deserialize, Serialize};

/// Decides which fields the watcher may read. Secure fields are NEVER
/// readable, full stop. Terminals are blocked by default. Allowlist mode
/// inverts the rule: only listed apps are observed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Blocklist {
    /// Apps the user explicitly excluded, by bundle id.
    pub blocked_apps: Vec<String>,
    /// AX roles treated as secure (password fields and friends). These are
    /// hard-blocked: entries here cannot be removed via config.
    secure_roles: Vec<String>,
    /// AX roles for terminals / shells, blocked by default.
    pub terminal_roles: Vec<String>,
    /// AX roles we can read but never write back. Web areas: the DOM owns
    /// the text, a blunt value-set would clobber rich content, and the
    /// browser extension is the write path there.
    pub readonly_roles: Vec<String>,
    /// When true, ONLY blocked_apps... no: only apps in allowed_apps are read.
    pub allowlist_mode: bool,
    pub allowed_apps: Vec<String>,
}

impl Default for Blocklist {
    fn default() -> Self {
        Self {
            blocked_apps: Vec::new(),
            secure_roles: vec![
                "AXSecureText",
                "AXPasswordField",
                "AXSecureTextField",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            terminal_roles: vec![
                "AXTerminal",
                "AXShell",
                "AXCompactTerminal",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            readonly_roles: vec!["AXWebArea", "AXHTML"]
                .into_iter()
                .map(String::from)
                .collect(),
            allowlist_mode: false,
            allowed_apps: Vec::new(),
        }
    }
}

/// What the blocklist decided about a field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Watcher may read and (later) write back.
    Allow,
    /// Watcher may read for checking but never write back.
    ReadOnly,
    /// Watcher must not read at all.
    Deny,
}

impl Blocklist {
    pub fn verdict(&self, app_id: &str, ax_role: &str) -> Verdict {
        // Secure fields: hard-blocked, not configurable.
        if self.secure_roles.iter().any(|r| r == ax_role) {
            return Verdict::Deny;
        }
        // Terminals: default block, but an explicit allowlist entry wins.
        if self.terminal_roles.iter().any(|r| r == ax_role) && !self.allowlist_mode {
            return Verdict::Deny;
        }
        if self.allowlist_mode {
            if self.allowed_apps.iter().any(|a| a == app_id) {
                return Verdict::Allow;
            }
            return Verdict::Deny;
        }
        if self.blocked_apps.iter().any(|a| a == app_id) {
            return Verdict::Deny;
        }
        Verdict::Allow
    }

    /// The WRITE verdict. Stricter than reading: web areas are read-only
    /// for us (the extension writes there), everything the read verdict
    /// denies stays denied.
    pub fn write_verdict(&self, app_id: &str, ax_role: &str) -> Verdict {
        if self.verdict(app_id, ax_role) == Verdict::Deny {
            return Verdict::Deny;
        }
        if self.readonly_roles.iter().any(|r| r == ax_role) {
            return Verdict::ReadOnly;
        }
        Verdict::Allow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secure_fields_always_denied() {
        let bl = Blocklist::default();
        assert_eq!(bl.verdict("com.apple.Safari", "AXSecureText"), Verdict::Deny);
        // Even in allowlist mode with the app allowed.
        let bl = Blocklist { allowlist_mode: true, allowed_apps: vec!["com.apple.Safari".into()], ..Default::default() };
        assert_eq!(bl.verdict("com.apple.Safari", "AXSecureTextField"), Verdict::Deny);
    }

    #[test]
    fn terminals_blocked_by_default() {
        let bl = Blocklist::default();
        assert_eq!(bl.verdict("com.apple.Terminal", "AXTerminal"), Verdict::Deny);
    }

    #[test]
    fn normal_field_allowed() {
        let bl = Blocklist::default();
        assert_eq!(bl.verdict("com.apple.Notes", "AXTextArea"), Verdict::Allow);
    }

    #[test]
    fn blocklist_app_denied() {
        let bl = Blocklist { blocked_apps: vec!["com.apple.mail".into()], ..Default::default() };
        assert_eq!(bl.verdict("com.apple.mail", "AXTextArea"), Verdict::Deny);
        assert_eq!(bl.verdict("com.apple.Notes", "AXTextArea"), Verdict::Allow);
    }

    #[test]
    fn allowlist_mode_inverts() {
        let bl = Blocklist {
            allowlist_mode: true,
            allowed_apps: vec!["com.apple.Notes".into()],
            ..Default::default()
        };
        assert_eq!(bl.verdict("com.apple.Notes", "AXTextArea"), Verdict::Allow);
        assert_eq!(bl.verdict("com.google.Chrome", "AXTextArea"), Verdict::Deny);
    }
}
