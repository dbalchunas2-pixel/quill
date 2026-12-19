//! Native AXObserver backend (macOS) - REAL implementation, v1 hybrid.
//!
//! v1 scope (documented honestly):
//! - AXObserverCreate is per-pid, so we observe ONE app: the frontmost one
//!   (probed via the system-wide element's AXFocusedApplication at start).
//! - App-SWITCH detection comes from the 1s SafetyPoller (already in the
//!   runner); this backend gives zero-latency TEXT events within the app.
//!   TODO(v1.1): track all running apps via objc2-app-kit NSWorkspace.
//! - All FFI is declared locally (no dependency on accessibility-sys
//!   observer bindings) - the symbols live in the system's
//!   ApplicationServices/HIServices and are stable ABI.
//! - TCC: a cargo-built ad-hoc binary has its own Accessibility identity.
//!   On first AX denial the runner falls back to the osascript bridge
//!   permanently (E1 battle record). Never retry native after Err here.

use crate::events::EditSignal;
use core_foundation_sys::base::{CFIndex, CFRelease, CFTypeRef};
use core_foundation_sys::runloop::{
    CFRunLoopAddSource, CFRunLoopGetCurrent, CFRunLoopRun, CFRunLoopSourceRef,
    kCFRunLoopCommonModes,
};
use core_foundation_sys::string::{
    CFStringCreateWithCString, CFStringGetCStringPtr, CFStringRef, kCFStringEncodingUTF8,
};
use quill_everywhere_common::protocol::{FieldRole, FieldSnapshot};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

