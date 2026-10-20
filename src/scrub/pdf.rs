// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! PDF implementation of `FormatHandler`: Info dictionary + XMP metadata.

use super::format::{CustomMap, FormatHandler};
use super::inventory::PartRow;
use super::keys::{classify_key, KeyRow, Risk};
use super::scrub::{CustomAction, Policy, ReportEntry};
use lopdf::{Document, Object};

pub struct PdfHandler;

const XMP_LIMIT: usize = 8_000_000;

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

/// PDF-specific risk mapping, falling back to the shared classifier.
fn pdf_classify(key: &str) -> Risk {
    let local = key.rsplit(':').next().unwrap_or(key).to_lowercase();
    if ai_marker_in(&local).is_some() {
        return Risk::AiProvenance;
    }
    match local.as_str() {
        "author" | "creator" | "creatortool" | "xmpcreatorname" => Risk::Identifying,
        "producer" | "keywords" | "subject" | "creationdate" | "moddate" | "created"
        | "modified" | "lastprinted" | "totaltime" => Risk::Behavioral,
        "title" => Risk::Structural,
        _ => classify_key(&local),
    }
}

fn object_to_text(v: &Object) -> String {
    match v {
        Object::String(b, _) => String::from_utf8_lossy(b).trim().to_string(),
        Object::Name(n) => format!("/{}", String::from_utf8_lossy(n)),
        Object::Integer(i) => i.to_string(),
        Object::Real(f) => f.to_string(),
        Object::Boolean(b) => b.to_string(),
        Object::Null => String::new(),
        Object::Array(items) => items
            .iter()
            .map(object_to_text)
            .collect::<Vec<_>>()
            .join(", "),
        _ => "(unresolved)".to_string(),
    }
}

/// Resolve the Info dictionary to a mutable object (trailer ref or direct).
fn info_dict_mut(doc: &mut Document) -> Option<&mut Object> {
    if !doc.trailer.has(b"Info") {
        return None;
    }
    let ref_id = match doc.trailer.get(b"Info") {
        Ok(Object::Reference(id)) => Some(*id),
        Ok(_) => None,
        Err(_) => return None,
    };
    match ref_id {
        Some(id) => doc.get_object_mut(id).ok(),
        None => doc.trailer.get_mut(b"Info").ok(),
    }
}

/// Resolved catalog dictionary object (follows a reference if needed).
fn catalog(doc: &Document) -> Option<&Object> {
    let root = doc.trailer.get(b"Root").ok()?;
    match root {
        Object::Dictionary(_) => Some(root),
        Object::Reference(id) => doc.get_object(*id).ok(),
        _ => None,
    }
}

/// Resolve the catalog dictionary to a mutable object (trailer ref or direct).
fn catalog_mut(doc: &mut Document) -> Option<&mut Object> {
    if !doc.trailer.has(b"Root") {
        return None;
    }
    let ref_id = match doc.trailer.get(b"Root") {
        Ok(Object::Reference(id)) => Some(*id),
        Ok(_) => None,
        Err(_) => return None,
    };
    match ref_id {
        Some(id) => doc.get_object_mut(id).ok(),
        None => doc.trailer.get_mut(b"Root").ok(),
    }
}

/// Decoded XMP packet text, bomb-safe.
fn xmp_text(doc: &Document) -> Option<String> {
    let catalog_obj = catalog(doc)?;
    let catalog_dict = catalog_obj.as_dict().ok()?;
    let meta = catalog_dict.get_deref(b"Metadata", doc).ok()?;
    let stream = meta.as_stream().ok()?;
    let bytes = stream.decompressed_content_with_limit(XMP_LIMIT).ok()?;
    Some(String::from_utf8_lossy(&bytes).to_string())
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
        "keywords" | "subject" => "",
        _ => "0",
    }
}

fn scan_xmp_keys(xml: &str, rows: &mut Vec<KeyRow>) {
    let pair = regex::Regex::new(
        r"<([A-Za-z_][\w.:-]*)(?:\s+[^>]*)?>([^<]{1,400})</\s*([A-Za-z_][\w.:-]*)>",
    )
    .unwrap();
    for cap in pair.captures_iter(xml) {
        if cap[1] != cap[3] {
            continue;
        }
        let full = &cap[1];
        let local = full.rsplit(':').next().unwrap_or(full).to_string();
        let value = cap[2].trim().to_string();
        if value.is_empty() {
            continue;
        }
        let risk = if ai_marker_in(&value).is_some() {
            Risk::AiProvenance
        } else {
            pdf_classify(&local)
        };
        rows.push(KeyRow {
            part: "Metadata (XMP)".into(),
            key: local.clone(),
            value,
            risk,
        });
    }
}

