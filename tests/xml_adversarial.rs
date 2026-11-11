// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

use quick_xml::{events::Event, Reader};
use quill::scrub::{
    docx::DocxHandler,
    format::FormatHandler,
    keys::{scan_part, Risk},
    odt::OdtHandler,
    scrub::{scrub_bytes, CustomAction, Policy},
};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
};
use zip::write::SimpleFileOptions;

const META: &str = r#"<?xml version="1.0"?>
<root xmlns:dc="urn:dc" xmlns:meta="urn:meta" note="a > b">
  <group><dc:creator note="a > b"><![CDATA[Alice & Bob]]></dc:creator>
  <dc:title><![CDATA[Title > subtitle]]></dc:title></group>
  <meta:creation-date>
2026-10-20
</meta:creation-date>
  <meta:generator>LibreOffice</meta:generator>
</root>"#;

fn well_formed(xml: &str) {
    let mut reader = Reader::from_str(xml);
    let mut depth = 0;
    loop {
        match reader.read_event().expect("valid XML") {
            Event::Start(e) => {
                for a in e.attributes() {
                    a.expect("valid attribute");
                }
                depth += 1;
            }
            Event::Empty(e) => {
                for a in e.attributes() {
                    a.expect("valid attribute");
                }
            }
            Event::End(_) => {
                assert!(depth > 0);
                depth -= 1;
            }
            Event::Eof => {
                assert_eq!(depth, 0);
                break;
            }
            _ => {}
        }
    }
}

#[test]
fn adversarial_metadata_round_trip_docx_and_odt() {
    for (format, handler, part) in [
        (
            "docx",
            &DocxHandler as &dyn FormatHandler,
            "docProps/core.xml",
        ),
        ("odt", &OdtHandler as &dyn FormatHandler, "meta.xml"),
    ] {
        let dir = std::env::temp_dir().join(format!(
            "quill-xml-adversarial-{}-{format}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join(format!("input.{format}"));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&input).unwrap());
        zip.start_file(part, SimpleFileOptions::default()).unwrap();
        zip.write_all(META.as_bytes()).unwrap();
        zip.finish().unwrap();
        let inventory = handler.key_inventory(input.to_str().unwrap()).unwrap();
        assert!(inventory
            .iter()
            .any(|r| r.key == "creator" && r.risk == Risk::Identifying));
        assert!(inventory
            .iter()
            .any(|r| r.key == "title" && r.risk == Risk::Structural));
        assert!(inventory.iter().any(|r| r.key == "creation-date"));
        for policy in [Policy::Safe, Policy::Deep, Policy::Custom] {
            let output = dir.join(format!("{policy:?}.{format}"));
            let custom = BTreeMap::from([(
                "creator".into(),
                CustomAction::Replace {
                    replace: "A & B < C".into(),
                },
            )]);
            let (report, _) = handler
                .scrub(
                    input.to_str().unwrap(),
                    output.to_str().unwrap(),
                    policy,
                    (policy == Policy::Custom).then_some(&custom),
                )
                .unwrap();
            let mut zip = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
            let mut xml = String::new();
            zip.by_name(part).unwrap().read_to_string(&mut xml).unwrap();
            well_formed(&xml);
            assert!(xml.contains("<![CDATA[Title > subtitle]]>"));
            let row = report.iter().find(|r| r.key == "creator").unwrap();
            assert_eq!(row.schema_version, 1);
            assert!(row.old.contains("Alice & Bob"));
            match policy {
                Policy::Safe => assert!(xml.contains("[REDACTED]")),
                Policy::Deep => assert!(!xml.contains("dc:creator")),
                Policy::Custom => {
                    assert_eq!(row.new, "A & B < C");
                    assert!(xml.contains("A &amp; B &lt; C"));
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn adversarial_docx_attributes_sections_and_people() {
    let document = r#"<w:document xmlns:w="urn:w"><w:body><w:p note='a > b w:rsidFake="keep"' w:rsidR = '123'><w:r><w:t><![CDATA[Hello > world]]></w:t></w:r></w:p></w:body></w:document>"#;
    let settings = r#"<w:settings xmlns:w="urn:w"><w:rsids note=">"><w:rsids><w:rsid w:val="123"/></w:rsids></w:rsids><w:keep/></w:settings>"#;
    let people = r#"<w:people xmlns:w="urn:w"><w:person note=">" w:author = 'Alice'><w:info><w:name>Alice</w:name></w:info></w:person><w:person w:author="Bob"/></w:people>"#;
    let mut keys = Vec::new();
    scan_part("word/settings.xml", document.as_bytes(), &mut keys);
    assert_eq!(
        keys.iter().filter(|r| r.key.starts_with("w:rsid")).count(),
        1
    );
    let (parts, report) = scrub_bytes(
        vec![
            ("word/document.xml".into(), document.as_bytes().to_vec()),
            ("word/settings.xml".into(), settings.as_bytes().to_vec()),
            ("word/people.xml".into(), people.as_bytes().to_vec()),
        ],
        Policy::Deep,
        None,
    )
    .unwrap();
    for (_, bytes) in &parts {
        well_formed(std::str::from_utf8(bytes).unwrap());
    }
    let doc = std::str::from_utf8(&parts[0].1).unwrap();
    assert!(!doc.contains("w:rsidR"));
    assert!(doc.contains("w:rsidFake=&quot;keep&quot;"));
    assert!(doc.contains("<![CDATA[Hello > world]]>"));
    assert!(!std::str::from_utf8(&parts[1].1)
        .unwrap()
        .contains("w:rsids"));
    assert!(!std::str::from_utf8(&parts[2].1)
        .unwrap()
        .contains("w:person "));
    assert!(report
        .iter()
        .any(|r| r.key == "w:rsid*" && r.old == "1 attributes"));
    assert!(report.iter().any(|r| r.key == "w:person"));
}
