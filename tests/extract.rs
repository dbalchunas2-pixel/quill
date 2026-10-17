// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! Extraction tests: every format lands in `ExtractedText` and each piece's
//! raw span points back into its source part.

use lopdf::dictionary;
use quill::scrub::docx::DocxHandler;
use quill::scrub::format::FormatHandler;
use quill::scrub::odt::OdtHandler;
use quill::scrub::pdf::PdfHandler;
use quill::scrub::rtf::RtfHandler;
use std::io::Read;
use std::io::Write as IoWrite;
use zip::write::SimpleFileOptions;

fn zip_part(path: &std::path::Path, name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut buf = Vec::new();
    zip.by_name(name).unwrap().read_to_end(&mut buf).unwrap();
    String::from_utf8(buf).unwrap()
}

/// Core extraction invariants for any format: pieces tile their declared
/// text ranges and locate() round-trips every char of the document text.
fn assert_invariants(e: &quill::extract::ExtractedText) {
    for p in &e.pieces {
        assert!(!p.text.is_empty());
        let at: String = e
            .text
            .chars()
            .skip(p.text_offset)
            .take(p.text.chars().count())
            .collect();
        assert_eq!(at, p.text, "piece text not found at its char offset");
        assert!(p.raw_end >= p.raw_start);
    }
    for (ci, ch) in e.text.chars().enumerate() {
        if let Some((off, p)) = e.locate(ci) {
            assert_eq!(
                p.text.chars().nth(off),
                Some(ch),
                "locate({ci}) maps to the wrong char"
            );
        }
    }
}

#[test]
fn docx_extracts_runs_and_paragraphs_with_raw_spans() {
    let xml = concat!(
        "<w:document><w:body>",
        "<w:p><w:r><w:t>Alpha &amp; beta</w:t><w:t> gamma</w:t></w:r>",
        "<w:r><w:tab/><w:t>tail &gt; head</w:t></w:r></w:p>",
        "<w:p><w:r><w:t>Second line</w:t></w:r></w:p>",
        "</w:body></w:document>"
    );
    let path = std::env::temp_dir().join("quill-extract-fixture.docx");
    let file = std::fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file("word/document.xml", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(xml.as_bytes()).unwrap();
    zip.finish().unwrap();

    let e = DocxHandler.extract_text(path.to_str().unwrap()).unwrap();
    assert_eq!(e.text, "Alpha & beta gamma\ttail > head\nSecond line\n");
    assert_invariants(&e);
    let part = zip_part(&path, "word/document.xml");
    let p0 = &e.pieces[0];
    assert_eq!(p0.part, "word/document.xml");
    assert_eq!(&part[p0.raw_start..p0.raw_end], "Alpha &amp; beta");
}

#[test]
fn odt_extracts_paragraphs_tabs_and_entities() {
    let xml = concat!(
        "<office:document-content><office:body>",
        "<text:p>One<text:tab/>two &amp; more</text:p>",
        "<text:p><text:line-break/>continued</text:p>",
        "<text:h>Headline</text:h>",
        "</office:body></office:document-content>"
    );
    let path = std::env::temp_dir().join("quill-extract-fixture.odt");
    let file = std::fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file("content.xml", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(xml.as_bytes()).unwrap();
    zip.finish().unwrap();

    let e = OdtHandler.extract_text(path.to_str().unwrap()).unwrap();
    assert_eq!(e.text, "One\ttwo & more\n\ncontinued\nHeadline\n");
    assert_invariants(&e);
    let part = zip_part(&path, "content.xml");
    let p0 = &e.pieces[0];
    assert_eq!(p0.part, "content.xml");
    assert_eq!(&part[p0.raw_start..p0.raw_end], "One");
}

const RTF: &str = r"{\rtf1\ansi\deff0
{\fonttbl{\f0 Times New Roman;}}
{\info{\title TitleProbe}{\author Secretive}}
Hello jestermaxxing world.\par
Tab\tab here \'e9 \u9731? done.
}
";

#[test]
fn rtf_extracts_body_text_and_skips_destinations() {
    let path = std::env::temp_dir().join("quill-extract-fixture.rtf");
    std::fs::write(&path, RTF).unwrap();
    let e = RtfHandler.extract_text(path.to_str().unwrap()).unwrap();
    let t = &e.text;
    assert!(t.contains("Hello jestermaxxing world."), "body text: {t}");
    assert!(
        t.contains("Tab\there \u{e9} \u{2603} done."),
        "escapes: {t}"
    );
    assert!(
        !t.contains("Times New Roman"),
        "font table must not leak: {t}"
    );
    assert!(
        !t.contains("Secretive"),
        "metadata values must not leak: {t}"
    );
    assert!(!t.contains("TitleProbe"), "title must not leak: {t}");
    assert_invariants(&e);
    // Plain-run pieces map back to raw bytes equal to their text.
    for p in &e.pieces {
        let raw = &RTF[p.raw_start..p.raw_end];
        if !raw.contains('\\') {
            assert_eq!(raw, p.text);
        }
    }
}

#[test]
fn pdf_extracts_text_operators() {
    let mut doc = lopdf::Document::with_version("1.5");
    let content =
        b"BT /F1 12 Tf 72 720 Td (Hello from PDF) Tj 0 -20 Td [(array) -100 (text)] TJ ET";
    let content_id = doc.add_object(lopdf::Object::Stream(lopdf::Stream::new(
        lopdf::Dictionary::new(),
        content.to_vec(),
    )));
    let page_id = doc.add_object(lopdf::Object::Dictionary(dictionary! {
        "Type" => "Page",
        "Contents" => lopdf::Object::Reference(content_id),
    }));
    let pages_id = doc.add_object(lopdf::Object::Dictionary(dictionary! {
        "Type" => "Pages",
        "Count" => 1,
        "Kids" => lopdf::Object::Array(vec![lopdf::Object::Reference(page_id)]),
    }));
    let catalog_id = doc.add_object(lopdf::Object::Dictionary(dictionary! {
        "Type" => "Catalog",
        "Pages" => lopdf::Object::Reference(pages_id),
    }));
    doc.trailer
        .set("Root", lopdf::Object::Reference(catalog_id));
    let path = std::env::temp_dir().join("quill-extract-fixture.pdf");
    doc.save(&path).unwrap();

    let e = PdfHandler.extract_text(path.to_str().unwrap()).unwrap();
    eprintln!("PROBE pieces: {:?}", e.pieces);
    let t = &e.text;
    assert!(t.contains("Hello from PDF"), "tj text: {t}");
    assert!(t.contains("arraytext"), "tj array text: {t}");
    assert_invariants(&e);
    assert!(e.pieces.iter().all(|p| p.part.contains("page 1")));
}
