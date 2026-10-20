// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! ODT (OpenDocument Text) implementation of `FormatHandler`: meta.xml,
//! settings.xml, and thumbnail handling.

use anyhow::Context;
use std::io::{Read, Write};
use zip::write::SimpleFileOptions;

use super::format::{CustomMap, FormatHandler};
use super::inventory::PartRow;
use super::keys::{classify_key, KeyRow, Risk};
use super::scrub::{CustomAction, Policy, ReportEntry};

pub struct OdtHandler;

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

/// ODF-specific risk mapping, falling back to the shared classifier.
fn odt_classify(key: &str) -> Risk {
    let local = key.rsplit(':').next().unwrap_or(key).to_lowercase();
    if ai_marker_in(&local).is_some() {
        return Risk::AiProvenance;
    }
    match local.as_str() {
        "creator" | "initial-creator" | "user-defined" => Risk::Identifying,
        "generator" | "creation-date" | "date" | "editing-duration" | "editing-cycles"
        | "keyword" | "keywords" | "printed-by" => Risk::Behavioral,
        "title" | "description" | "subject" | "language" | "template" => Risk::Structural,
        _ => classify_key(&local),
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

fn normalized_value(key: &str) -> &'static str {
    match key.to_lowercase().as_str() {
        "editing-duration" => "PT0S",
        "editing-cycles" => "0",
        "generator" => "quill/odf",
        "creation-date" | "date" => "1970-01-01T00:00:00Z",
        _ => "0",
    }
}

enum Act {
    Keep,
    Remove,
    ReplaceVal(String),
}

/// Rewrite flat `<tag>value</tag>` pairs inside meta.xml according to the
/// policy, with custom key overrides and AI-marker element removal.
fn rewrite_meta(
    xml: &str,
    policy: Policy,
    custom: Option<&CustomMap>,
    part: &str,
    report: &mut Vec<ReportEntry>,
) -> String {
    let pair =
        regex::Regex::new(r"<([A-Za-z_][\w.:-]*)(\s[^>]*)?>([^<]*)</\s*([A-Za-z_][\w.:-]*)>")
            .unwrap();
    let mut result = String::with_capacity(xml.len());
    let mut last = 0;
    for cap in pair.captures_iter(xml) {
        let m = cap.get(0).unwrap();
        let open_name = &cap[1];
        let close_name = &cap[4];
        if open_name.rsplit(':').next() != close_name.rsplit(':').next() {
            continue;
        }
        let attrs = cap.get(2).map(|a| a.as_str()).unwrap_or("").to_string();
        let local = open_name.rsplit(':').next().unwrap().to_string();
        let old = cap[3].to_string();
        // AI markers in the element name or its attributes remove the whole
        // element under every policy.
        let hay = format!("{open_name} {attrs}");
        let custom_hit: Option<&CustomAction> = custom.and_then(|c| {
            c.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&local))
                .map(|(_, v)| v)
        });
        let act: Act = if let Some(ca) = custom_hit {
            // An explicit per-key override always wins, even over AI-marker
            // removal (consistent with the docx/pdf/rtf handlers).
            match ca {
                CustomAction::Word(w) if w.eq_ignore_ascii_case("keep") => Act::Keep,
                CustomAction::Word(_) => Act::Remove,
                CustomAction::Replace { replace } => Act::ReplaceVal(replace.clone()),
            }
        } else if ai_marker_in(&hay).is_some() && policy != Policy::Custom {
            let marker = ai_marker_in(&hay).unwrap();
            report.push(ReportEntry {
                schema_version: 1,
part: part.into(),
                key: local.clone(),
                old,
                new: "".into(),
                action: format!("removed (AI: {marker})"),
            });
            result.push_str(&xml[last..m.start()]);
            last = m.end();
            continue;
        } else {
            match decide(odt_classify(&local), policy) {
                "keep" => Act::Keep,
                "placeholder" => Act::ReplaceVal("[REDACTED]".to_string()),
                "normalize" => Act::ReplaceVal(normalized_value(&local).to_string()),
                _ => Act::Remove,
            }
        };
        result.push_str(&xml[last..m.start()]);
        match act {
            Act::Keep => result.push_str(m.as_str()),
            Act::Remove => report.push(ReportEntry {
                schema_version: 1,
part: part.into(),
                key: local,
                old,
                new: "".into(),
                action: "removed".into(),
            }),
            Act::ReplaceVal(v) => {
                result.push_str(&format!("<{open_name}{attrs}>{v}</{close_name}>"));
                report.push(ReportEntry {
                    schema_version: 1,
part: part.into(),
                    key: local,
                    old,
                    new: v.clone(),
                    action: "replaced".into(),
                });
            }
        }
        last = m.end();
    }
    result.push_str(&xml[last..]);
    result
}

/// Scan meta.xml: flat pairs, with AI markers detected in element names or
/// attributes (e.g. <meta:user-defined meta:name="CopilotSession">).
fn scan_meta(part: &str, xml: &str, out: &mut Vec<KeyRow>) {
    let pair =
        regex::Regex::new(r"<([A-Za-z_][\w.:-]*)(\s[^>]*)?>([^<]*)</\s*([A-Za-z_][\w.:-]*)>")
            .unwrap();
    for cap in pair.captures_iter(xml) {
        let open = &cap[1];
        let close = &cap[4];
        if open.rsplit(':').next() != close.rsplit(':').next() {
            continue;
        }
        let attrs = cap.get(2).map(|a| a.as_str()).unwrap_or("");
        let local = open.rsplit(':').next().unwrap().to_string();
        let value = cap[3].trim().to_string();
        if value.is_empty() {
            continue;
        }
        let hay = format!("{open} {attrs} {value}");
        let risk = if ai_marker_in(&hay).is_some() {
            Risk::AiProvenance
        } else {
            odt_classify(&local)
        };
        out.push(KeyRow {
            part: part.into(),
            key: local,
            value,
            risk,
        });
    }
}

