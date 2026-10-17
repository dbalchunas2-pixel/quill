// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

use quill::scrub::docx::DocxHandler;
use quill::scrub::format::FormatHandler;
use quill::scrub::scrub::Policy;
use std::io::Write;
use zip::write::SimpleFileOptions;

fn make_fixture() -> std::path::PathBuf {
    let path = std::env::temp_dir().join("quill-handler-fixture.docx");
    let file = std::fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default();
    for (name, body) in [
        ("[Content_Types].xml", "<Types/>"),
        ("word/document.xml", "<w:document/>"),
        (
            "docProps/core.xml",
            "<cp:coreProperties><dc:creator>Tester</dc:creator></cp:coreProperties>",
        ),
    ] {
        zip.start_file(name, opts).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

#[test]
fn docx_handler_full_roundtrip() {
    let h = DocxHandler;
    assert_eq!(FormatHandler::name(&h), "docx");
    let p = make_fixture();
    let p = p.to_str().unwrap();

    let parts = h.inventory(p).unwrap();
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().any(|r| r.class == "docProps-core"));

    let keys = h.key_inventory(p).unwrap();
    assert!(keys
        .iter()
        .any(|k| k.key == "creator" && k.part == "docProps/core.xml"));

    let out = std::env::temp_dir().join("quill-handler-out.docx");
    let out = out.to_str().unwrap();
    let (report, report_path) = h.scrub(p, out, Policy::Safe, None).unwrap();
    assert!(report
        .iter()
        .any(|r| r.key == "creator" && r.action.contains("replaced")));
    assert!(std::path::Path::new(out).exists());
    assert!(std::path::Path::new(&report_path).exists());
    let cleaned = h.key_inventory(out).unwrap();
    assert!(cleaned
        .iter()
        .any(|k| k.key == "creator" && k.value == "[REDACTED]"));
}
