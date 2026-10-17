// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

use std::io::Write;
use zip::write::SimpleFileOptions;

fn fixture_path() -> std::path::PathBuf {
    let mut p = std::env::temp_dir();
    p.push("quill-fixture-minimal.docx");
    p
}

fn make_fixture() -> std::path::PathBuf {
    let path = fixture_path();
    let file = std::fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default();
    for (name, body) in [
        ("[Content_Types].xml", "<Types/>"),
        ("word/document.xml", "<w:document/>"),
        ("word/styles.xml", "<w:styles/>"),
        ("docProps/core.xml", "<cp:coreProperties/>"),
        ("docProps/app.xml", "<Properties/>"),
        ("word/settings.xml", "<w:settings/>"),
    ] {
        zip.start_file(name, opts).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

#[test]
fn inventory_classifies_fixture_parts() {
    let path = make_fixture();
    let rows = quill::scrub::inventory::parts(path.to_str().unwrap()).unwrap();
    let class_of = |n: &str| {
        rows.iter()
            .find(|r| r.name == n)
            .unwrap_or_else(|| panic!("missing {n}"))
            .class
            .clone()
    };
    assert_eq!(class_of("word/document.xml"), "document");
    assert_eq!(class_of("word/styles.xml"), "styles");
    assert_eq!(class_of("docProps/core.xml"), "docProps-core");
    assert_eq!(class_of("docProps/app.xml"), "docProps-app");
    assert_eq!(class_of("word/settings.xml"), "settings");
    assert_eq!(rows.len(), 6);
}
