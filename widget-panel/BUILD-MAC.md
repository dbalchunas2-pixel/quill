# Building `widget-panel` on macOS

The Swift helper (`QuillWidget`) is a standalone macOS AppKit `LSUIElement` process with no xib/storyboard and zero third-party dependencies.

## Prerequisites

- macOS 13.0+ (Apple Silicon or Intel)
- Xcode Command Line Tools (`xcode-select --install`, Swift 5.9+)
- Accessibility permission granted to the terminal / built `.app` bundle in **System Settings → Privacy & Security → Accessibility** (required for the global `Esc` monitor while focus stays in the host editor; `watcher-v2` already requires this permission).

## 1. Create the `.app` bundle & compile with `swiftc`

Run from the repository root (`~/quill`):

```bash
APP_DIR="widget-panel/build/QuillWidget.app"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

# Native architecture build (plain swiftc compiles main.swift as the top-level entry point)
swiftc \
  -O \
  widget-panel/src/WidgetState.swift \
  widget-panel/src/WidgetStateMachine.swift \
  widget-panel/src/WidgetPanel.swift \
  widget-panel/src/SocketServer.swift \
  widget-panel/src/main.swift \
  -framework AppKit \
  -framework Foundation \
  -framework QuartzCore \
  -framework CoreGraphics \
  -o "$APP_DIR/Contents/MacOS/QuillWidget"
```

> **Note:** `main.swift` uses top-level entry-point statements (`NSApplication.shared` / `app.run()`), so do **not** pass `-parse-as-library`.

### Optional: Universal Binary (`arm64` + `x86_64`)

```bash
swiftc -O -target arm64-apple-macos13.0 widget-panel/src/*.swift \
  -framework AppKit -framework Foundation -framework QuartzCore -framework CoreGraphics \
  -o /tmp/QuillWidget-arm64

swiftc -O -target x86_64-apple-macos13.0 widget-panel/src/*.swift \
  -framework AppKit -framework Foundation -framework QuartzCore -framework CoreGraphics \
  -o /tmp/QuillWidget-x86_64

lipo -create /tmp/QuillWidget-arm64 /tmp/QuillWidget-x86_64 \
  -output "$APP_DIR/Contents/MacOS/QuillWidget"
```

### Alternative: Minimal `Package.swift` (SwiftPM)

If you prefer `swift build` / `swift test` in `widget-panel/`:

```swift
// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "QuillWidget",
    platforms: [.macOS(.v13)],
    targets: [
        .executableTarget(
            name: "QuillWidget",
            path: "src"
        )
    ]
)
```

Then build with `swift build -c release` inside `widget-panel/` and copy `.build/release/QuillWidget` into `$APP_DIR/Contents/MacOS/QuillWidget`.

## 2. `Info.plist` (Background `LSUIElement` Helper)

Write `$APP_DIR/Contents/Info.plist`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN"
  "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>QuillWidget</string>
  <key>CFBundleIdentifier</key>
  <string>com.quill.widget-panel</string>
  <key>CFBundleName</key>
  <string>QuillWidget</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>LSUIElement</key>
  <true/>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSPrincipalClass</key>
  <string>NSApplication</string>
</dict>
</plist>
```

`LSUIElement = true` keeps the helper out of the Dock and `Cmd+Tab` app switcher; `main.swift` also calls `app.setActivationPolicy(.accessory)` so running the bare binary directly behaves identically.

## 3. Ad-hoc Code Signing

```bash
codesign --force --deep --sign - "$APP_DIR"
codesign --verify --verbose=2 "$APP_DIR"
```

(When notarizing for distribution later, replace `-` with a Developer ID Application certificate and add `--options runtime`.)

## 4. Launch & Smoke Test

Launch the helper:

```bash
open "$APP_DIR"
# Or run in foreground to see stderr diagnostics:
"$APP_DIR/Contents/MacOS/QuillWidget"
```

Verify the Unix domain socket exists:

```bash
ls -la "$HOME/Library/Application Support/Quill/widget.sock"
```

Send a length-prefixed JSON `FocusChanged` + `Suggestions` test sequence (4-byte big-endian `UInt32` length header):

```bash
python3 - <<'PY'
import json, os, socket, struct

sock_path = os.path.expanduser("~/Library/Application Support/Quill/widget.sock")
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.connect(sock_path)

def send(msg):
    data = json.dumps(msg).encode("utf-8")
    s.sendall(struct.pack(">I", len(data)) + data)

send({
    "FocusChanged": {
        "snapshot_id": "snap-1",
        "ax_frame": {"x": 200, "y": 200, "width": 480, "height": 180},
        "verdict": "Allow",
        "snapshot": {
            "app_id": "com.apple.TextEdit",
            "app_name": "TextEdit",
            "role": "Text",
            "ax_role": "AXTextArea",
            "text": "This is a test.",
            "selection": [0, 4],
        },
    }
})
send({
    "Suggestions": {
        "snapshot_id": "snap-1",
        "cards": [
            {
                "suggestion_id": "s1",
                "rule_id": "passive-voice",
                "message": "Consider active voice for stronger clarity.",
                "char_start": 0,
                "char_end": 4,
                "fixes": [{"value": "Active"}],
                "category": "clarity",
            }
        ],
    }
})
PY
```

Expected checks on macOS:
1. No Dock icon appears.
2. Floating `~44pt` rounded pill appears 8pt to the right of the top-right corner of `(200, 200, 480, 180)` (clamped to screen `visibleFrame`).
3. Clicking the pill expands the card list in `150ms` **without** deactivating TextEdit or stealing text cursor focus.
4. Pressing `Esc` collapses the card list back to the pill; switching apps hides the widget.
5. Sending `"verdict": "ReadOnly"` disables the **Apply** button with tooltip `"Apply needs the browser extension (coming in Sprint 4)"`; sending `"verdict": "Deny"` hides the panel immediately.
