// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

use anyhow::Context;
use serde::Serialize;
use std::collections::HashSet;
use std::io::{Read, Write};
use zip::write::SimpleFileOptions;

use super::keys::{classify_key, Risk};

static PERSON_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"(?s)\s*<w:person\s+w:author="[^"]*">.*?</w:person>"#).unwrap()
});

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(untagged)]
pub enum CustomAction {
    Word(String),
    Replace { replace: String },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Policy {
    Safe,
    Deep,
    Custom,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReportEntry {
    pub schema_version: u32,
    pub part: String,
    pub key: String,
    pub old: String,
    pub new: String,
    pub action: String,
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

fn ai_marker_in(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    for m in [
        "copilot",
        "ai-generated",
        "machinegenerated",
        "aimetadata",
        "llm",
    ] {
        if lower.contains(m) {
            return Some(m.to_string());
        }
    }
    None
}

enum Act {
    Keep,
    Remove,
    ReplaceVal(String),
}

fn rewrite_flat_elements(
    xml: &str,
    policy: Policy,
    custom: Option<&std::collections::BTreeMap<String, CustomAction>>,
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
        let local = open_name.rsplit(':').next().unwrap().to_string();
        let old = cap[3].to_string();
        let risk = if ai_marker_in(&old).is_some() {
            Risk::AiProvenance
        } else {
            classify_key(&local)
        };
        let custom_hit: Option<&CustomAction> = custom.and_then(|c| {
            c.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&local))
                .map(|(_, v)| v)
        });
        let act: Act = if let Some(ca) = custom_hit {
            match ca {
                CustomAction::Word(w) if w.eq_ignore_ascii_case("keep") => Act::Keep,
                CustomAction::Word(_) => Act::Remove,
                CustomAction::Replace { replace } => Act::ReplaceVal(replace.clone()),
            }
        } else {
            match decide(risk, policy) {
                "keep" => Act::Keep,
                "placeholder" => Act::ReplaceVal("[REDACTED]".to_string()),
                "normalize" => Act::ReplaceVal(normalized_value(&local).to_string()),
                _ => Act::Remove,
            }
        };
        let attrs = cap.get(2).map(|a| a.as_str()).unwrap_or("").to_string();
        result.push_str(&xml[last..m.start()]);
        let action = match act {
            Act::Keep => {
                result.push_str(m.as_str());
                None
            }
            Act::Remove => Some(("removed".to_string(), String::new())),
            Act::ReplaceVal(v) => {
                result.push_str(&format!("<{open_name}{attrs}>{v}</{close_name}>"));
                Some(("replaced".to_string(), v))
            }
        };
        last = m.end();
        if let Some((a, new_v)) = action {
            report.push(ReportEntry {
                schema_version: 1,
part: part.into(),
                key: local,
                old,
                new: new_v,
                action: a,
            });
        }
    }
    result.push_str(&xml[last..]);
    result
}

fn normalized_value(local: &str) -> &str {
    match local.to_lowercase().as_str() {
        "template" => "Normal.dotm",
        _ => "0",
    }
}

