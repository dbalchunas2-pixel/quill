// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! QUILL's local rule-explanations map, layered on top of harper rule
//! metadata so `quill explain` can add project-specific context.

/// Look up a QUILL-specific note for a rule id, if one exists.
pub fn local(rule_id: &str) -> Option<&'static str> {
    RULES
        .iter()
        .find(|(id, _)| *id == rule_id)
        .map(|(_, note)| *note)
}

/// All rule ids QUILL knows locally, for `quill explain --list`.
pub fn all_ids() -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = RULES.iter().map(|(id, _)| *id).collect();
    ids.sort_unstable();
    ids
}

static RULES: &[(&str, &str)] = &[
    (
        "SpellCheck",
        "QUILL checks the word against the curated dictionary plus your custom dictionary (`quill dict add`).",
    ),
    ("Capitalization", "QUILL treats the first word after a paragraph break or sentence end as the start of a sentence."),
    ("Repeated words", "QUILL flags consecutive duplicate words; a fix removes the second copy."),
    ("Rejected word", "QUILL flags words on your custom reject list (`quill dict add --reject`), even when the built-in dictionary knows them."),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_notes_resolve_and_sort() {
        assert!(local("SpellCheck").is_some());
        assert!(local("Nothing").is_none());
        let ids = all_ids();
        assert!(ids.windows(2).all(|w| w[0] <= w[1]));
    }
}
