// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! M5 parity contract: the same logical document expressed in DOCX, ODT, RTF
//! and PDF must classify, scrub and report identically at the concept level.

use lopdf::{Dictionary, Document as PdfDocument, Object, Stream};
use quill::scrub::format::FormatHandler;
use quill::scrub::keys::Risk;
use quill::scrub::odt::OdtHandler;
use quill::scrub::pdf::PdfHandler;
use quill::scrub::rtf::RtfHandler;
use quill::scrub::scrub::Policy;
use quill::scrub::{docx::DocxHandler, scrub::ReportEntry};
use std::io::Write;
use zip::write::SimpleFileOptions;

// ---------------------------------------------------------------- fixtures

fn zip_add(zw: &mut zip::ZipWriter<std::fs::File>, name: &str, body: &str, stored: bool) {
    let opts = if stored {
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)
    } else {
        SimpleFileOptions::default()
    };
    zw.start_file(name, opts).unwrap();
    zw.write_all(body.as_bytes()).unwrap();
}

fn make_docx() -> std::path::PathBuf {
    let path = std::env::temp_dir().join("quill-parity.docx");
    let file = std::fs::File::create(&path).unwrap();
    let mut zw = zip::ZipWriter::new(file);
    zip_add(
        &mut zw,
        "[Content_Types].xml",
        "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"a\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"b\"/><Override PartName=\"/docProps/app.xml\" ContentType=\"b\"/><Override PartName=\"/word/document.xml\" ContentType=\"b\"/></Types>",
        false,
    );
    zip_add(
        &mut zw,
        "_rels/.rels",
        "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>",
        false,
    );
    zip_add(
        &mut zw,
        "docProps/core.xml",
        "<?xml version=\"1.0\"?><cp:coreProperties xmlns:cp=\"c\" xmlns:dc=\"d\" xmlns:dcterms=\"t\"><dc:title>Family Budget</dc:title><dc:creator>David J. Balchunas</dc:creator><cp:lastModifiedBy>Copilot</cp:lastModifiedBy><cp:keywords>budget, family</cp:keywords><dcterms:created>2026-10-17T09:00:00Z</dcterms:created><dcterms:modified>2026-10-17T11:30:00Z</dcterms:modified></cp:coreProperties>",
        false,
    );
    zip_add(
        &mut zw,
        "docProps/app.xml",
        "<?xml version=\"1.0\"?><Properties xmlns=\"e\"><Application>Microsoft Office Word</Application><Company>Balchunas Sustainability</Company></Properties>",
        false,
    );
    zip_add(
        &mut zw,
        "word/document.xml",
        "<?xml version=\"1.0\"?><w:document xmlns:w=\"w\"><w:body><w:p><w:r><w:t>jestermaxxing</w:t></w:r></w:p></w:body></w:document>",
        false,
    );
    zw.finish().unwrap();
    path
}

fn make_odt() -> std::path::PathBuf {
    let path = std::env::temp_dir().join("quill-parity.odt");
    let file = std::fs::File::create(&path).unwrap();
    let mut zw = zip::ZipWriter::new(file);
    zip_add(
        &mut zw,
        "mimetype",
        "application/vnd.oasis.opendocument.text",
        true,
    );
    zip_add(
        &mut zw,
        "meta.xml",
        "<?xml version=\"1.0\"?><office:document-meta xmlns:office=\"o\" xmlns:meta=\"m\" xmlns:dc=\"d\"><office:meta><dc:title>Family Budget</dc:title><dc:creator>David J. Balchunas</dc:creator><meta:generator>LibreOffice/25.8</meta:generator><meta:creation-date>2026-10-17T09:00:00Z</meta:creation-date><meta:keyword>budget, family</meta:keyword><meta:user-defined meta:name=\"CopilotSession\">abc123</meta:user-defined></office:meta></office:document-meta>",
        false,
    );
    zip_add(&mut zw, "content.xml", "<?xml version=\"1.0\"?><office:document-content><office:body><w:p>jestermaxxing</w:p></office:body></office:document-content>", false);
    zw.finish().unwrap();
    path
}

fn make_rtf() -> std::path::PathBuf {
    let path = std::env::temp_dir().join("quill-parity.rtf");
    std::fs::write(
        &path,
        concat!(
            "{\\rtf1\\ansi}
",
            "{\\info{\\title Family Budget}{\\author David J. Balchunas}
",
            "{\\company Balchunas Sustainability}{\\keywords budget, family}
",
            "{\\doccomm drafted with Copilot}{\\creatim\\yr2026\\mo10\\dy17}
",
            "{\\*\\generator LibreOffice 25.8}}
",
            "jestermaxxing\n}",
        ),
    )
    .unwrap();
    path
}

