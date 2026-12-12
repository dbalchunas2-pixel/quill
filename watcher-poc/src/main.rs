//! E1 watcher POC. Polls the focused element every 250ms, maps it to a
//! FieldSnapshot, runs the blocklist, prints events as JSON lines.
//! Two paths: direct AX read (needs own TCC grant) and an osascript bridge
//! (System Events does the AX work with its own standing trust).

use quill_everywhere_common::blocklist::Verdict;
use quill_everywhere_common::{Blocklist, FieldSnapshot, WatcherEvent};
use std::time::Duration;

#[cfg(target_os = "macos")]
struct RawSnap {
    app_name: String,
    ax_role: String,
    text: String,
}

#[cfg(target_os = "macos")]
struct SpamGuard(std::sync::atomic::AtomicBool);

#[cfg(target_os = "macos")]
impl SpamGuard {
    fn suppress(&self) -> bool {
        self.0.swap(true, std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(target_os = "macos")]
static AX_SPAM: SpamGuard = SpamGuard(std::sync::atomic::AtomicBool::new(false));

#[cfg(target_os = "macos")]
mod platform {
    use quill_everywhere_common::{FieldRole, FieldSnapshot};
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};

    static DIRECT_FAILED: AtomicBool = AtomicBool::new(false);

    pub fn app_name_for_pid(pid: i32) -> String {
        if let Ok(out) = Command::new("lsappinfo")
            .args(["info", "-only", "name", &pid.to_string()])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let s = s.trim_matches('"').to_string();
            if !s.is_empty() {
                return s;
            }
        }
        format!("pid-{pid}")
    }

    mod direct {
        use accessibility::{AXAttribute, AXUIElement};
        use core_foundation::base::{CFType, TCFType};
        use core_foundation::string::CFString;

        extern "C" {
            fn AXUIElementGetPid(element: *mut std::ffi::c_void, pid: *mut i32) -> i32;
        }

        pub fn focused_snapshot() -> Option<crate::RawSnap> {
            let system = AXUIElement::system_wide();
            let focused_attr =
                AXAttribute::<CFType>::new(&CFString::from_static_string("AXFocusedUIElement"));
            let focused: CFType = match system.attribute(&focused_attr) {
                Ok(v) => v,
                Err(e) => {
                    if !crate::AX_SPAM.suppress() {
                        eprintln!("AX_ERROR: {e:?} - falling back to osascript bridge");
                    }
                    return None;
                }
            };
            let el = focused.downcast::<AXUIElement>()?;
            let ax_role: String = el
                .attribute(&AXAttribute::<()>::role())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let text: String = el
                .attribute(&AXAttribute::<()>::value())
                .ok()
                .and_then(|v| v.downcast_into::<CFString>())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let mut pid: i32 = 0;
            unsafe {
                AXUIElementGetPid(el.as_concrete_TypeRef() as *mut std::ffi::c_void, &mut pid)
            };
            Some(crate::RawSnap {
                app_name: super::app_name_for_pid(pid),
                ax_role,
                text,
            })
        }
    }

    const BRIDGE_SCRIPT: &str = r#"tell application "System Events"
  set fp to first application process whose frontmost is true
  set appname to name of fp
  try
    set fe to value of attribute "AXFocusedUIElement" of fp
    set r to value of attribute "AXRole" of fe
    set t to ""
    try
      set t to (value of fe) as string
    end try
    return appname & linefeed & r & linefeed & t
  on error errMsg
    return appname & linefeed & "?" & linefeed & ""
  end try
end tell"#;

    /// Polls via osascript/System Events. Works from ANY trust context because
    /// System Events (Apple-signed, standing AX trust) does the reading.
    fn bridge_snapshot() -> Option<FieldSnapshot> {
        let out = Command::new("osascript")
            .arg("-e")
            .arg(BRIDGE_SCRIPT)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout);
        let s = s.trim_end_matches('\n');
        let mut it = s.splitn(3, '\n');
        let app_name = it.next()?.trim().to_string();
        let ax_role = it.next().unwrap_or("?").trim().to_string();
        let text = it.next().unwrap_or("").to_string();
        if app_name.is_empty() || app_name == "System Events" {
            return None;
        }
        Some(FieldSnapshot {
            app_id: format!("bridge-{app_name}"),
            app_name,
            role: FieldRole::from_ax(&ax_role),
            ax_role,
            text,
            selection: None,
        })
    }

    pub fn poll_focused() -> Option<FieldSnapshot> {
        if DIRECT_FAILED.load(Ordering::Relaxed) {
            return bridge_snapshot();
        }
        let direct = direct::focused_snapshot().map(|raw| FieldSnapshot {
            app_id: format!("pid-app:{}", raw.app_name),
            app_name: raw.app_name,
            role: FieldRole::from_ax(&raw.ax_role),
            ax_role: raw.ax_role,
            text: raw.text,
            selection: None,
        });
        if direct.is_none() {
            DIRECT_FAILED.store(true, Ordering::Relaxed);
            eprintln!("WATCHER: direct AX unavailable, osascript bridge engaged");
            return bridge_snapshot();
        }
        direct
    }
}

#[cfg(target_os = "macos")]
fn main() {
    let blocklist = Blocklist::default();
    let mut last_text = String::new();
    let mut last_role = String::new();
    let mut seq: u64 = 0;
    let mut announced = false;
    println!("watcher-poc: polling focused element every 250ms (Ctrl-C to stop)");
    loop {
        if let Some(snap) = platform::poll_focused() {
            match blocklist.verdict(&snap.app_id, &snap.ax_role) {
                Verdict::Deny => {
                    let key = format!("DENIED:{}", snap.ax_role);
                    if last_role != key {
                        println!(
                            r#"{{"event":"blocked","app":"{}","role":"{}"}}"#,
                            snap.app_name, snap.ax_role
                        );
                        last_role = key;
                        last_text.clear();
                    }
                }
                _ => {
                    if !announced {
                        announced = true;
                        eprintln!(
                            "WATCHER_SEES: app={} role={} text_len={}",
                            snap.app_name,
                            snap.ax_role,
                            snap.text.len()
                        );
                    }
                    last_role = snap.ax_role.clone();
                    if snap.text != last_text {
                        seq += 1;
                        let ev = if last_text.is_empty() {
                            WatcherEvent::Focused(snap.clone())
                        } else {
                            WatcherEvent::Changed(snap.clone())
                        };
                        println!("{}", serde_json::to_string(&(seq, ev)).unwrap());
                        last_text = snap.text;
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("watcher-poc: AX watching is macOS-only; nothing to do on this platform.");
}
