// Pure widget state and shared suggestion/verdict models (no AppKit dependency;
// unit-testable in Swift on macOS).

import Foundation

/// Visual/state-machine mode of the floating Quill widget.
enum WidgetState: Equatable {
    case hidden
    case badge(count: Int)
    case cards
}

/// Mirrors `quill_everywhere_common::blocklist::Verdict`.
enum BlocklistVerdict: String, Codable, Equatable {
    case allow = "Allow"
    case readOnly = "ReadOnly"
    case deny = "Deny"
}

/// Suggestion taxonomy from SPRINT1-SPEC.md / SPRINT1-TASK2.md.
enum SuggestionCategory: String, Codable, Equatable {
    case correctness
    case clarity
    case engagement
    case voiceDrift = "voice-drift"

    var displayLabel: String {
        switch self {
        case .correctness: return "Correctness"
        case .clarity: return "Clarity"
        case .engagement: return "Engagement"
        case .voiceDrift: return "Voice Drift"
        }
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        let raw = try container.decode(String.self)
        switch raw.lowercased() {
        case "correctness", "error":
            self = .correctness
        case "clarity", "warning":
            self = .clarity
        case "engagement", "suggestion":
            self = .engagement
        case "voice-drift", "voice_drift", "voicedrift":
            self = .voiceDrift
        default:
            // MAC-COMPILE: Unknown category strings from future rule packs fall
            // back to `.clarity` rather than failing the entire JSON frame.
            self = .clarity
        }
    }
}

/// Mirrors `quill_everywhere_common::protocol::PanelFix`.
struct PanelFix: Codable, Equatable {
    let value: String
}

/// Suggestion card rendered by `QuillWidgetPanel`. Mirrors `PanelSuggestion`
/// from `quill-everywhere-common/src/protocol.rs` plus card-level identity and
/// taxonomy category for the widget UI.
struct Card: Codable, Equatable, Identifiable {
    let suggestion_id: String
    let rule_id: String
    let message: String
    let char_start: Int
    let char_end: Int
    let fixes: [PanelFix]
    let category: SuggestionCategory
    let original_text: String?

    var id: String { suggestion_id }

    var primaryFix: String? { fixes.first?.value }

    init(
        suggestion_id: String,
        rule_id: String,
        message: String,
        char_start: Int,
        char_end: Int,
        fixes: [PanelFix] = [],
        category: SuggestionCategory = .correctness,
        original_text: String? = nil
    ) {
        self.suggestion_id = suggestion_id
        self.rule_id = rule_id
        self.message = message
        self.char_start = char_start
        self.char_end = char_end
        self.fixes = fixes
        self.category = category
        self.original_text = original_text
    }

    enum CodingKeys: String, CodingKey {
        case suggestion_id
        case rule_id
        case message
        case char_start
        case char_end
        case fixes
        case category
        case original_text
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.rule_id = try c.decode(String.self, forKey: .rule_id)
        self.message = try c.decode(String.self, forKey: .message)
        self.char_start = try c.decodeIfPresent(Int.self, forKey: .char_start) ?? 0
        self.char_end = try c.decodeIfPresent(Int.self, forKey: .char_end) ?? 0
        self.fixes = try c.decodeIfPresent([PanelFix].self, forKey: .fixes) ?? []
        self.category = try c.decodeIfPresent(SuggestionCategory.self, forKey: .category) ?? .correctness
        self.original_text = try c.decodeIfPresent(String.self, forKey: .original_text)
        // MAC-COMPILE: If upstream sends raw `PanelSuggestion` without an
        // explicit `suggestion_id`, synthesize a deterministic ID from rule + span.
        if let explicitId = try c.decodeIfPresent(String.self, forKey: .suggestion_id), !explicitId.isEmpty {
            self.suggestion_id = explicitId
        } else {
            self.suggestion_id = "\(self.rule_id):\(self.char_start):\(self.char_end)"
        }
    }
}

/// Outbound command sent back to the quill-gui / apply-fix path when the user
/// clicks a suggestion card's Apply action.
struct ApplyRequest: Codable, Equatable {
    let snapshot_id: String
    let suggestion_id: String
}