fn make_pdf() -> std::path::PathBuf {
    let mut doc = PdfDocument::new();
    let xmp = concat!(
        "<?xpacket?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\">",
        "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">",
        "<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">",
        "<dc:title>Family Budget</dc:title><dc:creator>David J. Balchunas</dc:creator>",
        "<xmp:CreatorTool xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\">Copilot</xmp:CreatorTool>",
        "</rdf:Description></rdf:RDF></x:xmpmeta>"
    );
    let mut sd = Dictionary::new();
    sd.set("Type", Object::Name("Metadata".into()));
    sd.set("Subtype", Object::Name("XML".into()));
    let stream_id = doc.add_object(Stream::new(sd, xmp.as_bytes().to_vec()));
    let mut pages = Dictionary::new();
    pages.set("Type", Object::Name("Pages".into()));
    pages.set("Count", Object::Integer(0));
    let pages_id = doc.add_object(Object::Dictionary(pages));
    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name("Catalog".into()));
    catalog.set("Pages", Object::Reference(pages_id));
    catalog.set("Metadata", Object::Reference(stream_id));
    let catalog_id = doc.add_object(Object::Dictionary(catalog));
    let mut info = Dictionary::new();
    info.set(
        "Title",
        Object::String("Family Budget".into(), Default::default()),
    );
    info.set(
        "Author",
        Object::String("David J. Balchunas".into(), Default::default()),
    );
    info.set(
        "Producer",
        Object::String("MacOS Quartz".into(), Default::default()),
    );
    info.set(
        "CreationDate",
        Object::String("D:20261017120000Z".into(), Default::default()),
    );
    info.set(
        "Keywords",
        Object::String("budget, family".into(), Default::default()),
    );
    let info_id = doc.add_object(Object::Dictionary(info));
    doc.trailer.set("Info", Object::Reference(info_id));
    doc.trailer.set("Root", Object::Reference(catalog_id));
    let path = std::env::temp_dir().join("quill-parity.pdf");
    doc.save(&path).unwrap();
    path
}

// ---------------------------------------------------------------- contract

struct Contract<'a> {
    name: &'a str,
    // Used by the P2 parity extension (check-result contract).
    #[allow(dead_code)]
    handler: &'a dyn FormatHandler,
    path: String,
    /// concept -> (key name in that format's key inventory)
    creator: &'a str,
    generator: &'a str,
    timestamp: &'a str,
    keywords: &'a str,
    title: &'a str,
    ai: &'a str,
}

fn find_key<'a>(
    rows: &'a [quill::scrub::keys::KeyRow],
    key: &str,
) -> &'a quill::scrub::keys::KeyRow {
    rows.iter()
        .find(|r| r.key == key)
        .unwrap_or_else(|| panic!("[{key}] concept key '{key}' missing"))
}

fn entry<'a>(report: &'a [ReportEntry], key: &str) -> &'a ReportEntry {
    report
        .iter()
        .find(|r| r.key == key)
        .unwrap_or_else(|| panic!("report missing '{key}'"))
}

fn ai_gone(report: &[ReportEntry], c: &Contract) -> bool {
    report
        .iter()
        .any(|r| r.key == c.ai && r.action.starts_with("removed"))
        || report
            .iter()
            .any(|r| r.action.starts_with("removed") && r.part.to_lowercase().contains("xmp"))
}

