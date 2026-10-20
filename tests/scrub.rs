// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

use quill::scrub::keys::Risk;
use quill::scrub::scrub::{scrub_bytes, Policy};
use std::io::{Read, Write};
use zip::write::SimpleFileOptions;

fn fixture() -> Vec<(String, Vec<u8>)> {
    let core = "<cp:coreProperties><dc:creator>David J. Balchunas</dc:creator><cp:lastModifiedBy>David</cp:lastModifiedBy><cp:lastPrinted>2026-10-01</cp:lastPrinted><dc:title>Sermon Notes</dc:title><ext:copilotReview>yes</ext:copilotReview></cp:coreProperties>".to_string();
    let app = "<Properties><Company>Balchunas Sustainability</Company><Manager>Dad</Manager><TotalTime>357</TotalTime><Template>Normal.dotm</Template></Properties>".to_string();
    let settings = "<w:settings><w:rsids><w:rsid w:val=\"00A1B2C3\"/><w:rsid w:val=\"00D4E5F6\"/></w:rsids><w:proofState w:spelling=\"clean\"/></w:settings>".to_string();
    let document = "<w:document><w:p w:rsidR=\"00A1B2C3\" w:rsidRDefault=\"00D4E5F6\"><w:t>hello</w:t></w:p></w:document>".to_string();
    let custom = "<my:aiMetadata><generatedBy>Copilot</generatedBy></my:aiMetadata>".to_string();
    vec![
        ("[Content_Types].xml".into(), b"<Types/>".to_vec()),
        ("docProps/core.xml".into(), core.into_bytes()),
        ("docProps/app.xml".into(), app.into_bytes()),
        ("word/settings.xml".into(), settings.into_bytes()),
        ("word/document.xml".into(), document.into_bytes()),
        ("customXml/ai-item.xml".into(), custom.into_bytes()),
    ]
}

#[test]
fn safe_scrub_redacts_normalizes_removes() {
    let (out, report) = scrub_bytes(fixture(), Policy::Safe, None).unwrap();
    // customXml AI part dropped entirely
    assert!(!out.iter().any(|(n, _)| n == "customXml/ai-item.xml"));
    let core = String::from_utf8(
        out.iter()
            .find(|(n, _)| n == "docProps/core.xml")
            .unwrap()
            .1
            .clone(),
    )
    .unwrap();
    assert!(core.contains("[REDACTED]"), "creator redacted: {core}");
    assert!(
        core.contains("<dc:title>Sermon Notes</dc:title>"),
        "structural kept"
    );
    assert!(!core.contains("copilotReview"), "AI key removed");
    let app = String::from_utf8(
        out.iter()
            .find(|(n, _)| n == "docProps/app.xml")
            .unwrap()
            .1
            .clone(),
    )
    .unwrap();
    assert!(
        app.contains("<TotalTime>0</TotalTime>"),
        "totaltime normalized: {app}"
    );
    let settings = String::from_utf8(
        out.iter()
            .find(|(n, _)| n == "word/settings.xml")
            .unwrap()
            .1
            .clone(),
    )
    .unwrap();
    assert!(
        !settings.contains("w:rsids"),
        "rsid block removed: {settings}"
    );
    assert!(settings.contains("proofState"), "structural attr kept");
    let document = String::from_utf8(
        out.iter()
            .find(|(n, _)| n == "word/document.xml")
            .unwrap()
            .1
            .clone(),
    )
    .unwrap();
    assert!(
        !document.contains("w:rsid"),
        "rsid attrs removed: {document}"
    );
    assert!(document.contains("<w:t>hello</w:t>"), "content intact");
    // report covers every change
    let keys: Vec<&str> = report.iter().map(|r| r.key.as_str()).collect();
    assert!(keys.contains(&"creator"));
    assert!(keys.contains(&"lastModifiedBy"));
    assert!(keys.contains(&"TotalTime"));
    assert!(keys.contains(&"w:rsids"));
}

#[test]
fn deep_scrub_removes_identifying_and_behavioral() {
    let (out, _report) = scrub_bytes(fixture(), Policy::Deep, None).unwrap();
    let core = String::from_utf8(
        out.iter()
            .find(|(n, _)| n == "docProps/core.xml")
            .unwrap()
            .1
            .clone(),
    )
    .unwrap();
    assert!(!core.contains("Balchunas"), "creator gone: {core}");
}

#[test]
fn roundtrip_zip_opens_and_parses() {
    let (out, _) = scrub_bytes(fixture(), Policy::Safe, None).unwrap();
    let buf = std::env::temp_dir().join("quill-scrub-roundtrip.docx");
    {
        let f = std::fs::File::create(&buf).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        for (n, b) in &out {
            zw.start_file(n.as_str(), SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b).unwrap();
        }
        zw.finish().unwrap();
    }
    let f = std::fs::File::open(&buf).unwrap();
    let mut z = zip::ZipArchive::new(f).unwrap();
    assert_eq!(z.len(), 5); // one part removed
    let mut doc = String::new();
    z.by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut doc)
        .unwrap();
    assert!(doc.starts_with("<w:document"));
}

#[test]
fn custom_policy_controls_keys() {
    let mut map = std::collections::BTreeMap::new();
    map.insert(
        "dc:title".to_string(),
        quill::scrub::scrub::CustomAction::Word("keep".into()),
    );
    map.insert(
        "TotalTime".to_string(),
        quill::scrub::scrub::CustomAction::Replace {
            replace: "42".into(),
        },
    );
    let (out, report) = scrub_bytes(fixture(), Policy::Custom, Some(map)).unwrap();
    let app = String::from_utf8(
        out.iter()
            .find(|(n, _)| n == "docProps/app.xml")
            .unwrap()
            .1
            .clone(),
    )
    .unwrap();
    assert!(
        app.contains("<TotalTime>42</TotalTime>"),
        "custom replace: {app}"
    );
    assert!(report
        .iter()
        .any(|r| r.key == "TotalTime" && r.action.contains("replaced")));
    assert!(!report.iter().any(|r| r.key == "dc:title"));
    assert!(String::from_utf8(
        out.iter()
            .find(|(n, _)| n == "docProps/core.xml")
            .unwrap()
            .1
            .clone()
    )
    .unwrap()
    .contains("<dc:title>Sermon Notes</dc:title>"));
    // unused risk classification still reachable for tests
    let _ = Risk::Structural;
}

#[test]
fn report_json_carries_schema_version_1() {
    let (_out, report) = scrub_bytes(fixture(), Policy::Safe, None).unwrap();
    assert!(!report.is_empty(), "report must not be empty");
    let json = serde_json::to_string_pretty(&report).unwrap();
    assert!(
        json.contains("\"schema_version\": 1"),
        "every entry must carry schema_version 1: {json}"
    );
    assert!(report.iter().all(|r| r.schema_version == 1));
}
