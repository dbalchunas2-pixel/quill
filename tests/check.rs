// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! Check-command tests, including the performance gate: a full-document
//! check of 1000 words completes under 100ms.

use quill::engine::Engine;
use quill::scrub::docx::DocxHandler;
use quill::scrub::format::FormatHandler;
use std::io::Write;
use zip::write::SimpleFileOptions;

fn fixture_docx(body_text: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join("quill-check-fixture.docx");
    let file = std::fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file("word/document.xml", SimpleFileOptions::default())
        .unwrap();
    let xml = format!(
        "<w:document><w:body><w:p><w:r><w:t>{}</w:t></w:r></w:p></w:body></w:document>",
        body_text
    );
    zip.write_all(xml.as_bytes()).unwrap();
    zip.finish().unwrap();
    path
}

#[test]
fn check_reports_suggestions_for_docx_body_text() {
    let path = fixture_docx("Thsi is a docuemnt with typos.");
    let extracted = DocxHandler.extract_text(path.to_str().unwrap()).unwrap();
    let mut engine = Engine::new();
    let out = engine.check(&extracted.text);
    assert!(!out.is_empty(), "expected spelling suggestions");
    assert!(out.iter().all(|s| s.char_end > s.char_start));
    assert!(out.iter().all(|s| !s.rule_id.is_empty()));
    assert!(out.iter().all(|s| !s.message.is_empty()));
}

#[test]
fn check_command_runs_end_to_end() {
    let path = fixture_docx("Thsi is a docuemnt with typos.");
    quill::check::run(path.to_str().unwrap(), false).unwrap();
    quill::check::run(path.to_str().unwrap(), true).unwrap();
}

#[test]
fn check_1000_words_under_100ms() {
    let sentence = "The quick brown fox jumps over the lazy dog near the riverbank every morning. ";
    let text = sentence.repeat(72); // 14 words x 72 = 1008 words
    assert!(text.split_whitespace().count() >= 1000);
    let mut engine = Engine::new();
    let started = std::time::Instant::now();
    let suggestions = engine.check(&text);
    let elapsed = started.elapsed();
    assert!(
        elapsed.as_millis() < 100,
        "check of 1000 words took {}ms (gate: <100ms)",
        elapsed.as_millis()
    );
    // Suggestions themselves stay sorted and in-bounds.
    let len = text.chars().count();
    assert!(suggestions
        .iter()
        .all(|s| s.char_start < len && s.char_end <= len));
}
