// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

use lopdf::{Dictionary, Document, Object, Stream};
use quill::scrub::format::FormatHandler;
use quill::scrub::pdf::PdfHandler;
use quill::scrub::scrub::Policy;

fn make_fixture() -> std::path::PathBuf {
    let mut doc = Document::new();

    // Catalog with an XMP Metadata stream
    let xmp = concat!(
        "<?xpacket?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\">",
        "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">",
        "<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">",
        "<dc:title>Secret Notes</dc:title><dc:creator>David Balchunas</dc:creator>",
        "<xmp:CreatorTool xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\">Copilot</xmp:CreatorTool>",
        "</rdf:Description></rdf:RDF></x:xmpmeta>"
    );
    let mut stream_dict = Dictionary::new();
    stream_dict.set("Type", Object::Name("Metadata".into()));
    stream_dict.set("Subtype", Object::Name("XML".into()));
    let stream = Stream::new(stream_dict, xmp.as_bytes().to_vec());
    let stream_id = doc.add_object(stream);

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
        "Creator",
        Object::String("Microsoft Word".into(), Default::default()),
    );
    info.set(
        "CreationDate",
        Object::String("D:20261017120000Z".into(), Default::default()),
    );
    let info_id = doc.add_object(Object::Dictionary(info));
    doc.trailer.set("Info", Object::Reference(info_id));
    doc.trailer.set("Root", Object::Reference(catalog_id));

    let path = std::env::temp_dir().join("quill-pdf-fixture.pdf");
    doc.save(&path).unwrap();
    path
}

fn object_str(o: &Object) -> String {
    match o {
        Object::String(b, _) => String::from_utf8_lossy(b).to_string(),
        _ => String::new(),
    }
}

#[test]
fn pdf_handler_full_roundtrip() {
    let h = PdfHandler;
    assert_eq!(FormatHandler::name(&h), "pdf");
    let p = make_fixture();
    let p = p.to_str().unwrap();

    let parts = h.inventory(p).unwrap();
    assert!(parts.iter().any(|r| r.class == "pdf-info"));
    assert!(parts.iter().any(|r| r.class == "pdf-xmp"));
    assert!(parts.iter().any(|r| r.class == "pdf-pages"));

    let keys = h.key_inventory(p).unwrap();
    let author = keys.iter().find(|k| k.key == "Author").expect("Author key");
    assert_eq!(author.value, "David J. Balchunas");
    assert_eq!(author.risk, quill::scrub::keys::Risk::Identifying);
    assert!(keys
        .iter()
        .any(|k| k.key == "CreatorTool" && k.risk == quill::scrub::keys::Risk::AiProvenance));
    assert!(keys
        .iter()
        .any(|k| k.key == "title" && k.part == "Metadata (XMP)"));

    let out = std::env::temp_dir().join("quill-pdf-out.pdf");
    let out = out.to_str().unwrap();
    let (report, report_path) = h.scrub(p, out, Policy::Safe, None).unwrap();
    assert!(report
        .iter()
        .any(|r| r.key == "Author" && r.action.contains("replaced")));
    assert!(report
        .iter()
        .any(|r| r.part == "Metadata (XMP)" && r.action == "removed"));

    let cleaned = Document::load(out).unwrap();
    let info_obj = cleaned.trailer.get(b"Info").unwrap();
    let dict = match info_obj {
        Object::Reference(id) => cleaned.get_object(*id).unwrap().as_dict().unwrap().clone(),
        Object::Dictionary(d) => d.clone(),
        _ => panic!("bad info object"),
    };
    assert_eq!(object_str(dict.get(b"Author").unwrap()), "[REDACTED]");
    assert!(!dict.has(b"CreationDate"), "behavioral date removed");
    assert!(dict.has(b"Title"), "structural kept");

    let root_obj = cleaned.trailer.get(b"Root").unwrap();
    let root_dict = match root_obj {
        Object::Reference(id) => cleaned.get_object(*id).unwrap().as_dict().unwrap().clone(),
        Object::Dictionary(d) => d.clone(),
        _ => panic!("bad catalog object"),
    };
    assert!(!root_dict.has(b"Metadata"), "xmp stream removed");
    assert!(std::path::Path::new(&report_path).exists());
}
