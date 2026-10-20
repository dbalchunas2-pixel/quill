// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! The `fix` command: apply chosen check suggestions and write a new file
//! plus a JSON report in the existing report format.
//!
//! DOCX and ODT fixes rewrite runs inside the XML part while preserving
//! structure; RTF and plain-text fixes splice bytes in place. PDF is
//! check-report-only by design.

use crate::engine::{CheckSuggestion, FixAction};
use crate::extract::ExtractedText;
use crate::scrub::scrub::ReportEntry;
use anyhow::Context;
use std::io::{Read, Write};

/// One byte-range replacement inside a source part; `replacement` is
/// already escaped for the part's encoding.
#[derive(Debug)]
pub struct PartEdit {
    pub part: String,
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

/// The plan: what to splice where, plus the report entries it produces.
#[derive(Debug)]
pub struct FixPlan {
    pub edits: Vec<PartEdit>,
    pub entries: Vec<ReportEntry>,
    /// Fixes applied vs dropped for overlapping an earlier fix.
    pub applied: usize,
    pub skipped: usize,
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn rtf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c == '\\' || c == '{' || c == '}' {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Escape `s` for the encoding of the part it will be spliced into.
fn escape_for(part: &str, s: &str) -> String {
    if part.ends_with(".xml") {
        xml_escape(s)
    } else if part == "(rtf)" {
        rtf_escape(s)
    } else {
        s.to_string()
    }
}

/// A queued edit on one piece, relative to the piece text.
#[derive(Debug, Clone)]
enum PieceOp {
    /// Replace piece-relative [a, b) with `text` (empty = remove).
    Splice(usize, usize, String),
}

/// Plan the fixes: choose, map spans back through pieces, and build part
/// edits plus report entries. Overlapping fixes after the first are skipped.
pub fn plan_fixes(extracted: &ExtractedText, chosen: &[CheckSuggestion]) -> FixPlan {
    // piece index -> ops for that piece.
    let mut per_piece: std::collections::BTreeMap<usize, Vec<PieceOp>> =
        std::collections::BTreeMap::new();
    let mut entries = Vec::new();
    let mut applied = 0usize;
    let mut skipped = 0usize;
    let mut last_end = 0usize;

    for s in chosen {
        // Drop anything overlapping an already-planned fix.
        if s.char_start < last_end {
            skipped += 1;
            continue;
        }
        last_end = s.char_end;

        // The fix's replacement value and action label.
        let (value, action, entry_new) = match s.fixes.first() {
            Some(FixAction::Replace(v)) => (v.clone(), "replace", v.clone()),
            Some(FixAction::Remove) => (String::new(), "remove", String::new()),
            Some(FixAction::Edit(v)) => (v.clone(), "edit", v.clone()),
            _ => {
                skipped += 1;
                continue;
            }
        };

        let clipped = extracted.clip_range(s.char_start, s.char_end);
        if clipped.is_empty() {
            skipped += 1;
            continue;
        }

        let is_edit = action == "edit";
        let mut first = true;
        let piece_count = clipped.len();
        for (n, cp) in clipped.iter().enumerate() {
            let idx = extracted
                .pieces
                .iter()
                .position(|p| std::ptr::eq(p, cp.piece))
                .unwrap_or(0);
            let (a, b) = (cp.char_start, cp.char_end);
            let op = if is_edit {
                // Keep the span; insert after it. For a multi-piece span
                // the insertion lands after the last portion.
                if n + 1 == piece_count {
                    Some(PieceOp::Splice(b, b, value.clone()))
                } else {
                    None
                }
            } else if first {
                // Replacement goes to the first portion; the rest empty.
                first = false;
                Some(PieceOp::Splice(a, b, value.clone()))
            } else {
                Some(PieceOp::Splice(a, b, String::new()))
            };
            if let Some(op) = op {
                per_piece.entry(idx).or_default().push(op);
            }
        }

        let part = clipped[0].piece.part.clone();
        entries.push(ReportEntry {
            schema_version: 1,
part,
            key: s.rule_id.clone(),
            old: s.text.clone(),
            new: entry_new,
            action: action.to_string(),
        });
        applied += 1;
    }

    // Apply ops per piece (descending by start) and emit raw edits.
    let mut edits = Vec::new();
    for (idx, mut ops) in per_piece {
        let piece = &extracted.pieces[idx];
        let mut text = piece.text.clone();
        ops.sort_by(|x, y| match (x, y) {
            (PieceOp::Splice(a1, _, _), PieceOp::Splice(a2, _, _)) => a2.cmp(a1),
        });
        for PieceOp::Splice(a, b, rep) in ops {
            text.replace_range(a..b, &rep);
        }
        if text != piece.text {
            edits.push(PartEdit {
                part: piece.part.clone(),
                start: piece.raw_start,
                end: piece.raw_end,
                replacement: escape_for(&piece.part, &text),
            });
        }
    }
    // Descending by part name then start so splices stay valid.
    edits.sort_by(|x, y| y.part.cmp(&x.part).then(y.start.cmp(&x.start)));

    FixPlan {
        edits,
        entries,
        applied,
        skipped,
    }
}

/// Splice byte ranges into one buffer; edits must target this buffer.
fn splice(content: &mut Vec<u8>, edits: &[&PartEdit]) {
    for e in edits {
        content.splice(e.start..e.end, e.replacement.as_bytes().to_vec());
    }
}

/// Rewrite a zip container with edits applied to one named part.
fn rewrite_zip(path: &str, out: &str, part: &str, plan: &FixPlan) -> anyhow::Result<()> {
    let file = std::fs::File::open(path).with_context(|| format!("open {path}"))?;
    let mut zip = zip::ZipArchive::new(file).context("read zip")?;
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..zip.len() {
        let mut e = zip.by_index(i)?;
        let mut buf = Vec::with_capacity(e.size() as usize);
        e.read_to_end(&mut buf)?;
        entries.push((e.name().to_string(), buf));
    }
    let edits: Vec<&PartEdit> = plan.edits.iter().filter(|e| e.part == part).collect();
    for (name, bytes) in entries.iter_mut() {
        if name == part {
            splice(bytes, &edits);
        }
    }
    let out_file = std::fs::File::create(out).with_context(|| format!("create {out}"))?;
    let mut zw = zip::ZipWriter::new(out_file);
    for (name, bytes) in &entries {
        zw.start_file(name.as_str(), zip::write::SimpleFileOptions::default())?;
        zw.write_all(bytes)?;
    }
    zw.finish()?;
    Ok(())
}

/// Rewrite a plain (non-zip) file with edits spliced into its bytes.
fn rewrite_plain(path: &str, out: &str, plan: &FixPlan) -> anyhow::Result<()> {
    let mut bytes = std::fs::read(path).with_context(|| format!("read {path}"))?;
    let edits: Vec<&PartEdit> = plan.edits.iter().collect();
    splice(&mut bytes, &edits);
    std::fs::write(out, &bytes).with_context(|| format!("write {out}"))
}

/// Apply the plan to `path`, writing `out`. Returns an error for formats
/// where fixes are not supported.
pub fn apply_plan(path: &str, fmt: &str, out: &str, plan: &FixPlan) -> anyhow::Result<()> {
    match fmt {
        "docx" => rewrite_zip(path, out, "word/document.xml", plan),
        "odt" => rewrite_zip(path, out, "content.xml", plan),
        "rtf" | "txt" | "md" => rewrite_plain(path, out, plan),
        "pdf" => anyhow::bail!("fix is not supported for PDF; check reports only"),
        other => anyhow::bail!("fix is not supported for {other}"),
    }
}

/// Load the engine with the user's dictionary and enabled packs.
pub fn build_engine() -> anyhow::Result<crate::engine::Engine> {
    let config = crate::dict::DictConfig::load(&crate::dict::DictConfig::config_path())?;
    let mut engine = crate::engine::Engine::with_config(&config);
    engine.add_pack_rules(crate::pack::load_enabled()?);
    Ok(engine)
}

/// Extract a document, falling back to whole-file text for txt/md.
pub fn extract_any(path: &str) -> anyhow::Result<(String, ExtractedText)> {
    match crate::scrub::handler_for(path) {
        Ok(handler) => {
            let fmt = handler.name().to_string();
            Ok((fmt, handler.extract_text(path)?))
        }
        Err(_) => {
            let ext = std::path::Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("txt");
            Ok((ext.to_string(), crate::extract::extract(ext, path)?))
        }
    }
}

/// Print one suggestion group and read a y/n/a/q answer.
fn prompt(s: &CheckSuggestion) -> anyhow::Result<String> {
    println!(
        "  [{}..{}] {} [{}] {}",
        s.char_start, s.char_end, s.text, s.level, s.message
    );
    for fix in &s.fixes {
        if let FixAction::Replace(v) = fix {
            println!("    -> replace with \"{v}\"");
        }
    }
    print!("apply? [y/n/a/q] ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_lowercase())
}

/// Run the fix command: check, choose, plan, apply, report.
pub fn run(path: &str, interactive: bool, output: Option<&str>, json: bool) -> anyhow::Result<()> {
    let (fmt, extracted) = extract_any(path)?;
    if fmt == "pdf" {
        anyhow::bail!("fix is not supported for PDF; check reports only");
    }
    let mut engine = build_engine()?;
    let suggestions = engine.check(&extracted.text);
    if suggestions.is_empty() {
        println!("{path}: nothing to fix");
        return Ok(());
    }

    // Choose which suggestions to apply.
    let mut chosen: Vec<CheckSuggestion> = Vec::new();
    let mut apply_all = false;
    for s in &suggestions {
        if !interactive {
            // Non-interactive: safe fixes only.
            if matches!(
                s.fixes.first(),
                Some(FixAction::Replace(_)) | Some(FixAction::Remove)
            ) {
                chosen.push(s.clone());
            }
        } else if apply_all {
            chosen.push(s.clone());
        } else {
            match prompt(s)?.as_str() {
                "y" => chosen.push(s.clone()),
                "a" => {
                    apply_all = true;
                    chosen.push(s.clone());
                }
                "q" => break,
                _ => {}
            }
        }
    }

    let plan = plan_fixes(&extracted, &chosen);
    let out = output.map(String::from).unwrap_or_else(|| {
        let p = std::path::Path::new(path);
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("txt");
        format!("{stem}.fixed.{ext}")
    });
    apply_plan(path, &fmt, &out, &plan)?;

    let report_path = crate::scrub::scrub::report_path_for(&out);
    std::fs::write(&report_path, serde_json::to_string_pretty(&plan.entries)?)?;

    if json {
        let doc = serde_json::json!({
            "file": path,
            "output": out,
            "report": report_path,
            "applied": plan.applied,
            "skipped": plan.skipped,
            "entries": plan.entries,
        });
        println!("{}", serde_json::to_string_pretty(&doc)?);
    } else {
        println!(
            "{path}: applied {}, skipped {} -> {out} (report: {report_path})",
            plan.applied, plan.skipped
        );
    }
    Ok(())
}