fn classify_part(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    match n.as_str() {
        "mimetype" => "odf-mimetype".into(),
        "meta.xml" => "odf-meta".into(),
        "settings.xml" => "odf-settings".into(),
        "content.xml" => "content".into(),
        "styles.xml" => "styles".into(),
        _ if n.starts_with("meta-inf/") => "manifest".into(),
        _ if n.starts_with("thumbnails/") => "thumbnail".into(),
        _ if n.starts_with("pictures/") => "picture".into(),
        _ if n.starts_with("configurations2/") => "configuration".into(),
        _ => "other".into(),
    }
}

/// Read every zip entry of an ODT file into memory, in archive order.
fn entries_of(path: &str) -> anyhow::Result<Vec<(String, Vec<u8>)>> {
    let file = std::fs::File::open(path).with_context(|| format!("open {path}"))?;
    let mut zip = zip::ZipArchive::new(file).context("read ODT zip")?;
    let mut entries = Vec::new();
    for i in 0..zip.len() {
        let mut e = zip.by_index(i)?;
        let mut buf = Vec::with_capacity(e.size() as usize);
        e.read_to_end(&mut buf)?;
        entries.push((e.name().to_string(), buf));
    }
    Ok(entries)
}

/// Write entries back out as a zip; the `mimetype` entry goes first, stored
/// uncompressed per the ODF packaging convention.
fn write_zip(out: &str, entries: &[(String, Vec<u8>)]) -> anyhow::Result<()> {
    let file = std::fs::File::create(out).with_context(|| format!("create {out}"))?;
    let mut zw = zip::ZipWriter::new(file);
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in entries {
        let opts = if name == "mimetype" {
            stored
        } else {
            SimpleFileOptions::default()
        };
        zw.start_file(name.as_str(), opts)?;
        zw.write_all(bytes)?;
    }
    zw.finish()?;
    Ok(())
}

impl FormatHandler for OdtHandler {
    fn name(&self) -> &'static str {
        "odt"
    }

    fn inventory(&self, path: &str) -> anyhow::Result<Vec<PartRow>> {
        let rows = entries_of(path)?
            .into_iter()
            .map(|(name, bytes)| PartRow {
                class: classify_part(&name),
                size: bytes.len() as u64,
                name,
            })
            .collect();
        Ok(rows)
    }

    fn key_inventory(&self, path: &str) -> anyhow::Result<Vec<KeyRow>> {
        let mut rows: Vec<KeyRow> = Vec::new();
        for (name, bytes) in entries_of(path)? {
            let lower = name.to_lowercase();
            if !(lower.ends_with(".xml") || lower.ends_with(".rels")) {
                continue;
            }
            let Ok(xml) = String::from_utf8(bytes) else {
                continue;
            };
            let before = rows.len();
            if lower == "meta.xml" {
                scan_meta(&name, &xml, &mut rows);
            } else {
                super::keys::scan_part(&name, xml.as_bytes(), &mut rows);
            }
            if lower != "meta.xml" {
                for row in &mut rows[before..] {
                    row.risk = odt_classify(&row.key);
                }
            }
        }
        Ok(rows)
    }

    fn scrub(
        &self,
        doc: &str,
        out: &str,
        policy: Policy,
        custom: Option<&CustomMap>,
    ) -> anyhow::Result<(Vec<ReportEntry>, String)> {
        let mut report: Vec<ReportEntry> = Vec::new();
        let mut out_entries: Vec<(String, Vec<u8>)> = Vec::new();
        for (name, bytes) in entries_of(doc)? {
            let lower = name.to_lowercase();
            // Thumbnails embed a rendered preview of page one; drop them
            // under every policy.
            if lower.starts_with("thumbnails/") {
                report.push(ReportEntry {
                    schema_version: 1,
part: name,
                    key: "(part)".into(),
                    old: "preview image".into(),
                    new: "".into(),
                    action: "removed".into(),
                });
                continue;
            }
            // settings.xml carries cursor positions, view settings and
            // document statistics: purely behavioral, removed on deep.
            if lower == "settings.xml" && policy == Policy::Deep {
                report.push(ReportEntry {
                    schema_version: 1,
part: name,
                    key: "(part)".into(),
                    old: "behavioral settings".into(),
                    new: "".into(),
                    action: "removed".into(),
                });
                continue;
            }
            if lower == "meta.xml" {
                let xml = String::from_utf8(bytes).unwrap_or_default();
                let rewritten = rewrite_meta(&xml, policy, custom, &name, &mut report);
                out_entries.push((name, rewritten.into_bytes()));
                continue;
            }
            out_entries.push((name, bytes));
        }
        out_entries.sort_by_key(|(name, _)| if name == "mimetype" { 0 } else { 1 });
        write_zip(out, &out_entries)?;
        let report_path = super::scrub::report_path_for(out);
        std::fs::write(&report_path, serde_json::to_string_pretty(&report)?)?;
        Ok((report, report_path))
    }
}