fn contract(h: &dyn FormatHandler, c: &Contract) {
    // 1. Risk parity: same concept, same class, every format.
    let keys = h.key_inventory(&c.path).unwrap();
    assert_eq!(
        find_key(&keys, c.creator).risk,
        Risk::Identifying,
        "{} creator",
        c.name
    );
    assert_eq!(
        find_key(&keys, c.generator).risk,
        Risk::Behavioral,
        "{} generator",
        c.name
    );
    assert_eq!(
        find_key(&keys, c.timestamp).risk,
        Risk::Behavioral,
        "{} timestamp",
        c.name
    );
    assert_eq!(
        find_key(&keys, c.keywords).risk,
        Risk::Behavioral,
        "{} keywords",
        c.name
    );
    assert_eq!(
        find_key(&keys, c.title).risk,
        Risk::Structural,
        "{} title",
        c.name
    );
    assert_eq!(
        find_key(&keys, c.ai).risk,
        Risk::AiProvenance,
        "{} ai marker",
        c.name
    );

    // 2. Safe: identifying redacted, behavioral normalized-or-removed,
    //    AI removed, structural untouched. Report hygiene everywhere:
    //    removed => empty new value, replaced => non-empty.
    let out = std::env::temp_dir().join(format!("quill-parity-{}-safe.out", c.name));
    let (safe_report, _) = h
        .scrub(&c.path, out.to_str().unwrap(), Policy::Safe, None)
        .unwrap();
    assert_eq!(entry(&safe_report, c.creator).action, "replaced");
    assert_eq!(entry(&safe_report, c.creator).new, "[REDACTED]");
    let gen = entry(&safe_report, c.generator);
    assert!(
        gen.action.starts_with("replaced") || gen.action.starts_with("removed"),
        "{} generator action",
        c.name
    );
    let ts = entry(&safe_report, c.timestamp);
    assert!(
        ts.action.starts_with("replaced") || ts.action.starts_with("removed"),
        "{} timestamp action",
        c.name
    );
    assert!(ai_gone(&safe_report, c), "{} ai provenance must go", c.name);
    assert!(
        safe_report.iter().all(|r| r.schema_version == 1),
        "{} report entries must carry schema_version 1",
        c.name
    );
    assert!(
        !safe_report.iter().any(|r| r.key == c.title),
        "{} structural must not be touched",
        c.name
    );
    // A replaced row may carry an empty new value (keywords cleared to "");
    // a removed row must not invent one.
    for r in &safe_report {
        if r.action.starts_with("removed") {
            assert_eq!(r.new, "", "{} removed row must have empty new", c.name);
        }
    }

    // 3. Deep: everything except structural is removed.
    let out = std::env::temp_dir().join(format!("quill-parity-{}-deep.out", c.name));
    let (deep_report, _) = h
        .scrub(&c.path, out.to_str().unwrap(), Policy::Deep, None)
        .unwrap();
    for concept in [c.creator, c.generator, c.timestamp, c.keywords] {
        assert!(
            deep_report
                .iter()
                .any(|r| r.key == concept && r.action.starts_with("removed")),
            "{} deep must remove {concept}",
            c.name
        );
    }
    assert!(
        ai_gone(&deep_report, c),
        "{} deep must remove ai provenance",
        c.name
    );
    assert!(
        !deep_report.iter().any(|r| r.key == c.title),
        "{} structural survives deep",
        c.name
    );

    // 4. Custom: no edits at all.
    let out = std::env::temp_dir().join(format!("quill-parity-{}-custom.out", c.name));
    let (custom_report, _) = h
        .scrub(&c.path, out.to_str().unwrap(), Policy::Custom, None)
        .unwrap();
    assert!(
        custom_report.is_empty(),
        "{} custom policy must keep everything, got {custom_report:?}",
        c.name
    );
}

#[test]
fn docx_odt_rtf_pdf_parity() {
    let docx = make_docx();
    let odt = make_odt();
    let rtf = make_rtf();
    let pdf = make_pdf();

    contract(
        &DocxHandler,
        &Contract {
            name: "docx",
            handler: &DocxHandler,
            path: docx.to_str().unwrap().into(),
            creator: "creator",
            generator: "Application",
            timestamp: "modified",
            keywords: "keywords",
            title: "title",
            ai: "lastModifiedBy",
        },
    );
    contract(
        &OdtHandler,
        &Contract {
            name: "odt",
            handler: &OdtHandler,
            path: odt.to_str().unwrap().into(),
            creator: "creator",
            generator: "generator",
            timestamp: "creation-date",
            keywords: "keyword",
            title: "title",
            ai: "user-defined",
        },
    );
    contract(
        &RtfHandler,
        &Contract {
            name: "rtf",
            handler: &RtfHandler,
            path: rtf.to_str().unwrap().into(),
            creator: "author",
            generator: "generator",
            timestamp: "creatim",
            keywords: "keywords",
            title: "title",
            ai: "doccomm",
        },
    );
    contract(
        &PdfHandler,
        &Contract {
            name: "pdf",
            handler: &PdfHandler,
            path: pdf.to_str().unwrap().into(),
            creator: "Author",
            generator: "Producer",
            timestamp: "CreationDate",
            keywords: "Keywords",
            title: "title",
            ai: "CreatorTool",
        },
    );
}
