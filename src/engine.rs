// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! The checking engine: harper-core behind QUILL's suggestion model.
//!
//! Every finding carries its rule id, a plain-English message, char offsets
//! into the checked text, and the fix actions a later pass can apply.

use harper_core::linting::{LintGroup, Suggestion};
use harper_core::spell::FstDictionary;
use harper_core::{Dialect, Document};
use serde::Serialize;

/// The action a later fix pass can take for one suggestion.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum FixAction {
    /// Informational only; nothing is safe to apply automatically.
    Suggest,
    /// Replace the flagged span with new text.
    Replace(String),
    /// Remove the flagged span.
    Remove,
    /// Edit the span in place with the given content (insertions).
    Edit(String),
}

/// One actionable finding at a span of the checked text.
#[derive(Debug, Clone, Serialize)]
pub struct CheckSuggestion {
    /// The harper rule that fired, e.g. "Spelling".
    pub rule_id: String,
    /// Plain-English message.
    pub message: String,
    /// Char offsets into the checked text.
    pub char_start: usize,
    pub char_end: usize,
    /// The flagged text.
    pub text: String,
    /// Fix actions, most-confident first.
    pub fixes: Vec<FixAction>,
}

pub struct Engine {
    linter: LintGroup,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

/// Byte offset of the character at `char_idx`, or `len` past the end.
pub(crate) fn byte_of_char(text: &str, char_idx: usize) -> usize {
    if char_idx == 0 {
        return 0;
    }
    text.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or_else(|| {
            let end = text.char_indices().count();
            assert!(char_idx <= end, "char index {char_idx} past end ({end})");
            text.len()
        })
}

/// Slice `text` by char offsets.
pub(crate) fn char_slice(text: &str, start: usize, end: usize) -> String {
    let a = byte_of_char(text, start);
    let b = byte_of_char(text, end);
    text[a..b].to_string()
}

impl Engine {
    pub fn new() -> Self {
        let dictionary = FstDictionary::curated();
        Self {
            linter: LintGroup::new_curated(dictionary, Dialect::American),
        }
    }

    /// Map a harper suggestion onto QUILL's fix-action model.
    fn fix_from(s: &Suggestion) -> FixAction {
        match s {
            Suggestion::ReplaceWith(chars) => FixAction::Replace(chars.iter().collect()),
            Suggestion::Remove => FixAction::Remove,
            Suggestion::InsertAfter(chars) => FixAction::Edit(chars.iter().collect()),
        }
    }

    /// Run every curated rule over `text`; suggestions come back sorted by
    /// span so reports group cleanly.
    pub fn check(&mut self, text: &str) -> Vec<CheckSuggestion> {
        let document = Document::new_plain_english_curated(text);
        let organized = self.linter.organized_lints(&document);
        let mut out: Vec<CheckSuggestion> = Vec::new();
        for (rule_id, lints) in organized {
            for lint in lints {
                out.push(CheckSuggestion {
                    rule_id: rule_id.clone(),
                    message: lint.message.clone(),
                    char_start: lint.span.start,
                    char_end: lint.span.end,
                    text: char_slice(text, lint.span.start, lint.span.end),
                    fixes: lint.suggestions.iter().map(Self::fix_from).collect(),
                });
            }
        }
        out.sort_by_key(|s| (s.char_start, s.char_end));
        out
    }

    /// One-line plain-English explanation for a rule id, sourced from harper
    /// rule metadata plus QUILL's local explanations map.
    pub fn explain(&self, rule_id: &str) -> Option<String> {
        let base = self.linter.all_descriptions().get(rule_id)?.to_string();
        Some(match crate::explanations::local(rule_id) {
            Some(note) => format!("{base} {note}"),
            None => base,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_flags_misspellings_with_rule_ids() {
        let mut engine = Engine::new();
        let out = engine.check("Thsi is a docuemnt with typos.");
        assert!(!out.is_empty());
        assert!(
            out.iter().any(|s| s.text == "Thsi"),
            "expected the Thsi span: {out:?}"
        );
        assert!(out.iter().all(|s| !s.rule_id.is_empty()));
        assert!(out.iter().all(|s| !s.message.is_empty()));
        assert!(out.iter().all(|s| !s.fixes.is_empty()));
    }

    #[test]
    fn clean_text_yields_no_suggestions() {
        let mut engine = Engine::new();
        let out = engine.check("The quick brown fox jumps over the lazy dog.");
        assert!(out.is_empty(), "unexpected: {out:?}");
    }

    #[test]
    fn char_slice_handles_ascii_and_unicode() {
        assert_eq!(char_slice("hello", 1, 3), "el");
        assert_eq!(char_slice("héllo wörld", 1, 7), "éllo w");
        assert_eq!(char_slice("abc", 0, 3), "abc");
        assert_eq!(char_slice("abc", 3, 3), "");
    }

    #[test]
    fn explain_resolves_known_and_rejects_unknown_rules() {
        let mut engine = Engine::new();
        let out = engine.check("Thsi is a docuemnt with typos.");
        let known = out.first().map(|s| s.rule_id.clone()).unwrap();
        assert!(
            engine.explain(&known).is_some(),
            "no description for {known}"
        );
        assert!(engine.explain("NoSuchRule").is_none());
    }
}