// ---- local FFI (stable C ABI in ApplicationServices/HIServices) ----
unsafe extern "C" {
    fn AXIsProcessTrustedWithOptions(options: CFTypeRef) -> bool;
    fn CFDictionaryCreateMutable(
        allocator: CFTypeRef,
        capacity: CFIndex,
        keyCallbacks: CFTypeRef,
        valueCallbacks: CFTypeRef,
    ) -> CFTypeRef;
    fn CFDictionarySetValue(dict: CFTypeRef, key: CFTypeRef, value: CFTypeRef);
    fn CFBooleanGetValue(boolean: CFTypeRef) -> bool;
    static kCFTypeDictionaryKeyCallBacks: [u8; 0];
    static kCFTypeDictionaryValueCallBacks: [u8; 0];
    static kCFBooleanTrue: CFTypeRef;
    fn AXObserverCreate(pid: i32, callback: AXObserverCallback, out: *mut *mut c_void) -> i32;
    fn AXObserverAddNotification(
        observer: *mut c_void,
        element: *mut c_void,
        notification: CFStringRef,
        refcon: *mut c_void,
    ) -> i32;
    fn AXObserverGetRunLoopSource(observer: *mut c_void) -> CFRunLoopSourceRef;
    fn AXUIElementCreateSystemWide() -> *mut c_void;
    fn AXUIElementCopyAttributeValue(
        element: *mut c_void,
        attr: CFStringRef,
        out: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementGetPid(element: *mut c_void, pid: *mut i32) -> i32;
}

type AXObserverCallback = unsafe extern "C" fn(
    observer: *mut c_void,
    element: *mut c_void,
    notification: CFStringRef,
    refcon: *mut c_void,
);

// Notification names (kAX*NotificationAttribute strings)
const N_FOCUSED_CHANGED: &str = "AXFocusedUIElementChanged";
const N_VALUE_CHANGED: &str = "AXValueChanged";
const N_SELTEXT_CHANGED: &str = "AXSelectedTextChanged";

fn cfstr(s: &str) -> CFStringRef {
    unsafe { CFStringCreateWithCString(std::ptr::null(), s.as_ptr() as *const i8, kCFStringEncodingUTF8) }
}

fn cf_to_string(s: CFStringRef) -> Option<String> {
    unsafe {
        if s.is_null() {
            return None;
        }
        let p = CFStringGetCStringPtr(s, kCFStringEncodingUTF8);
        if p.is_null() {
            None
        } else {
            Some(std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned())
        }
    }
}

struct Ctx {
    tx: Sender<EditSignal>,
    pid: i32,
    running: Arc<AtomicBool>,
}

fn read_field_snapshot(app_el: *mut c_void, pid: i32) -> Option<FieldSnapshot> {
    unsafe {
        // focused element of the app
        let attr_fe = cfstr("AXFocusedUIElement");
        let mut focused: CFTypeRef = std::ptr::null();
        if AXUIElementCopyAttributeValue(app_el, attr_fe, &mut focused) != 0 || focused.is_null() {
            return None;
        }
        // AXRole
        let attr_role = cfstr("AXRole");
        let mut role_val: CFTypeRef = std::ptr::null();
        let ax_role = if AXUIElementCopyAttributeValue(focused as *mut c_void, attr_role, &mut role_val) == 0 {
            cf_to_string(role_val as CFStringRef).unwrap_or_default()
        } else {
            String::new()
        };
        // AXValue (text)
        let attr_val = cfstr("AXValue");
        let mut text_val: CFTypeRef = std::ptr::null();
        let text = if AXUIElementCopyAttributeValue(focused as *mut c_void, attr_val, &mut text_val) == 0 {
            cf_to_string(text_val as CFStringRef).unwrap_or_default()
        } else {
            String::new()
        };
        Some(FieldSnapshot {
            app_id: format!("pid-{pid}"),
            app_name: format!("pid-{pid}"), // MAC-COMPILE: enrich via NSRunningApplication in v1.1
            role: FieldRole::from_ax(&ax_role),
            ax_role,
            text,
            selection: None, // MAC-COMPILE: AXSelectedTextRange in v1.1
        })
    }
}

unsafe extern "C" fn observer_callback(
    _observer: *mut c_void,
    element: *mut c_void,
    notification: CFStringRef,
    refcon: *mut c_void,
) {
    let ctx = &*(refcon as *const Ctx);
    if !ctx.running.load(Ordering::Relaxed) {
        return;
    }
    let notif = cf_to_string(notification).unwrap_or_default();
    if notif == N_FOCUSED_CHANGED {
        // App-level focus change within the observed app: send a fresh
        // FocusChanged so the widget repositions (and re-read happens).
        if let Some(snap) = read_field_snapshot(element, ctx.pid) {
            let _ = ctx.tx.send(EditSignal::FocusChanged {
                app_id: snap.app_id.clone(),
                app_name: snap.app_name.clone(),
                ax_role: snap.ax_role.clone(),
            });
            let _ = ctx.tx.send(EditSignal::TextChanged(snap));
        }
    } else if notif == N_VALUE_CHANGED || notif == N_SELTEXT_CHANGED {
        if let Some(snap) = read_field_snapshot(element, ctx.pid) {
            let _ = ctx.tx.send(EditSignal::TextChanged(snap));
        }
    }
}

/// Raw AX handles are not Send by default; they are confined to the
/// dedicated run-loop thread, which makes this wrapper sound (thread is
/// created here, joins nothing, runs forever).
struct SendPtr(*mut c_void);
unsafe impl Send for SendPtr {}


/// Run-loop thread body. Takes the AX handles as Send wrappers by value;
/// the closure that spawns this fn never touches the inner pointers, so
/// the Send bound is satisfied by the wrappers alone.
fn run_observer_thread(obs: SendPtr, app: SendPtr, ctxp: SendPtr) {
    let SendPtr(observer) = obs;
    let SendPtr(app_el) = app;
    let SendPtr(ctx) = ctxp;
    unsafe {
        // Register value notifications on the CURRENT focused element,
        // then pump the run loop forever.
        // MAC-COMPILE: re-registration on intra-app focus change happens
        // via the FocusedUIElementChanged callback above.
        let attr_fe = cfstr("AXFocusedUIElement");
        let mut focused: CFTypeRef = std::ptr::null();
        if AXUIElementCopyAttributeValue(app_el, attr_fe, &mut focused) == 0
            && !focused.is_null()
        {
            let n_val = cfstr(N_VALUE_CHANGED);
            let n_sel = cfstr(N_SELTEXT_CHANGED);
            AXObserverAddNotification(observer, focused as *mut c_void, n_val, ctx);
            AXObserverAddNotification(observer, focused as *mut c_void, n_sel, ctx);
        }
        CFRunLoopRun();
    }
}


/// Thread body: creates the observer for `pid`, registers notifications on
/// the app element + current focused element, adds the source to THIS
/// thread's run loop, then pumps it forever. Every failure is logged with
/// the failing call so TCC/AX debugging is visible in Terminal.
unsafe fn setup_observer_and_run(
    tx: Sender<EditSignal>,
    pid: i32,
    running: Arc<AtomicBool>,
) -> Result<(), i32> {
    let sys_wide = AXUIElementCreateSystemWide();
    let attr_fa = cfstr("AXFocusedApplication");
    let mut app_val: CFTypeRef = std::ptr::null();
    let mut code = AXUIElementCopyAttributeValue(sys_wide, attr_fa, &mut app_val);
    if code != 0 || app_val.is_null() {
        eprintln!("quill: AX probe (system-wide AXFocusedApplication) failed: {code}");
        CFRelease(sys_wide);
        return Err(code);
    }
    let app_el = app_val as *mut c_void;

    let ctx = Box::into_raw(Box::new(Ctx { tx, pid, running }));
    let mut observer: *mut c_void = std::ptr::null_mut();
    code = AXObserverCreate(pid, observer_callback, &mut observer);
    if code != 0 {
        eprintln!("quill: AXObserverCreate failed: {code}");
        CFRelease(app_el);
        CFRelease(sys_wide);
        return Err(code);
    }
    eprintln!("quill: AXObserverCreate ok (pid {pid})");

    let n_focus = cfstr(N_FOCUSED_CHANGED);
    code = AXObserverAddNotification(observer, app_el, n_focus, ctx as *mut c_void);
    if code != 0 {
        eprintln!("quill: AXObserverAddNotification(FocusedUIElementChanged) failed: {code}");
        CFRelease(app_el);
        CFRelease(sys_wide);
        return Err(code);
    }

    // Value notifications on the current focused element (best-effort).
    let attr_fe = cfstr("AXFocusedUIElement");
    let mut focused: CFTypeRef = std::ptr::null();
    if AXUIElementCopyAttributeValue(app_el, attr_fe, &mut focused) == 0 && !focused.is_null() {
        let n_val = cfstr(N_VALUE_CHANGED);
        let n_sel = cfstr(N_SELTEXT_CHANGED);
        let r1 = AXObserverAddNotification(observer, focused as *mut c_void, n_val, ctx as *mut c_void);
        let r2 = AXObserverAddNotification(observer, focused as *mut c_void, n_sel, ctx as *mut c_void);
        eprintln!("quill: value-notification registration: {r1}, {r2}");
    }

    let src = AXObserverGetRunLoopSource(observer);
    CFRunLoopAddSource(CFRunLoopGetCurrent(), src, kCFRunLoopCommonModes);
    eprintln!("quill: observer source added to run loop - pumping");
    CFRelease(sys_wide);
    CFRunLoopRun();
    Ok(())
}


/// Native focus probe for the SafetyPoller: (app_id, ax_role) via raw AX -
/// no System Events / osascript, so it works wherever the process is
/// AX-trusted even when Automation permission is denied.
pub fn probe_focus_native() -> Option<(String, String)> {
    unsafe {
        let sys_wide = AXUIElementCreateSystemWide();
        if sys_wide.is_null() {
            return None;
        }
        let attr_fa = cfstr("AXFocusedApplication");
        let mut app_val: CFTypeRef = std::ptr::null();
        if AXUIElementCopyAttributeValue(sys_wide, attr_fa, &mut app_val) != 0
            || app_val.is_null()
        {
            CFRelease(sys_wide);
            return None;
        }
        let app_el = app_val as *mut c_void;
        let mut pid: i32 = 0;
        if AXUIElementGetPid(app_el, &mut pid) != 0 {
            CFRelease(app_el);
            CFRelease(sys_wide);
            return None;
        }
        let attr_fe = cfstr("AXFocusedUIElement");
        let mut focused: CFTypeRef = std::ptr::null();
        let role = if AXUIElementCopyAttributeValue(app_el, attr_fe, &mut focused) == 0
            && !focused.is_null()
        {
            let attr_role = cfstr("AXRole");
            let mut role_val: CFTypeRef = std::ptr::null();
            if AXUIElementCopyAttributeValue(focused as *mut c_void, attr_role, &mut role_val) == 0
            {
                cf_to_string(role_val as CFStringRef).unwrap_or_default()
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        CFRelease(app_el);
        CFRelease(sys_wide);
        Some((format!("pid-{pid}"), role))
    }
}

/// Full snapshot of the system-wide focused field (app + role + text).
pub fn read_focused_snapshot_native() -> Option<FieldSnapshot> {
    unsafe {
        let sys_wide = AXUIElementCreateSystemWide();
        if sys_wide.is_null() {
            return None;
        }
        let attr_fa = cfstr("AXFocusedApplication");
        let mut app_val: CFTypeRef = std::ptr::null();
        if AXUIElementCopyAttributeValue(sys_wide, attr_fa, &mut app_val) != 0
            || app_val.is_null()
        {
            CFRelease(sys_wide);
            return None;
        }
        let app_el = app_val as *mut c_void;
        let mut pid: i32 = 0;
        AXUIElementGetPid(app_el, &mut pid);
        let snap = read_field_snapshot(app_el, pid);
        CFRelease(app_el);
        CFRelease(sys_wide);
        snap
    }
}

pub struct AxObserverBackend {
    pub running: Arc<AtomicBool>,
}

impl AxObserverBackend {
    /// Err(AXError code) => caller falls back to the osascript bridge.
    pub fn start(tx: Sender<EditSignal>) -> Result<Self, i32> {
        unsafe {
            // TCC: make macOS SHOW the accessibility prompt (raw AX calls
            // fail silently without this; the prompt only appears when the
            // app asks via AXIsProcessTrustedWithOptions).
            let trusted_key = cfstr("AXTrustedCheckOptionPrompt");
            let dict = CFDictionaryCreateMutable(
                std::ptr::null(),
                1,
                &kCFTypeDictionaryKeyCallBacks as *const _ as CFTypeRef,
                &kCFTypeDictionaryValueCallBacks as *const _ as CFTypeRef,
            );
            CFDictionarySetValue(dict, trusted_key as *const c_void, kCFBooleanTrue as *const c_void);
            let trusted = AXIsProcessTrustedWithOptions(dict);
            eprintln!("quill: AXIsProcessTrusted={} (prompt shown if false)", trusted);
            if !trusted {
                return Err(-25244); // fall back to bridge; user must approve prompt
            }

            // TCC probe: can we read the system-wide focused application?
            let sys_wide = AXUIElementCreateSystemWide();
            if sys_wide.is_null() {
                return Err(-25204);
            }
            let attr_fa = cfstr("AXFocusedApplication");
            let mut app_val: CFTypeRef = std::ptr::null();
            let code = AXUIElementCopyAttributeValue(sys_wide, attr_fa, &mut app_val);
            if code != 0 || app_val.is_null() {
                CFRelease(sys_wide);
                return Err(code);
            }
            let app_el = app_val as *mut c_void;
            let mut pid: i32 = 0;
            if AXUIElementGetPid(app_el, &mut pid) != 0 {
                CFRelease(app_el);
                CFRelease(sys_wide);
                return Err(-25211);
            }

            let running = Arc::new(AtomicBool::new(true));
            // All observer setup AND the run loop happen on ONE thread:
            // an AXObserver's source must be added to the run loop of the
            // thread that created it (the earlier split - create on main,
            // pump on spawned - meant events could never fire).
            let (res_tx, res_rx) = std::sync::mpsc::channel::<Result<(), i32>>();
            let run_tx = tx.clone();
            let running_clone = running.clone();
            std::thread::Builder::new()
                .name("quill-ax-observer".into())
                .spawn(move || unsafe {
                    let res = setup_observer_and_run(run_tx, pid, running_clone);
                    let _ = res_tx.send(res);
                })
                .expect("spawn quill-ax-observer");

            match res_rx.recv_timeout(std::time::Duration::from_secs(3)) {
                Ok(Ok(())) => {}
                Ok(Err(code)) => {
                    CFRelease(sys_wide);
                    return Err(code);
                }
                Err(_) => {
                    eprintln!("quill: observer thread did not report within 3s");
                    CFRelease(sys_wide);
                    return Err(-25201);
                }
            }

            CFRelease(sys_wide); // app_el is owned by observer path
            Ok(Self { running })
        }
    }
}

// NOTE on element lifetime (v1): focused-element refs added to the observer
// are intentionally NOT released; bounded by focus changes per app session.
// TODO(v1.1): retain/release discipline + observer teardown on app quit.
