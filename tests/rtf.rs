// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

use quill::scrub::format::FormatHandler;
use quill::scrub::rtf::RtfHandler;
use quill::scrub::scrub::Policy;

const RTF: &str = r"{\rtf1\ansi\deff0
{\fonttbl{\f0 Times New Roman;}}
{\info{\title Family Budget}{\author David J. Balchunas}{\company Balchunas Sustainability}{\keywords budget, family}{\doccomm drafted with Copilot}{\creatim\yr2026\mo10\dy17\hr12}{\*\generator LibreOffice 25.8}}
Hello jestermaxxing world.
}
";

fn fixture() -> std::path::PathBuf {
    // Each test writes its own fixture: parallel writes to one file can
    // truncate it while another test inventories it.
    let p = std::env::temp_dir().join(format!(
        "quill-rtf-fixture-{}-{}.rtf",
        std::process::id(),
        std::thread::current().name().unwrap_or("test")
    ));
    std::fs::write(&p, RTF).unwrap();
    p
}

#[test]
fn rtf_handler_full_roundtrip() {
    let h = RtfHandler;
    assert_eq!(FormatHandler::name(&h), "rtf");
    let f = fixture();
    let p = f.to_str().unwrap();

    let parts = h.inventory(p).unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].class, "rtf");

    let keys = h.key_inventory(p).unwrap();
    let risk_of = |k: &str| {
        keys.iter()
            .find(|r| r.key == k)
            .unwrap_or_else(|| panic!("missing key {k}"))
            .risk
    };
    assert_eq!(risk_of("author"), quill::scrub::keys::Risk::Identifying);
    assert_eq!(risk_of("company"), quill::scrub::keys::Risk::Identifying);
    assert_eq!(risk_of("keywords"), quill::scrub::keys::Risk::Behavioral);
    assert_eq!(risk_of("generator"), quill::scrub::keys::Risk::Behavioral);
    assert_eq!(risk_of("doccomm"), quill::scrub::keys::Risk::AiProvenance);
    assert_eq!(risk_of("title"), quill::scrub::keys::Risk::Structural);

    let out = std::env::temp_dir().join("quill-rtf-out.rtf");
    let out = out.to_str().unwrap();
    let (report, report_path) = h.scrub(p, out, Policy::Safe, None).unwrap();
    assert!(report
        .iter()
        .any(|r| r.key == "author" && r.action == "replaced" && r.new == "[REDACTED]"));
    assert!(report
        .iter()
        .any(|r| r.key == "doccomm" && r.action == "removed"));
    assert!(report
        .iter()
        .any(|r| r.key == "creatim" && r.action.starts_with("removed")));
    assert!(report
        .iter()
        .any(|r| r.key == "generator" && r.action == "replaced" && r.new == "quill/rtf"));
    assert!(std::path::Path::new(&report_path).exists());

    let cleaned = std::fs::read_to_string(out).unwrap();
    assert!(
        cleaned.contains(r"{\author [REDACTED]}"),
        "author redacted in place"
    );
    assert!(
        cleaned.contains(r"{\company [REDACTED]}"),
        "company redacted in place"
    );
    assert!(cleaned.contains(r"{\keywords}"), "keywords emptied");
    assert!(!cleaned.contains("doccomm"), "doccomm group removed");
    assert!(!cleaned.contains("creatim"), "creatim group removed");
    assert!(
        cleaned.contains(r"{\*\generator quill/rtf}"),
        "generator normalized"
    );
    assert!(
        cleaned.contains(r"{\title Family Budget}"),
        "structural title kept"
    );
    assert!(cleaned.contains("jestermaxxing"), "body text untouched");
}

#[test]
fn rtf_deep_removes_identifying_groups() {
    let h = RtfHandler;
    let f = fixture();
    let p = f.to_str().unwrap();
    let out = std::env::temp_dir().join("quill-rtf-deep.rtf");
    let out = out.to_str().unwrap();
    let (report, _) = h.scrub(p, out, Policy::Deep, None).unwrap();
    assert!(report
        .iter()
        .any(|r| r.key == "author" && r.action == "removed"));
    let cleaned = std::fs::read_to_string(out).unwrap();
    assert!(
        !cleaned.contains("David J. Balchunas"),
        "author gone entirely"
    );
    assert!(
        !cleaned.contains("Balchunas Sustainability"),
        "company gone"
    );
    assert!(
        cleaned.contains(r"{\title Family Budget}"),
        "title survives deep"
    );
}
