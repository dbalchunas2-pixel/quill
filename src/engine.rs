// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! The checking engine: harper-core behind QUILL's suggestion model.
//!
//! Every finding carries its rule id, a plain-English message, char offsets
//! into the checked text, and the fix actions a later pass can apply.

use harper_core::linting::{LintGroup, Linter, Suggestion};
use harper_core::spell::{Dictionary, FstDictionary, MergedDictionary, MutableDictionary};
use harper_core::{Dialect, DictWordMetadata, Document};
use serde::Serialize;
use std::sync::Arc;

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
    /// error | warning | suggestion
    pub level: String,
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
    dict: Arc<MergedDictionary>,
    reject: Vec<String>,
    pack_rules: Vec<crate::pack::PackRule>,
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
    /// A plain curated-dictionary engine.
    pub fn new() -> Self {
        Self::with_config(&crate::dict::DictConfig::default())
    }

    /// An engine whose dictionary also accepts custom words and whose
    /// check pass always flags reject-listed words.
    pub fn with_config(config: &crate::dict::DictConfig) -> Self {
        let mut merged = MergedDictionary::new();
        merged.add_dictionary(FstDictionary::curated());
        if !config.accept.is_empty() {
            let mut custom = MutableDictionary::new();
            for word in &config.accept {
                custom.append_word_str(word, DictWordMetadata::default());
            }
            merged.add_dictionary(Arc::new(custom));
        }
        let dict = Arc::new(merged);
        Self {
            linter: LintGroup::new_curated(dict.clone(), Dialect::American),
            dict,
            reject: config.reject.clone(),
            pack_rules: Vec::new(),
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

    /// Add loaded pack rules; check runs them after the curated linter.
    pub fn add_pack_rules(&mut self, rules: Vec<crate::pack::PackRule>) {
        self.pack_rules.extend(rules);
    }
    /// Run every curated rule over `text`; suggestions come back sorted by
    /// span so reports group cleanly.
    pub fn check(&mut self, text: &str) -> Vec<CheckSuggestion> {
        let document = Document::new_plain_english(text, &self.dict);
        let organized = self.linter.organized_lints(&document);
        let mut out: Vec<CheckSuggestion> = Vec::new();
        for (rule_id, lints) in organized {
            for lint in lints {
                out.push(CheckSuggestion {
                    rule_id: rule_id.clone(),
                    message: lint.message.clone(),
                    level: "warning".to_string(),
                    char_start: lint.span.start,
                    char_end: lint.span.end,
                    text: char_slice(text, lint.span.start, lint.span.end),
                    fixes: lint.suggestions.iter().map(Self::fix_from).collect(),
                });
            }
        }
        // Reject list: flag these wherever they appear, curated
        // dictionary or not. Runs after the linter so both sources
        // contribute to one sorted report.
        for word in &self.reject {
            if word.is_empty() {
                continue;
            }
            let pattern = format!("(?i)\\b{}\\b", regex::escape(word));
            let re = regex::Regex::new(&pattern).unwrap();
            for m in re.find_iter(text) {
                let cs = text[..m.start()].chars().count();
                let ce = cs + text[m.start()..m.end()].chars().count();
                out.push(CheckSuggestion {
                    rule_id: "Rejected word".to_string(),
                    level: "error".to_string(),
                    message: format!("\"{word}\" is on your custom reject list (see quill dict)."),
                    char_start: cs,
                    char_end: ce,
                    text: char_slice(text, cs, ce),
                    fixes: vec![FixAction::Suggest],
                });
            }
        }
        // Pack rules: regex rules scan the text; Weir rules run over
        // the same parsed document.
        for rule in &mut self.pack_rules {
            match &mut rule.kind {
                crate::pack::RuleKind::Regex(re) => {
                    for m in re.find_iter(text) {
                        let cs = text[..m.start()].chars().count();
                        let ce = cs + text[m.start()..m.end()].chars().count();
                        out.push(CheckSuggestion {
                            rule_id: rule.name.clone(),
                            message: rule.message.clone(),
                            level: rule.level.clone(),
                            char_start: cs,
                            char_end: ce,
                            text: char_slice(text, cs, ce),
                            fixes: vec![rule.fix.clone()],
                        });
                    }
                }
                crate::pack::RuleKind::Weir(w) => {
                    for lint in w.lint(&document) {
                        out.push(CheckSuggestion {
                            rule_id: rule.name.clone(),
                            message: rule.message.clone(),
                            level: rule.level.clone(),
                            char_start: lint.span.start,
                            char_end: lint.span.end,
                            text: char_slice(text, lint.span.start, lint.span.end),
                            fixes: lint.suggestions.iter().map(Self::fix_from).collect(),
                        });
                    }
                }
            }
        }
        out.sort_by_key(|s| (s.char_start, s.char_end));
        out
    }

    /// One-line plain-English explanation for a rule id, sourced from harper
    /// rule metadata plus QUILL's local explanations map.
    pub fn explain(&self, rule_id: &str) -> Option<String> {
        if let Some(note) = crate::explanations::local(rule_id) {
            return Some(note.to_string());
        }
        let base = self.linter.all_descriptions().get(rule_id)?.to_string();
        Some(base)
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
