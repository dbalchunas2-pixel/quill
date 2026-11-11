// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

use quill::scrub::scrub::{scrub_bytes, Policy};

fn fixture_with_content_types_override() -> Vec<(String, Vec<u8>)> {
    let content_types = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/customXml/ai-item.xml" ContentType="application/xml"/>
</Types>"#;

    let document = "<w:document><w:body><w:p><w:t>Hello</w:t></w:p></w:body></w:document>";
    let ai_custom = "<my:aiMetadata><generatedBy>Copilot</generatedBy></my:aiMetadata>";

    vec![
        (
            "[Content_Types].xml".into(),
            content_types.as_bytes().to_vec(),
        ),
        ("word/document.xml".into(), document.as_bytes().to_vec()),
        (
            "customXml/ai-item.xml".into(),
            ai_custom.as_bytes().to_vec(),
        ),
    ]
}

#[test]
fn scrub_removes_stale_content_type_override_for_removed_part() {
    let (out, _report) = scrub_bytes(fixture_with_content_types_override(), Policy::Safe, None)
        .expect("scrub should succeed");

    assert!(
        !out.iter().any(|(name, _)| name == "customXml/ai-item.xml"),
        "custom XML part should be removed"
    );

    let content_types = String::from_utf8(
        out.iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("[Content_Types].xml"))
            .expect("[Content_Types].xml should exist")
            .1
            .clone(),
    )
    .expect("[Content_Types].xml should be valid UTF-8");

    assert!(
        !content_types.contains("/customXml/ai-item.xml"),
        "stale override should be removed: {content_types}"
    );
    assert!(
        content_types.contains("/word/document.xml"),
        "unrelated overrides should remain: {content_types}"
    );
}

#[test]
fn scrubbed_docx_zip_round_trip_has_valid_xml_and_override_targets() {
    use quick_xml::{events::Event, Reader};
    use std::io::{Cursor, Read, Write};
    use zip::write::SimpleFileOptions;

    let (parts, _) =
        scrub_bytes(fixture_with_content_types_override(), Policy::Safe, None).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in &parts {
        writer
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    let mut archive = zip::ZipArchive::new(writer.finish().unwrap()).unwrap();
    let names: std::collections::HashSet<String> =
        archive.file_names().map(str::to_string).collect();
    for i in 0..archive.len() {
        let mut part = archive.by_index(i).unwrap();
        let is_content_types = part.name() == "[Content_Types].xml";
        let mut xml = String::new();
        part.read_to_string(&mut xml).unwrap();
        let mut reader = Reader::from_str(&xml);
        loop {
            match reader.read_event().expect("scrubbed XML must parse") {
                Event::Eof => break,
                Event::Start(e) | Event::Empty(e) if is_content_types => {
                    if e.local_name().as_ref() == "Override" {
                        let target = e
                            .attributes()
                            .map(Result::unwrap)
                            .find(|a| a.key.as_ref() == "PartName")
                            .unwrap();
                        assert!(names.contains(target.value.trim_start_matches('/')));
                    }
                }
                _ => {}
            }
        }
    }
}
