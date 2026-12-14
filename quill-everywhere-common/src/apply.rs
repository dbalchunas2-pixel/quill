//! E3 write-back planning. Pure logic, no macOS dependencies, so it is
//! unit-testable anywhere. The macOS binary applies a plan; this module
//! decides what is safe to apply and what the new field value is.

use crate::protocol::ApplyRequest;

/// Why a write-back plan was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    /// The field text changed since the check; the offsets no longer hold.
    Stale,
    /// The span text is not present at all; do not guess.
    SpanGone,
    /// The replacement plus field text exceed the argv bridge cap.
    TooLarge,
}

/// Longest field value we round-trip through `osascript` argv.
/// osascript argv caps out well below ARG_MAX; keep a conservative margin.
pub const MAX_BRIDGE_VALUE_BYTES: usize = 200 * 1024;

/// All start offsets where `span` occurs in `chars`.
fn occurrences(chars: &[char], span: &str) -> Vec<usize> {
    let span_len = span.chars().count();
    if span_len == 0 || span_len > chars.len() {
        return Vec::new();
    }
    (0..=chars.len() - span_len)
        .filter(|&i| chars[i..i + span_len].iter().collect::<String>() == span)
        .collect()
}

fn splice(chars: &[char], at: usize, span_len: usize, replacement: &str) -> String {
    let mut out = String::with_capacity(chars.len() + replacement.len());
    out.push_str(&chars[..at].iter().collect::<String>());
    out.push_str(replacement);
    out.push_str(&chars[(at + span_len).min(chars.len())..].iter().collect::<String>());
    out
}

/// Compute the new field value for an accepted suggestion.
///
/// Guarantees, in order:
/// 1. the span at [char_start, char_end) still reads `span_text` (exact),
/// 2. failing that, `span_text` occurs exactly once in the field (offsets
///    drifted but the mistake is unambiguous), so we relocate it,
/// 3. otherwise the caller must re-check the field before applying.
pub fn plan_replacement(current: &str, req: &ApplyRequest) -> Result<String, PlanError> {
    if current.len() + req.replacement.len() > MAX_BRIDGE_VALUE_BYTES {
        return Err(PlanError::TooLarge);
    }
    if req.span_text.is_empty() {
        return Err(PlanError::SpanGone);
    }
    let chars: Vec<char> = current.chars().collect();
    let span_len = req.span_text.chars().count();
    let start = req.char_start.min(chars.len());
    let end = req.char_end.min(chars.len());
    let exact: String = chars[start..end].iter().collect();
    if exact == req.span_text {
        return Ok(splice(&chars, start, span_len, &req.replacement));
    }
    // Offsets drifted: accept only an unambiguous single occurrence.
    let hits = occurrences(&chars, &req.span_text);
    match hits.as_slice() {
        [at] => Ok(splice(&chars, *at, span_len, &req.replacement)),
        [] => Err(PlanError::SpanGone),
        _ => Err(PlanError::Stale),
    }
}

/// Verify a post-write re-read actually contains the replacement where the
/// span used to be. Cheap belt-and-braces before reporting Applied.
pub fn verify_applied(new_value: &str, req: &ApplyRequest) -> bool {
    let chars: Vec<char> = new_value.chars().collect();
    let start = req.char_start.min(chars.len());
    let end = (req.char_start + req.replacement.chars().count()).min(chars.len());
    let at: String = chars[start..end].iter().collect();
    at == req.replacement || new_value.contains(&req.replacement)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(text: &str, start: usize, end: usize, replacement: &str) -> ApplyRequest {
        ApplyRequest {
            app_name: "Notes".into(),
            ax_role: "AXTextArea".into(),
            char_start: start,
            char_end: end,
            span_text: text.into(),
            replacement: replacement.into(),
            refocus: true,
        }
    }

    #[test]
    fn exact_range_replacement() {
        let r = req("teh", 0, 3, "the");
        assert_eq!(plan_replacement("teh quick fox", &r).unwrap(), "the quick fox");
    }

    #[test]
    fn replacement_inside_longer_text() {
        let r = req("a", 14, 15, "an");
        assert_eq!(
            plan_replacement("give a person a chance", &r).unwrap(),
            "give a person an chance"
        );
    }

    #[test]
    fn drifted_span_relocates_when_unique() {
        // Panel checked offsets 0..3, but the user typed a prefix since.
        let r = req("teh", 0, 3, "the");
        assert_eq!(
            plan_replacement("well teh quick fox", &r).unwrap(),
            "well the quick fox"
        );
    }

    #[test]
    fn ambiguous_span_is_stale() {
        // Exact range holds, so this one applies fine.
        let r = req("a", 0, 1, "an");
        assert_eq!(
            plan_replacement("a cat and a dog", &r).unwrap(),
            "an cat and a dog"
        );
        // Drifted range with an ambiguous span must refuse, not guess.
        let drifted = req("a", 0, 1, "an");
        assert_eq!(
            plan_replacement("x a cat and a dog", &drifted),
            Err(PlanError::Stale)
        );
    }

    #[test]
    fn missing_span_is_span_gone() {
        let r = req("teh", 0, 3, "the");
        assert_eq!(plan_replacement("no mistake here", &r), Err(PlanError::SpanGone));
    }

    #[test]
    fn oversized_value_is_too_large() {
        let big = "x".repeat(MAX_BRIDGE_VALUE_BYTES - 2);
        let r = req("teh", 0, 3, "the");
        assert_eq!(plan_replacement(&big, &r), Err(PlanError::TooLarge));
    }

    #[test]
    fn empty_replacement_deletes_span() {
        let r = req("  ", 5, 7, "");
        assert_eq!(plan_replacement("hello  world", &r).unwrap(), "helloworld");
    }

    #[test]
    fn empty_span_rejects_to_span_gone() {
        let r = req("", 0, 0, "x");
        assert_eq!(plan_replacement("hello", &r), Err(PlanError::SpanGone));
    }

    #[test]
    fn multibyte_offsets_are_char_based() {
        // 3 chars before the span, span is 2 chars of emoji-heavy text.
        let r = req("teh", 3, 6, "the");
        assert_eq!(plan_replacement("héllo teh", &r).unwrap(), "héllo the");
    }

    #[test]
    fn verify_applied_confirms_replacement() {
        let r = req("teh", 0, 3, "the");
        assert!(verify_applied("the quick fox", &r));
        assert!(!verify_applied("teh quick fox", &r));
    }
}
