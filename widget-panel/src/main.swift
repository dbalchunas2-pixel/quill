// Standalone NSApplication lifecycle for the Quill floating widget helper.
// No xib/storyboard; runs as an accessory (LSUIElement) process hosting the
// Unix socket IPC server and non-activating QuillWidgetPanel.

import AppKit
import Foundation

final class QuillAppDelegate: NSObject, NSApplicationDelegate {
    private let panel = QuillWidgetPanel()
    private let server = SocketServer()
    private var stateMachine = WidgetStateMachine()

    private var currentAppId: String?
    private var disabledApps: Set<String> = []
    private var signalSources: [DispatchSourceSignal] = []

    func applicationDidFinishLaunching(_ notification: Notification) {
        wirePanelCallbacks()
        wireSocketServer()
        observeWorkspaceFocusChanges()
        installSignalHandlers()

        do {
            try server.start()
        } catch {
            // MAC-COMPILE: Log to stderr so LaunchAgent / terminal diagnostics
            // surface bind failures without popping a focus-stealing NSAlert.
            fputs("quill-widget: failed to start socket server: \(error.localizedDescription)\n", stderr)
            NSApp.terminate(nil)
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        NSWorkspace.shared.notificationCenter.removeObserver(self)
        server.stop()
    }

    // MARK: - Wiring

    private func wirePanelCallbacks() {
        panel.onToggleExpand = { [weak self] in
            guard let self else { return }
            self.stateMachine.toggledExpand()
            self.panel.render(stateMachine: self.stateMachine)
        }

        panel.onCollapse = { [weak self] in
            guard let self else { return }
            self.stateMachine.collapse()
            self.panel.render(stateMachine: self.stateMachine)
        }

        panel.onFocusLost = { [weak self] in
            guard let self else { return }
            self.currentAppId = nil
            self.stateMachine.focusLost()
            self.panel.render(stateMachine: self.stateMachine)
        }

        panel.onApplyCard = { [weak self] card in
            guard let self else { return }
            guard let request = self.stateMachine.requestApply(suggestionId: card.suggestion_id) else {
                return
            }
            self.server.send(.applyRequest(request))
        }
    }

    private func wireSocketServer() {
        server.onMessage = { [weak self] message in
            self?.handleSocketMessage(message)
        }
        server.onError = { error in
            fputs("quill-widget: socket decode error: \(error.localizedDescription)\n", stderr)
        }
    }

    private func handleSocketMessage(_ message: SocketMessage) {
        switch message {
        case .focusChanged(let payload):
            currentAppId = payload.snapshot.app_id
            let verdict: BlocklistVerdict = disabledApps.contains(payload.snapshot.app_id)
                ? .deny
                : payload.effectiveVerdict

            stateMachine.focusChanged(verdict: verdict, snapshotId: payload.snapshot_id)
            if verdict != .deny, let axFrame = payload.ax_frame {
                // Reposition only on Focus events (never mid-typing).
                panel.dock(toFieldFrame: axFrame.cgRect)
            }
            panel.render(stateMachine: stateMachine)

        case .changed(let snapshot):
            let verdict: BlocklistVerdict = disabledApps.contains(snapshot.app_id)
                ? .deny
                : snapshot.role.defaultVerdict
            if verdict == .deny {
                currentAppId = snapshot.app_id
                stateMachine.focusChanged(verdict: .deny, snapshotId: nil)
                panel.render(stateMachine: stateMachine)
                return
            }
            // Adopt focus state if an edit arrives before a Focus event,
            // without repositioning mid-typing (docking is Focus-only).
            if currentAppId != snapshot.app_id {
                currentAppId = snapshot.app_id
                stateMachine.focusChanged(verdict: verdict, snapshotId: nil)
                panel.render(stateMachine: stateMachine)
            }

        case .blurred:
            currentAppId = nil
            stateMachine.focusLost()
            panel.render(stateMachine: stateMachine)

        case .count(let n):
            stateMachine.suggestionCountChanged(n)
            panel.render(stateMachine: stateMachine)

        case .suggestions(let payload):
            stateMachine.suggestionsUpdated(payload.cards, snapshotId: payload.snapshot_id)
            panel.render(stateMachine: stateMachine)

        case .setPaused(let paused):
            stateMachine.setPaused(paused)
            panel.render(stateMachine: stateMachine)

        case .setAppEnabled(let toggle):
            if toggle.enabled {
                disabledApps.remove(toggle.app_id)
            } else {
                disabledApps.insert(toggle.app_id)
                if currentAppId == toggle.app_id {
                    stateMachine.focusChanged(verdict: .deny, snapshotId: nil)
                    panel.render(stateMachine: stateMachine)
                }
            }

        case .statusPing:
            let pong = StatusPongPayload(
                paused: stateMachine.isPaused,
                watchable: stateMachine.watchableField
            )
            server.send(.statusPong(pong))

        case .applyRequest, .statusPong:
            break
        }
    }

    // MARK: - Focus Loss & Process Lifecycle

    private func observeWorkspaceFocusChanges() {
        // MAC-COMPILE: Hide immediately when the user switches to a different
        // application, before the watcher's next FocusChanged/Blurred arrives.
        NSWorkspace.shared.notificationCenter.addObserver(
            self,
            selector: #selector(handleWorkspaceAppActivated(_:)),
            name: NSWorkspace.didActivateApplicationNotification,
            object: nil
        )
    }

    @objc private func handleWorkspaceAppActivated(_ notification: Notification) {
        guard let activated = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication,
              let trackedAppId = currentAppId else {
            return
        }
        // Match bundle ID (FocusChanged), process name (osascript bridge), or
        // pid-N (AXObserver) so activating the tracked app never hides the widget.
        let sameApp = (activated.bundleIdentifier == trackedAppId)
            || (activated.localizedName == trackedAppId)
            || ("pid-\(activated.processIdentifier)" == trackedAppId)
        guard !sameApp else {
            return
        }
        currentAppId = nil
        stateMachine.focusLost()
        panel.render(stateMachine: stateMachine)
    }

    private func installSignalHandlers() {
        for sig in [SIGINT, SIGTERM] {
            signal(sig, SIG_IGN)
            let source = DispatchSource.makeSignalSource(signal: sig, queue: .main)
            source.setEventHandler {
                NSApp.terminate(nil)
            }
            source.resume()
            signalSources.append(source)
        }
    }
}

// MARK: - Entry Point

// MAC-COMPILE: Top-level entry point in `main.swift` (do not add `@main` here,
// as Swift prohibits `@main` in `main.swift`). Setting `.accessory` mirrors
// `LSUIElement = true` even when launched as a bare binary during development.
let app = NSApplication.shared
let delegate = QuillAppDelegate()
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
