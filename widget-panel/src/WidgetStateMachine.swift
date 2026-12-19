// Pure widget state machine (no AppKit dependency; unit-testable in Swift on macOS).

import Foundation

/// Coordinates widget visibility, badge count, expanded card list, and
/// blocklist-driven Apply permissions.
struct WidgetStateMachine {
    static let readOnlyTooltip = "Apply needs the browser extension (coming in Sprint 4)"

    private(set) var state: WidgetState = .hidden
    private(set) var verdict: BlocklistVerdict = .deny
    private(set) var cards: [Card] = []
    private(set) var currentSnapshotId: String?
    private(set) var isPaused: Bool = false

    /// Whether the currently focused field may be observed at all.
    var watchableField: Bool {
        verdict != .deny && !isPaused
    }

    /// Whether the user can click Apply on cards (disabled for `.readOnly` web areas).
    var canApplyFixes: Bool {
        verdict == .allow && !isPaused
    }

    /// Tooltip displayed when Apply is disabled in `.readOnly` fields.
    var applyDisabledTooltip: String? {
        verdict == .readOnly ? Self.readOnlyTooltip : nil
    }

    /// Current suggestion count for badge rendering.
    var badgeCount: Int {
        switch state {
        case .hidden:
            return 0
        case .badge(let count):
            return count
        case .cards:
            return cards.count
        }
    }

    mutating func focusChanged(verdict: BlocklistVerdict, snapshotId: String? = nil) {
        self.verdict = verdict
        self.currentSnapshotId = snapshotId
        // Focus changed to a new field: clear stale suggestions and collapse any
        // open cards; Deny verdict hides instantly.
        self.cards = []
        self.state = .hidden
    }

    /// Convenience overload preserving the initial Sprint 1 stub signature.
    mutating func focusChanged(isWatchable: Bool) {
        focusChanged(verdict: isWatchable ? .allow : .deny, snapshotId: nil)
    }

    /// Called on `Blurred` or when the focused field loses focus.
    mutating func focusLost() {
        verdict = .deny
        currentSnapshotId = nil
        cards = []
        state = .hidden
    }

    mutating func suggestionCountChanged(_ n: Int) {
        guard watchableField else {
            state = .hidden
            return
        }
        if n <= 0 {
            state = .hidden
        } else if case .cards = state {
            // Stay expanded while live counts update, unless count dropped to 0.
            state = .cards
        } else {
            state = .badge(count: n)
        }
    }

    mutating func suggestionsUpdated(_ newCards: [Card], snapshotId: String? = nil) {
        if let snapshotId {
            currentSnapshotId = snapshotId
        }
        cards = newCards
        guard watchableField else {
            state = .hidden
            return
        }
        if newCards.isEmpty {
            state = .hidden
        } else if case .cards = state {
            state = .cards
        } else {
            state = .badge(count: newCards.count)
        }
    }

    /// Expands badge -> cards or collapses cards -> badge.
    mutating func toggledExpand() {
        guard watchableField else {
            state = .hidden
            return
        }
        switch state {
        case .hidden:
            return
        case .badge(let count):
            if count > 0 || !cards.isEmpty {
                state = .cards
            }
        case .cards:
            collapse()
        }
    }

    /// Collapses expanded cards back into the pill badge (e.g. Esc key).
    mutating func collapse() {
        guard watchableField else {
            state = .hidden
            return
        }
        guard case .cards = state else { return }
        state = cards.isEmpty ? .hidden : .badge(count: cards.count)
    }

    /// Builds an `ApplyRequest` if fixes are permitted for the current field.
    /// Returns `nil` for `.readOnly` or `.deny` verdicts.
    func requestApply(suggestionId: String) -> ApplyRequest? {
        guard canApplyFixes else { return nil }
        return ApplyRequest(
            snapshot_id: currentSnapshotId ?? "",
            suggestion_id: suggestionId
        )
    }

    /// Reserved for Sprint 5 menu-bar status item pause toggle.
    mutating func setPaused(_ paused: Bool) {
        isPaused = paused
        if paused {
            state = .hidden
        } else if !cards.isEmpty && verdict != .deny {
            state = .badge(count: cards.count)
        }
    }
}
