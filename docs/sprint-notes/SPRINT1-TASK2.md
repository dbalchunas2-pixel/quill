# SPRINT 1 TASK 2: implement the widget panel Swift helper

Read SPRINT1-SPEC.md and widget-panel/SPEC.md in this repo first.

Scope: fill in widget-panel/src/ to a COMPLETE, compilable-in-principle
implementation. Swift is NOT installed on this Linux box - do not attempt
to compile. Write production-quality Swift with every non-trivial decision
annotated `// MAC-COMPILE:` where behavior could differ.

1. **widget-panel/src/WidgetPanel.swift** - full QuillWidgetPanel:
   - NSPanel borderless + .nonactivatingPanel, floating level,
     canJoinAllSpaces; clicking NEVER activates the target app.
   - dock(toFieldFrame:): AX top-left coords -> AppKit bottom-left
     (y = screenHeight - axFrame.maxY), position panel top-right of field
     + 8pt offset, clamp to visible frame of the target screen.
   - Visual: ~44pt rounded pill (badge state) with NSVisualEffectView,
     issue-count label; expand animation 150ms to a card list (max 5
     cards, scrollable). Colors: match the suggestion taxonomy in
     SPRINT1-SPEC.md (correctness red, clarity blue, engagement green,
     voice-drift purple).
   - Expand/collapse on click; Esc collapses; hide on focus loss.
2. **widget-panel/src/SocketServer.swift** - the IPC half: Unix domain
   socket server at ~/Library/Application Support/Quill/widget.sock,
   length-prefixed JSON frames. Message types (mirror the serde protocol
   in quill-everywhere-common/src/protocol.rs - read the FieldSnapshot
   struct and use ITS field names in the JSON): FocusChanged, Count(n),
   Suggestions([Card]), ApplyRequest. Client of the app-side command path:
   ApplyRequest { snapshot_id, suggestion_id }.
3. **widget-panel/src/WidgetStateMachine.swift** - extend the existing
   state machine: Deny verdict hides instantly; ReadOnly shows cards with
   Apply disabled + tooltip text 'Apply needs the browser extension (coming
   in Sprint 4)'.
4. **widget-panel/src/main.swift** - tiny NSApplication lifecycle that runs
   the socket server + panel. No xib/storyboard.
5. **widget-panel/BUILD-MAC.md** - exact Mac build steps: swiftc invocation
   (or a minimal Package.swift with a single executable target), codesign
   ad-hoc for now, and the Info.plist bits needed for a background
   LSUIElement helper (LSUIElement true so no Dock icon).

Definition of done: all Swift files written, BUILD-MAC.md complete, and a
short SUMMARY section appended to this file listing each file and its
responsibilities. Do NOT touch watcher-v2 or anything else.

## SUMMARY

- **`widget-panel/src/WidgetState.swift`** — Pure Foundation value types shared across the helper (`WidgetState`, `BlocklistVerdict`, `SuggestionCategory`, `PanelFix`, `Card`, `ApplyRequest`), with serde-compatible `Codable` decoding for suggestion taxonomy and fallback IDs.
- **`widget-panel/src/WidgetStateMachine.swift`** — Pure, unit-testable `WidgetStateMachine` governing transitions between `.hidden`, `.badge(count:)`, and `.cards`: `Deny` verdicts hide immediately, `ReadOnly` verdicts render cards with Apply disabled and the tooltip `"Apply needs the browser extension (coming in Sprint 4)"`, plus collapse/focus-loss and Sprint 5 pause support.
- **`widget-panel/src/WidgetPanel.swift`** — Non-activating floating `NSPanel` (`QuillWidgetPanel`) using `.borderless` + `.nonactivatingPanel`, `.canJoinAllSpaces`, `NSVisualEffectView` 44pt pill badge, 150ms expand/collapse animation to a scrollable card list (max 5 visible cards) with taxonomy colors (red/blue/green/purple), AX-to-AppKit coordinate docking (`y = screenHeight - axFrame.maxY`, top-right + 8pt offset, clamped to `visibleFrame`), click toggle, `Esc` collapse, and focus-loss hiding.
- **`widget-panel/src/SocketServer.swift`** — POSIX Unix domain socket server at `~/Library/Application Support/Quill/widget.sock` using 4-byte big-endian length-prefixed JSON frames; mirrors `quill-everywhere-common/src/protocol.rs` (`FieldRole`, `FieldSnapshot` exact field names) and handles `FocusChanged`, `Blurred`, `Count(n)`, `Suggestions`, outbound `ApplyRequest { snapshot_id, suggestion_id }`, and reserved Sprint 5 menu-bar messages (`SetPaused`, `SetAppEnabled`, `StatusPing`/`StatusPong`).
- **`widget-panel/src/main.swift`** — Programmatic `NSApplication` accessory lifecycle (`QuillAppDelegate`) with no xib/storyboard, wiring `SocketServer`, `WidgetStateMachine`, `QuillWidgetPanel`, `NSWorkspace` focus-loss detection, and `SIGINT`/`SIGTERM` cleanup.
- **`widget-panel/BUILD-MAC.md`** — Exact macOS `swiftc` (and optional SwiftPM) build instructions, `LSUIElement` `Info.plist`, ad-hoc `codesign` commands, and Unix socket smoke-test script.