fn strip_behavioral_attrs(xml: &str, part: &str, report: &mut Vec<ReportEntry>) -> String {
    let attr = regex::Regex::new(r#"\s+w:rsid\w*="[^"]*""#).unwrap();
    if attr.is_match(xml) {
        let count = attr.find_iter(xml).count();
        report.push(ReportEntry {
            schema_version: 1,
part: part.into(),
            key: "w:rsid*".into(),
            old: format!("{count} attributes"),
            new: "".into(),
            action: "removed".into(),
        });
        attr.replace_all(xml, "").into_owned()
    } else {
        xml.to_string()
    }
}

fn strip_rsids_block(xml: &str, part: &str, report: &mut Vec<ReportEntry>) -> String {
    let block = regex::Regex::new(r#"(?s)\s*<w:rsids>.*?</w:rsids>"#).unwrap();
    if block.is_match(xml) {
        report.push(ReportEntry {
            schema_version: 1,
part: part.into(),
            key: "w:rsids".into(),
            old: "rsid block".into(),
            new: "".into(),
            action: "removed".into(),
        });
        block.replace_all(xml, "").into_owned()
    } else {
        xml.to_string()
    }
}

fn strip_ai_elements(xml: &str, part: &str, report: &mut Vec<ReportEntry>) -> String {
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
        let hay = format!(
            "{open_name} {}",
            cap.get(2).map(|a| a.as_str()).unwrap_or("")
        );
        if let Some(marker) = ai_marker_in(&hay) {
            result.push_str(&xml[last..m.start()]);
            last = m.end();
            report.push(ReportEntry {
                schema_version: 1,
part: part.into(),
                key: open_name.to_string(),
                old: cap[3].to_string(),
                new: "".into(),
                action: format!("removed (AI: {marker})"),
            });
        }
    }
    result.push_str(&xml[last..]);
    result
}

fn is_xml_part(name: &str) -> bool {
    let l = name.to_lowercase();
    l.ends_with(".xml") || l.ends_with(".rels")
}

fn normalize_content_type_part_name(name: &str) -> String {
    if name.starts_with('/') {
        name.to_lowercase()
    } else {
        format!("/{name}").to_lowercase()
    }
}

fn prune_content_types(
    xml: &str,
    removed_parts: &HashSet<String>,
    remaining_parts: &[String],
    report: &mut Vec<ReportEntry>,
) -> String {
    let override_tag_re = regex::Regex::new(r#"<(?:\w+:)?Override\b[^>]*?/?>"#).unwrap();
    let default_tag_re = regex::Regex::new(r#"<(?:\w+:)?Default\b[^>]*?/?>"#).unwrap();
    let part_name_re = regex::Regex::new(r#"\bPartName\s*=\s*"([^"]+)""#).unwrap();
    let extension_re = regex::Regex::new(r#"\bExtension\s*=\s*"([^"]+)""#).unwrap();

    let mut used_extensions: HashSet<String> = HashSet::new();
    for part in remaining_parts {
        if part.eq_ignore_ascii_case("[content_types].xml") {
            continue;
        }
        if let Some((_, ext)) = part.rsplit_once('.') {
            used_extensions.insert(ext.to_lowercase());
        }
    }

    let mut out = String::with_capacity(xml.len());
    let mut cursor = 0;
    for m in override_tag_re.find_iter(xml) {
        out.push_str(&xml[cursor..m.start()]);
        let tag = m.as_str();
        let mut keep = true;
        if let Some(cap) = part_name_re.captures(tag) {
            let part_name = normalize_content_type_part_name(&cap[1]);
            if removed_parts.contains(&part_name) {
                report.push(ReportEntry {
                    schema_version: 1,
part: "[Content_Types].xml".into(),
                    key: "Override".into(),
                    old: cap[1].to_string(),
                    new: "".into(),
                    action: "removed".into(),
                });
                keep = false;
            }
        }
        if keep {
            out.push_str(tag);
        }
        cursor = m.end();
    }
    out.push_str(&xml[cursor..]);

    let mut final_xml = String::with_capacity(out.len());
    cursor = 0;
    for m in default_tag_re.find_iter(&out) {
        final_xml.push_str(&out[cursor..m.start()]);
        let tag = m.as_str();
        let mut keep = true;
        if let Some(cap) = extension_re.captures(tag) {
            let ext = cap[1].to_lowercase();
            if !used_extensions.contains(&ext) {
                report.push(ReportEntry {
                    schema_version: 1,
part: "[Content_Types].xml".into(),
                    key: "Default".into(),
                    old: cap[1].to_string(),
                    new: "".into(),
                    action: "removed".into(),
                });
                keep = false;
            }
        }
        if keep {
            final_xml.push_str(tag);
        }
        cursor = m.end();
    }
    final_xml.push_str(&out[cursor..]);
    final_xml
}

#[allow(clippy::type_complexity)]
pub fn scrub_bytes(
    entries: Vec<(String, Vec<u8>)>,
    policy: Policy,
    custom: Option<std::collections::BTreeMap<String, CustomAction>>,
) -> anyhow::Result<(Vec<(String, Vec<u8>)>, Vec<ReportEntry>)> {
    let mut report: Vec<ReportEntry> = Vec::new();
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut removed_parts: HashSet<String> = HashSet::new();
    for (name, bytes) in entries {
        let lower = name.to_lowercase();
        let is_props = lower.starts_with("docprops/") || lower.starts_with("customxml/");
        let is_settings = lower == "word/settings.xml";
        let is_people = lower == "word/people.xml";
        let is_document = lower == "word/document.xml";
        if is_xml_part(&name) {
            let xml = String::from_utf8(bytes).unwrap_or_default();
            if lower.starts_with("customxml/") {
                if let Some(marker) = ai_marker_in(&xml) {
                    if policy == Policy::Deep || policy == Policy::Safe {
                        report.push(ReportEntry {
                            schema_version: 1,
part: name,
                            key: "(part)".into(),
                            old: "customXml part".into(),
                            new: "".into(),
                            action: format!("removed (AI: {marker})"),
                        });
                        removed_parts.insert(normalize_content_type_part_name(&lower));
                        continue;
                    }
                }
            }
            let mut x = xml;
            if is_props {
                x = rewrite_flat_elements(&x, policy, custom.as_ref(), &name, &mut report);
                x = strip_ai_elements(&x, &name, &mut report);
            }
            if is_settings {
                x = strip_rsids_block(&x, &name, &mut report);
                x = strip_behavioral_attrs(&x, &name, &mut report);
                x = strip_ai_elements(&x, &name, &mut report);
            }
            if is_people {
                x = rewrite_flat_elements(&x, policy, custom.as_ref(), &name, &mut report);
                let person = &*PERSON_RE;
                if policy == Policy::Deep && person.is_match(&x) {
                    report.push(ReportEntry {
                        schema_version: 1,
part: name.clone(),
                        key: "w:person".into(),
                        old: "person entries".into(),
                        new: "".into(),
                        action: "removed".into(),
                    });
                    x = person.replace_all(&x, "").into_owned();
                }
            }
            if is_document {
                x = strip_behavioral_attrs(&x, &name, &mut report);
                x = strip_ai_elements(&x, &name, &mut report);
            }
            out.push((name, x.into_bytes()));
        } else {
            out.push((name, bytes));
        }
    }
    if !removed_parts.is_empty() {
        let remaining_parts: Vec<String> =
            out.iter().map(|(name, _)| name.to_lowercase()).collect();
        if let Some((_, bytes)) = out
            .iter_mut()
            .find(|(name, _)| name.eq_ignore_ascii_case("[Content_Types].xml"))
        {
            if let Ok(content_types_xml) = String::from_utf8(bytes.clone()) {
                *bytes = prune_content_types(
                    &content_types_xml,
                    &removed_parts,
                    &remaining_parts,
                    &mut report,
                )
                .into_bytes();
            }
        }
    }

    Ok((out, report))
}
/// Path of the JSON report written next to a scrubbed output file.
pub fn report_path_for(out: &str) -> String {
    format!("{}.report.json", out.trim_end_matches(".docx"))
}

/// Scrub `doc` into `out`; writes the output zip and JSON report, returns the
/// diff report and the report path. Printing lives in `run`.
pub fn scrub_file(
    doc: &str,
    out: &str,
    policy: Policy,
    custom: Option<&std::collections::BTreeMap<String, CustomAction>>,
) -> anyhow::Result<(Vec<ReportEntry>, String)> {
    let file = std::fs::File::open(doc).with_context(|| format!("open {doc}"))?;
    let mut zip = zip::ZipArchive::new(file).context("read DOCX zip")?;
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..zip.len() {
        let mut e = zip.by_index(i)?;
        let mut buf = Vec::with_capacity(e.size() as usize);
        e.read_to_end(&mut buf)?;
        entries.push((e.name().to_string(), buf));
    }
    let (new_entries, report) = scrub_bytes(entries, policy, custom.cloned())?;
    let out_file = std::fs::File::create(out).with_context(|| format!("create {out}"))?;
    let mut zw = zip::ZipWriter::new(out_file);
    for (name, bytes) in &new_entries {
        zw.start_file(name.as_str(), SimpleFileOptions::default())?;
        zw.write_all(bytes)?;
    }
    zw.finish()?;
    let report_path = report_path_for(out);
    std::fs::write(&report_path, serde_json::to_string_pretty(&report)?)?;
    Ok((report, report_path))
}

pub fn print_report(report: &[ReportEntry], report_path: &str) {
    println!("{:<28} {:<22} {:<12} new", "part", "key", "action");
    println!("{:-<28} {:-<22} {:-<12} ", "", "", "");
    for r in report {
        println!("{:<28} {:<22} {:<12} {}", r.part, r.key, r.action, r.new);
    }
    println!("\n{} keys changed; report: {}", report.len(), report_path);
}

pub fn run(doc: &str, out: &str, policy: Policy, custom_path: Option<&str>) -> anyhow::Result<()> {
    let custom = match custom_path {
        Some(p) => {
            let raw = std::fs::read_to_string(p).with_context(|| format!("read {p}"))?;
            Some(
                serde_json::from_str::<std::collections::BTreeMap<String, CustomAction>>(&raw)
                    .context("parse custom policy JSON")?,
            )
        }
        None => None,
    };
    let (report, report_path) = scrub_file(doc, out, policy, custom.as_ref())?;
    print_report(&report, &report_path);
    Ok(())
}
