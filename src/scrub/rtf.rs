// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! RTF implementation of `FormatHandler`: the `\info` group, `\*\generator`,
//! and AI-marker destination groups.

use anyhow::Context;

use super::format::{CustomMap, FormatHandler};
use super::inventory::PartRow;
use super::keys::{classify_key, KeyRow, Risk};
use super::scrub::{CustomAction, Policy, ReportEntry};

pub struct RtfHandler;

const META_KEYS: [&str; 10] = [
    "title",
    "subject",
    "author",
    "manager",
    "company",
    "operator",
    "keywords",
    "doccomm",
    "generator",
    "creatim",
];

fn ai_marker_in(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    for m in [
        "copilot",
        "ai-generated",
        "machinegenerated",
        "aimetadata",
        "llm",
        "generativeai",
    ] {
        if lower.contains(m) {
            return Some(m.to_string());
        }
    }
    None
}

/// RTF-specific classification on top of the shared taxonomy. AI markers can
/// live in the destination name (e.g. \*\copilotSession) or the value
/// (e.g. doccomm "drafted with Copilot").
fn rtf_classify(key: &str, value: &str) -> Risk {
    if ai_marker_in(key).is_some() || ai_marker_in(value).is_some() {
        return Risk::AiProvenance;
    }
    match key.to_lowercase().as_str() {
        "doccomm" | "operator" => Risk::Identifying,
        "creatim" => Risk::Behavioral,
        _ => classify_key(key),
    }
}

fn decide(risk: Risk, policy: Policy) -> &'static str {
    match (policy, risk) {
        (_, Risk::Structural) => "keep",
        (Policy::Safe, Risk::Identifying) => "placeholder",
        (Policy::Safe, Risk::Behavioral) => "normalize",
        (Policy::Safe, Risk::AiProvenance) => "remove",
        (Policy::Deep, _) => "remove",
        (Policy::Custom, _) => "keep",
    }
}

fn normalized_value(key: &str) -> Option<&'static str> {
    match key.to_lowercase().as_str() {
        "generator" => Some("quill/rtf"),
        "keywords" => Some(""),
        _ => None,
    }
}

/// A discovered metadata destination group.
struct Entry {
    name: String,
    value: String,
    /// Byte span of the whole `{...}` group.
    group: (usize, usize),
    /// Byte span of the plain-text value inside the group, if any.
    value_span: Option<(usize, usize)>,
}