impl FormatHandler for PdfHandler {
    fn name(&self) -> &'static str {
        "pdf"
    }

    fn inventory(&self, path: &str) -> anyhow::Result<Vec<PartRow>> {
        let doc = Document::load(path).map_err(|e| anyhow::anyhow!("load PDF: {e}"))?;
        let file_len = std::fs::metadata(path)?.len();
        let mut rows = vec![
            PartRow {
                name: "(file)".into(),
                size: file_len,
                class: "pdf-document".into(),
            },
            PartRow {
                name: "Catalog (Root)".into(),
                size: 0,
                class: "pdf-catalog".into(),
            },
        ];
        if doc.trailer.has(b"Info") {
            let n = match doc.trailer.get(b"Info") {
                Ok(Object::Reference(id)) => doc
                    .get_object(*id)
                    .ok()
                    .and_then(|o| o.as_dict().ok())
                    .map(|d| d.len())
                    .unwrap_or(0),
                Ok(Object::Dictionary(d)) => d.len(),
                _ => 0,
            };
            rows.push(PartRow {
                name: "Info dictionary".into(),
                size: n as u64,
                class: "pdf-info".into(),
            });
        }
        let has_meta = catalog(&doc)
            .and_then(|c| c.as_dict().ok())
            .map(|dict| dict.has(b"Metadata"))
            .unwrap_or(false);
        if has_meta {
            rows.push(PartRow {
                name: "Metadata (XMP)".into(),
                size: 0,
                class: "pdf-xmp".into(),
            });
        }
        let pages = doc.get_pages().len() as u64;
        rows.push(PartRow {
            name: format!("Pages ({pages})"),
            size: pages,
            class: "pdf-pages".into(),
        });
        Ok(rows)
    }

    fn key_inventory(&self, path: &str) -> anyhow::Result<Vec<KeyRow>> {
        let mut doc = Document::load(path).map_err(|e| anyhow::anyhow!("load PDF: {e}"))?;
        let mut rows = Vec::new();

        // Info dictionary: iterate keys, text-render each value.
        if doc.trailer.has(b"Info") {
            let keys: Vec<Vec<u8>> = match doc.trailer.get(b"Info") {
                Ok(Object::Reference(id)) => doc
                    .get_object(*id)
                    .ok()
                    .and_then(|o| o.as_dict().ok())
                    .map(|d| d.iter().map(|(k, _)| k.clone()).collect())
                    .unwrap_or_default(),
                Ok(Object::Dictionary(d)) => d.iter().map(|(k, _)| k.clone()).collect(),
                _ => Vec::new(),
            };
            if let Some(info) = info_dict_mut(&mut doc) {
                if let Ok(dict) = info.as_dict_mut() {
                    for k in keys {
                        if let Ok(v) = dict.get(&k) {
                            let key = String::from_utf8_lossy(&k).to_string();
                            rows.push(KeyRow {
                                part: "Info dictionary".into(),
                                value: object_to_text(v),
                                key: key.clone(),
                                risk: pdf_classify(&key),
                            });
                        }
                    }
                }
            }
        }

        // XMP packet.
        if let Some(xml) = xmp_text(&doc) {
            scan_xmp_keys(&xml, &mut rows);
        }
        Ok(rows)
    }

    fn scrub(
        &self,
        doc_path: &str,
        out: &str,
        policy: Policy,
        custom: Option<&CustomMap>,
    ) -> anyhow::Result<(Vec<ReportEntry>, String)> {
        let mut doc = Document::load(doc_path).map_err(|e| anyhow::anyhow!("load PDF: {e}"))?;
        let mut report: Vec<ReportEntry> = Vec::new();

        // --- Info dictionary ---
        if doc.trailer.has(b"Info") {
            let keys: Vec<Vec<u8>> = match doc.trailer.get(b"Info") {
                Ok(Object::Reference(id)) => doc
                    .get_object(*id)
                    .ok()
                    .and_then(|o| o.as_dict().ok())
                    .map(|d| d.iter().map(|(k, _)| k.clone()).collect())
                    .unwrap_or_default(),
                Ok(Object::Dictionary(d)) => d.iter().map(|(k, _)| k.clone()).collect(),
                _ => Vec::new(),
            };
            if let Some(info) = info_dict_mut(&mut doc) {
                if let Ok(dict) = info.as_dict_mut() {
                    for k in keys {
                        let old = match dict.get(&k) {
                            Ok(v) => object_to_text(v),
                            Err(_) => continue,
                        };
                        let key = String::from_utf8_lossy(&k).to_string();
                        if old.is_empty() {
                            continue;
                        }
                        let custom_hit = custom.and_then(|c| {
                            c.iter()
                                .find(|(ck, _)| ck.eq_ignore_ascii_case(&key))
                                .map(|(_, v)| v)
                        });
                        let action: Option<(&str, Option<String>)> = if let Some(ca) = custom_hit {
                            match ca {
                                CustomAction::Word(w) if w.eq_ignore_ascii_case("keep") => None,
                                CustomAction::Word(_) => Some(("removed", None)),
                                CustomAction::Replace { replace } => {
                                    Some(("replaced", Some(replace.clone())))
                                }
                            }
                        } else {
                            let safe_remove_behavioral_date = policy == Policy::Safe
                                && matches!(
                                    key.to_lowercase().as_str(),
                                    "creationdate"
                                        | "moddate"
                                        | "created"
                                        | "modified"
                                        | "lastprinted"
                                );
                            if safe_remove_behavioral_date {
                                Some(("removed", None))
                            } else {
                                match decide(pdf_classify(&key), policy) {
                                    "keep" => None,
                                    "placeholder" => {
                                        Some(("replaced", Some("[REDACTED]".to_string())))
                                    }
                                    "normalize" => {
                                        Some(("replaced", Some(normalized_value(&key).to_string())))
                                    }
                                    _ => Some(("removed", None)),
                                }
                            }
                        };
                        if let Some((a, new_opt)) = action {
                            let removed = a == "removed";
                            let new_val = if removed {
                                String::new()
                            } else {
                                new_opt.unwrap_or_else(|| "[REDACTED]".to_string())
                            };
                            if removed {
                                dict.remove(&k);
                            } else {
                                dict.set(
                                    k.clone(),
                                    Object::String(
                                        new_val.clone().into_bytes(),
                                        Default::default(),
                                    ),
                                );
                            }
                            report.push(ReportEntry {
                                schema_version: 1,
part: "Info dictionary".into(),
                                key,
                                old,
                                new: new_val,
                                action: a.to_string(),
                            });
                        }
                    }
                }
            }
        }

        // --- XMP metadata stream ---
        let has_meta = catalog(&doc)
            .and_then(|c| c.as_dict().ok())
            .map(|dict| dict.has(b"Metadata"))
            .unwrap_or(false);
        if has_meta && policy != Policy::Custom {
            let label = match xmp_text(&doc) {
                Some(xmp) => match ai_marker_in(&xmp) {
                    Some(marker) => format!("xmp packet (AI: {marker})"),
                    None => "xmp packet".to_string(),
                },
                None => "xmp packet".to_string(),
            };
            report.push(ReportEntry {
                schema_version: 1,
part: "Metadata (XMP)".into(),
                key: "(part)".into(),
                old: label,
                new: String::new(),
                action: "removed".into(),
            });
            if let Some(root) = catalog_mut(&mut doc) {
                if let Ok(dict) = root.as_dict_mut() {
                    dict.remove(b"Metadata");
                }
            }
        }

        doc.save(out)
            .map_err(|e| anyhow::anyhow!("save PDF: {e}"))?;
        let report_path = super::scrub::report_path_for(out);
        std::fs::write(&report_path, serde_json::to_string_pretty(&report)?)?;
        Ok((report, report_path))
    }
}

pub fn print_rows(rows: &[PartRow]) {
    println!("{:<44} {:>10}  class", "part", "size");
    println!("{:-<44} {:->10}  {:<14}", "", "", "");
    for r in rows {
        println!("{:<44} {:>10}  {}", r.name, r.size, r.class);
    }
    println!("\n{} parts", rows.len());
}
