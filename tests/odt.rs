// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

use quill::scrub::format::FormatHandler;
use quill::scrub::odt::OdtHandler;
use quill::scrub::scrub::Policy;
use std::io::{Read, Write};
use zip::write::SimpleFileOptions;

const META: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
    "<office:document-meta xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" ",
    "xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" ",
    "xmlns:dc=\"http://purl.org/dc/elements/1.1/\">",
    "<office:meta>",
    "<dc:title>Family Budget</dc:title>",
    "<dc:creator>David J. Balchunas</dc:creator>",
    "<meta:generator>LibreOffice/25.8</meta:generator>",
    "<meta:creation-date>2026-10-17T12:00:00Z</meta:creation-date>",
    "<meta:user-defined meta:name=\"CopilotSession\">abc123</meta:user-defined>",
    "</office:meta></office:document-meta>"
);

fn make_fixture() -> std::path::PathBuf {
    let path = std::env::temp_dir().join("quill-odt-fixture.odt");
    let file = std::fs::File::create(&path).unwrap();
    let mut zw = zip::ZipWriter::new(file);
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zw.start_file("mimetype", stored).unwrap();
    zw.write_all(b"application/vnd.oasis.opendocument.text")
        .unwrap();
    zw.start_file("meta.xml", SimpleFileOptions::default())
        .unwrap();
    zw.write_all(META.as_bytes()).unwrap();
    zw.start_file("settings.xml", SimpleFileOptions::default())
        .unwrap();
    zw.write_all(b"<office:document-settings/>").unwrap();
    zw.start_file("Thumbnails/thumbnail.png", SimpleFileOptions::default())
        .unwrap();
    zw.write_all(b"\x89PNG-fake").unwrap();
    zw.finish().unwrap();
    path
}

#[test]
fn odt_handler_full_roundtrip() {
    let h = OdtHandler;
    assert_eq!(FormatHandler::name(&h), "odt");
    let p = make_fixture();
    let p = p.to_str().unwrap();

    let parts = h.inventory(p).unwrap();
    assert!(parts.iter().any(|r| r.class == "odf-mimetype"));
    assert!(parts.iter().any(|r| r.class == "odf-meta"));
    assert!(parts.iter().any(|r| r.class == "odf-settings"));
    assert!(parts.iter().any(|r| r.class == "thumbnail"));

    let keys = h.key_inventory(p).unwrap();
    let creator = keys
        .iter()
        .find(|k| k.key == "creator")
        .expect("creator key");
    assert_eq!(creator.value, "David J. Balchunas");
    assert_eq!(creator.risk, quill::scrub::keys::Risk::Identifying);
    assert!(keys
        .iter()
        .any(|k| k.key == "generator" && k.risk == quill::scrub::keys::Risk::Behavioral));
    assert!(keys
        .iter()
        .any(|k| k.key == "user-defined" && k.risk == quill::scrub::keys::Risk::AiProvenance));

    let out = std::env::temp_dir().join("quill-odt-out.odt");
    let out = out.to_str().unwrap();
    let (report, report_path) = h.scrub(p, out, Policy::Safe, None).unwrap();
    assert!(report
        .iter()
        .any(|r| r.key == "creator" && r.action.contains("replaced")));
    assert!(report
        .iter()
        .any(|r| r.key == "generator" && r.action.contains("replaced")));
    assert!(report
        .iter()
        .any(|r| r.key == "user-defined" && r.action.contains("AI")));
    assert!(report
        .iter()
        .any(|r| r.part == "Thumbnails/thumbnail.png" && r.action == "removed"));
    assert!(std::path::Path::new(&report_path).exists());

    // Output zip: mimetype first and stored, meta rewritten, settings kept.
    let file = std::fs::File::open(out).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    assert_eq!(zip.name_for_index(0).unwrap(), "mimetype");
    let mut meta = String::new();
    zip.by_name("meta.xml")
        .unwrap()
        .read_to_string(&mut meta)
        .unwrap();
    assert!(meta.contains("[REDACTED]"), "creator redacted");
    assert!(meta.contains("quill/odf"), "generator normalized");
    assert!(
        meta.contains("1970-01-01T00:00:00Z"),
        "creation-date normalized"
    );
    assert!(!meta.contains("CopilotSession"), "AI user-defined removed");
    assert!(meta.contains("Family Budget"), "structural title kept");
    assert!(
        zip.by_name("settings.xml").is_ok(),
        "settings kept under safe"
    );
}

#[test]
fn odt_deep_removes_settings() {
    let h = OdtHandler;
    let p = make_fixture();
    let p = p.to_str().unwrap();
    let out = std::env::temp_dir().join("quill-odt-deep.odt");
    let out = out.to_str().unwrap();
    let (report, _) = h.scrub(p, out, Policy::Deep, None).unwrap();
    assert!(report
        .iter()
        .any(|r| r.part == "settings.xml" && r.action == "removed"));
    let file = std::fs::File::open(out).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    assert!(
        zip.by_name("settings.xml").is_err(),
        "settings removed on deep"
    );
}
