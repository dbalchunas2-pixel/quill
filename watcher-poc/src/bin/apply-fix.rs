//! E3 write-back. Reads ApplyRequest JSON lines on stdin, writes each fix
//! back into the target field, and answers with one ApplyResult JSON line
//! per request.
//!
//! The write goes through the SAME osascript/System Events bridge the E1
//! watcher reads with: System Events is Apple-signed with standing AX
//! trust, so this works from any sender context (no TCC identity of our
//! own needed). The field is addressed by PROCESS NAME, never by current
//! focus, so QUILL's own panel taking focus does not disturb the target.
//!
//! stdin:   ApplyRequest JSON lines
//! stdout:  ApplyResult JSON lines

#[cfg(target_os = "macos")]
mod imp {
    use quill_everywhere_common::apply::{plan_replacement, verify_applied, PlanError};
    use quill_everywhere_common::blocklist::Verdict;
    use quill_everywhere_common::{ApplyOutcome, ApplyRequest, ApplyResult, Blocklist};
    use std::io::{BufRead, Write};
    use std::process::Command;

    /// Read the current value of the focused element of `app_name`.
    /// Returns None when the app is gone or AX refused the read.
    fn bridge_read(app_name: &str) -> Option<String> {
        let script = r#"on run argv
  tell application "System Events"
    try
      set fp to first application process whose name is (item 1 of argv)
      set fe to value of attribute "AXFocusedUIElement" of fp
      set v to value of fe
      if (class of v is not text) and (class of v is not unicode text) then return "QUILL_ERR:non-text value"
      return v as string
    on error errMsg
      return "QUILL_ERR:" & errMsg
    end try
  end tell
end run"#;
        let out = Command::new("osascript")
            .arg("-e")
            .arg(script)
            .arg(app_name)
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout).to_string();
        let s = s.strip_suffix('\n').unwrap_or(&s).to_string();
        if let Some(err) = s.strip_prefix("QUILL_ERR:") {
            eprintln!("apply-fix: read error: {err}");
            return None;
        }
        Some(s)
    }

    /// Set the focused element's value, then re-read it in the same script
    /// so the confirm step cannot race a focus change.
    fn bridge_write(app_name: &str, new_value: &str) -> Option<String> {
        let script = r#"on run argv
  tell application "System Events"
    try
      set fp to first application process whose name is (item 1 of argv)
      set fe to value of attribute "AXFocusedUIElement" of fp
      set value of fe to (item 2 of argv)
      set v to value of fe
      if (class of v is not text) and (class of v is not unicode text) then return "QUILL_ERR:non-text value"
      return v as string
    on error errMsg
      return "QUILL_ERR:" & errMsg
    end try
  end tell
end run"#;
        let out = Command::new("osascript")
            .arg("-e")
            .arg(script)
            .arg(app_name)
            .arg(new_value)
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout).to_string();
        let s = s.strip_suffix('\n').unwrap_or(&s).to_string();
        if let Some(err) = s.strip_prefix("QUILL_ERR:") {
            eprintln!("apply-fix: write error: {err}");
            return None;
        }
        Some(s)
    }

    /// Raise the target app again so the user lands back where they typed.
    fn bridge_refocus(app_name: &str) {
        let script = r#"on run argv
  tell application "System Events"
    try
      set frontmost of first application process whose name is (item 1 of argv) to true
    end try
  end tell
end run"#;
        Command::new("osascript")
            .arg("-e")
            .arg(script)
            .arg(app_name)
            .status()
            .ok();
    }

    pub fn apply(req: &ApplyRequest) -> ApplyResult {
        let blocklist = Blocklist::default();
        let outcome = match blocklist.write_verdict(&format!("bridge-{}", req.app_name), &req.ax_role)
        {
            Verdict::Deny | Verdict::ReadOnly => ApplyOutcome::NotWritable,
            Verdict::Allow => {
                match bridge_read(&req.app_name) {
                    None => ApplyOutcome::NotWritable,
                    Some(current) => match plan_replacement(&current, req) {
                    Ok(new_value) => match bridge_write(&req.app_name, &new_value) {
                        Some(after) if verify_applied(&after, req) => {
                            if req.refocus {
                                bridge_refocus(&req.app_name);
                            }
                            ApplyOutcome::Applied
                        }
                        Some(_) => ApplyOutcome::NotWritable,
                        None => ApplyOutcome::NotWritable,
                    },
                    Err(PlanError::Stale) => ApplyOutcome::Stale,
                    Err(PlanError::SpanGone) => ApplyOutcome::SpanGone,
                        Err(PlanError::TooLarge) => ApplyOutcome::NotWritable,
                    },
                }
            }
        };
        ApplyResult {
            request: req.clone(),
            outcome,
        }
    }

    pub fn run() {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let reply = match serde_json::from_str::<ApplyRequest>(&line) {
                Ok(req) => serde_json::to_string(&apply(&req)).unwrap(),
                Err(e) => {
                    eprintln!("apply-fix: bad request: {e}");
                    continue;
                }
            };
            writeln!(out, "{reply}").ok();
            out.flush().ok();
        }
    }
}

#[cfg(target_os = "macos")]
fn main() {
    imp::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("apply-fix: write-back is macOS-only; nothing to do on this platform.");
}