/// Parse a group head: `{\name value ...}` or `{\*\name value ...}`. Returns
/// the control-word name (leading `*` stripped for destinations) and the span
/// of the plain-text value up to the next control word or brace.
fn parse_head(bytes: &[u8], open: usize, close: usize) -> (Option<String>, Option<(usize, usize)>) {
    let mut i = open + 1;
    while i < close && (bytes[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    if i >= close || bytes[i] != b'\\' {
        return (None, None);
    }
    let mut name = String::new();
    if bytes.get(i + 1) == Some(&b'*') {
        name.push('*');
        i += 2;
        if i >= close || bytes[i] != b'\\' {
            return (Some(name), None);
        }
    }
    i += 1;
    while i < close && (bytes[i] as char).is_ascii_alphabetic() {
        name.push(bytes[i] as char);
        i += 1;
    }
    if name.is_empty() {
        return (None, None);
    }
    let value_start = i;
    while i < close && bytes[i] == b' ' {
        i += 1;
    }
    let start = i;
    while i < close && bytes[i] != b'\\' && bytes[i] != b'{' && bytes[i] != b'}' {
        i += 1;
    }
    // The span includes the leading spaces so a deletion leaves a clean
    // group; replacements must prepend a space themselves.
    let span = if i > value_start { Some((value_start, i)) } else { None };
    (Some(name), span)
}

/// Walk every brace group and collect the ones with a metadata destination
/// name or an AI marker in the name.
fn collect_entries(text: &str) -> Vec<Entry> {
    let bytes = text.as_bytes();
    let mut out: Vec<Entry> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'{' => stack.push(i),
            b'}' => {
                if let Some(open) = stack.pop() {
                    let (name, vspan) = parse_head(bytes, open, i);
                    if let Some(name) = name {
                        let clean = name.trim_start_matches('*').to_string();
                        if META_KEYS.contains(&clean.as_str()) || ai_marker_in(&name).is_some() {
                            let value = vspan
                                .map(|(a, b)| text[a..b].trim().to_string())
                                .unwrap_or_default();
                            out.push(Entry {
                                name: clean,
                                value,
                                group: (open, i + 1),
                                value_span: vspan,
                            });
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// (start, end, replacement) byte-span edit; a None replacement deletes.
type Edit = (usize, usize, Option<String>);

/// Replacement text for a value span: the span includes the leading spaces,
/// so a non-empty replacement must re-add one; an empty one must not.
fn spaced(v: String) -> Option<String> {
    if v.is_empty() {
        None
    } else {
        Some(format!(" {v}"))
    }
}

/// Apply non-overlapping edits; a None replacement deletes the span.
fn apply_edits(text: &str, mut edits: Vec<(usize, usize, Option<String>)>) -> String {
    edits.sort_by_key(|(s, _, _)| *s);
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    for (start, end, rep) in edits {
        if start < pos {
            continue;
        }
        out.push_str(&text[pos..start]);
        if let Some(r) = rep {
            out.push_str(&r);
        }
        pos = end;
    }
    out.push_str(&text[pos..]);
    out
}

impl FormatHandler for RtfHandler {
    fn name(&self) -> &'static str {
        "rtf"
    }

    fn inventory(&self, path: &str) -> anyhow::Result<Vec<PartRow>> {
        let meta = std::fs::metadata(path).with_context(|| format!("stat {path}"))?;
        Ok(vec![PartRow {
            class: "rtf".into(),
            size: meta.len(),
            name: "(file)".into(),
        }])
    }

    fn key_inventory(&self, path: &str) -> anyhow::Result<Vec<KeyRow>> {
        let text = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
        Ok(collect_entries(&text)
            .into_iter()
            .map(|e| {
                let risk = rtf_classify(&e.name, &e.value);
                KeyRow {
                    part: "(rtf)".into(),
                    key: e.name,
                    value: e.value,
                    risk,
                }
            })
            .collect())
    }

    fn scrub(
        &self,
        doc: &str,
        out: &str,
        policy: Policy,
        custom: Option<&CustomMap>,
    ) -> anyhow::Result<(Vec<ReportEntry>, String)> {
        let text = std::fs::read_to_string(doc).with_context(|| format!("read {doc}"))?;
        let entries = collect_entries(&text);
        let mut report: Vec<ReportEntry> = Vec::new();
        let mut edits: Vec<Edit> = Vec::new();
        for e in entries {
            let custom_hit = custom.and_then(|c| {
                c.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(&e.name))
                    .map(|(_, v)| v)
            });
            let (action, edit): (&str, Option<Edit>) =
                if let Some(ca) = custom_hit {
                    match ca {
                        CustomAction::Word(w) if w.eq_ignore_ascii_case("keep") => continue,
                        CustomAction::Word(_) => ("removed", Some((e.group.0, e.group.1, None))),
                        CustomAction::Replace { replace } => match e.value_span {
                            Some((a, b)) => {
                                ("replaced", Some((a, b, spaced(replace.clone()))))
                            }
                            None => ("removed", Some((e.group.0, e.group.1, None))),
                        },
                    }
                } else {
                    match decide(rtf_classify(&e.name, &e.value), policy) {
                        "keep" => continue,
                        "placeholder" => match e.value_span {
                            Some((a, b)) => {
                                ("replaced", Some((a, b, spaced("[REDACTED]".to_string()))))
                            }
                            None => ("removed", Some((e.group.0, e.group.1, None))),
                        },
                        "normalize" => match (e.value_span, normalized_value(&e.name)) {
                            (Some((a, b)), Some(v)) => {
                                ("replaced", Some((a, b, spaced(v.to_string()))))
                            }
                            _ => ("removed (unnormalizable)", Some((e.group.0, e.group.1, None))),
                        },
                        _ => ("removed", Some((e.group.0, e.group.1, None))),
                    }
                };
            let new_val = edit
                .as_ref()
                .and_then(|(_, _, r)| r.clone())
                .unwrap_or_default()
                .trim()
                .to_string();
            report.push(ReportEntry {
                part: "(rtf)".into(),
                key: e.name.clone(),
                old: e.value.clone(),
                new: new_val,
                action: action.to_string(),
            });
            if let Some(ed) = edit {
                edits.push(ed);
            }
        }
        let cleaned = apply_edits(&text, edits);
        std::fs::write(out, &cleaned).with_context(|| format!("write {out}"))?;
        let report_path = super::scrub::report_path_for(out);
        std::fs::write(&report_path, serde_json::to_string_pretty(&report)?)?;
        Ok((report, report_path))
    }
}
