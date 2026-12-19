# SPRINT 1 TASK: implement the adaptive bridge backend (watcher-v2)

Read SPRINT1-SPEC.md first for context. Your scope in THIS task:

1. **watcher-v2/src/bridge.rs** - implement OsascriptBridgeBackend fully:
   - The poll loop spawns osascript (macOS only) via std::process::Command;
     keep ALL macOS-specific code behind #[cfg(target_os = "macos")].
   - Extract the INTERVAL-DECISION logic into a pure, testable function:
     given (last_edit_instant, now, last_focus_role_was_watchable) -> next
     interval. Rules: 250ms while typing in a watchable field (edit seen <
     3s ago), 1000ms idle. Unit tests for both branches + the boundary.
   - The osascript script contract (from watcher-poc/src/main.rs - READ IT,
     port its script verbatim, including the guard that rejects
     'missing value' text reads from Finder): script prints appname, AXRole,
     and text; parse into EditSignal::FocusChanged / TextChanged(FieldSnapshot).
     Build FieldSnapshot per quill-everywhere-common/src/protocol.rs
     (FieldRole::from_ax for role; text/selection from the read).
2. **watcher-v2/src/poller.rs** - SafetyPoller: 1s change-only poll; skip
   when a native event arrived <5s ago. Pure decision logic testable.
3. **watcher-v2/src/runner.rs** - backend selection: try AXObserver (its
   start() currently returns Err placeholder -> bridge fallback engages,
   that is EXPECTED on Linux/for now); SafetyPoller always on; 5s
   BackendPing heartbeat. Wire coalescer -> stdout WatcherEvent lines.
4. **Compile + test on THIS Linux box**: cargo test -p watcher-v2 and
   cargo clippy -p watcher-v2 --all-targets must pass with zero warnings.
   Build env: PATH=/workspace/cargo/bin:$PATH RUSTUP_HOME=/workspace/rustup
   CARGO_HOME=/workspace/cargo.
5. Do NOT touch ax_observer.rs beyond what compiling requires (it is a
   Mac-side skeleton). Do NOT modify quill-everywhere-common, watcher-poc,
   or the GUI. macOS-only code paths must compile-clean under cfg gates but
   will only be compiled for real on the Mac - mark any untested-on-Linux
   spot with a `// MAC-COMPILE:` comment.

Definition of done: cargo test -p watcher-v2 green (your new interval/poller
unit tests included), clippy clean, existing 5 tests untouched and passing.
