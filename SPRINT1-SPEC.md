# Sprint 1 spec: THE FEEL (event-driven watcher + widget)

Problem: E1 watcher = 250ms osascript spawn loop (CPU-heavy, feels heavy);
GUI panel steals focus; no floating widget (the Grammarly feel).

## Deliverable 1: watcher-v2 (Rust crate for the ~/quill workspace)
Three-layer backend, contract-identical stdout to watcher-poc:
  1. AXObserver native (per-app observers, dedicated CFRunLoop thread).
     First AX denial (-25204) => PERMANENT fallback to layer 2.
  2. osascript/System Events bridge (proven E1 path) with ADAPTIVE
     interval: 250ms typing, 1000ms idle. ~80% fewer spawns.
  3. 1s safety poll, change-only, skipped 5s after any native event.
Plus: Coalescer (80ms burst window; Focus emits immediately; Focus > Edit >
Heartbeat), FocusTracker (secure/terminal never watched; web areas
watched ReadOnly), 5s heartbeat so the GUI shows the active backend.

## Deliverable 2: widget-panel (Swift helper, see widget-panel/SPEC.md)

## Acceptance
- [ ] Near-idle CPU when not typing; <2% while typing
- [ ] Widget follows focus across Notes/TextEdit/Electron, never steals focus
- [ ] live-check pipeline consumes watcher-v2 output unchanged
- [ ] Blocklist verdicts still honored (terminals/secure fields)
- [ ] cargo test + clippy clean on Mac; existing 24 tests still green

## Sequencing
Bridge backend + coalescer land FIRST (pure win, no TCC risk). AXObserver
is the stretch goal. Widget helper is independent of both and can be built
in parallel against the existing watcher output.
