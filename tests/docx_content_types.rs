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
