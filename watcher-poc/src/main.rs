//! E1 watcher POC. Polls the system-wide focused element every 250ms,
//! maps it to a FieldSnapshot, runs the blocklist, and prints events to
//! stdout as JSON lines. Proves E1: we can see what David types anywhere.

use quill_everywhere_common::blocklist::Verdict;
use quill_everywhere_common::{Blocklist, FieldSnapshot, WatcherEvent};
use std::time::Duration;

#[cfg(target_os = "macos")]
mod platform {
    use accessibility::{AXAttribute, AXUIElement, AXUIElementAttributes};
    use core_foundation::base::TCFType;
    use core_foundation::base::CFType;
    use core_foundation::string::CFString;
    use quill_everywhere_common::{FieldRole, FieldSnapshot};
    use std::process::Command;

    extern "C" {
        fn AXUIElementGetPid(element: *mut std::ffi::c_void, pid: *mut i32) -> i32;
    }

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

    fn focused_element() -> Option<AXUIElement> {
        let system = AXUIElement::system_wide();
        let focused_attr =
            AXAttribute::<CFType>::new(&CFString::from_static_string("AXFocusedUIElement"));
        let focused: CFType = system.attribute(&focused_attr).ok()?;
        focused.downcast::<AXUIElement>().ok()
    }

    pub fn poll_focused() -> Option<FieldSnapshot> {
        let focused = focused_element()?;
        let ax_role: String = focused
            .attribute(&AXAttribute::<CFString>::role())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let text: String = focused
            .attribute(&AXAttribute::<CFType>::value())
            .ok()
            .and_then(|v| v.downcast::<CFString>().ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let mut pid: i32 = 0;
        unsafe { AXUIElementGetPid(focused.as_concrete_TypeRef() as *mut std::ffi::c_void, &mut pid) };
        Some(FieldSnapshot {
            app_id: format!("pid-{pid}"),
            app_name: app_name_for_pid(pid),
            role: FieldRole::from_ax(&ax_role),
            ax_role,
            text,
            selection: None,
        })
    }
}

#[cfg(target_os = "macos")]
fn main() {
    let blocklist = Blocklist::default();
    let mut last_text = String::new();
    let mut last_role = String::new();
    let mut seq: u64 = 0;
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
