# Widget panel spec (Sprint 1, E4)

- Standalone AppKit helper process (NOT a Tauri window - Tauri windows
  activate the host app). Unix socket: ~/Library/Application Support/
  Quill/widget.sock, length-prefixed JSON, same serde protocol types.
- Docking: focused element AXFrame -> panel top-right + 8pt, reposition on
  Focus events only.
- Interaction: click badge -> expand cards; click card -> ApplyRequest via
  the existing quill-gui -> apply-fix path (process-by-name already handles
  focus); Esc / focus change -> collapse.
- Blocklist: hidden on Deny verdicts (secure/terminal); on ReadOnly (web
  areas) shows with Apply disabled + tooltip pointing at the browser
  extension (Sprint 4).
- Reserve socket message types now for the menu-bar status item (pause,
  per-app toggles - Sprint 5).
