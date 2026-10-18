// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! Fix-command end-to-end tests: safe fixes apply, reports land, and the
//! containers keep their structure.

use std::io::{Read, Write};
use zip::write::SimpleFileOptions;

fn quill_fix(args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn zip_part(path: &std::path::Path, name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut buf = Vec::new();
    zip.by_name(name).unwrap().read_to_end(&mut buf).unwrap();
    String::from_utf8(buf).unwrap()
}

fn fixture_docx(path: &std::path::Path, body: &str) {
    let file = std::fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file("word/document.xml", SimpleFileOptions::default())
        .unwrap();
    let xml = format!(
        "<w:document><w:body><w:p><w:r><w:t>{}</w:t></w:r></w:p></w:body></w:document>",
        body
    );
    zip.write_all(xml.as_bytes()).unwrap();
    zip.finish().unwrap();
}

#[test]
fn fix_txt_noninteractive_applies_safe_fixes() {
    let dir = std::env::temp_dir().join(format!("quill-fix-txt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("note.txt");
    std::fs::write(&src, "Thsi is a docuemnt.\n").unwrap();

    let (ok, _out, err) = quill_fix(&[
        "fix",
        src.to_str().unwrap(),
        "--output",
        dir.join("note.fixed.txt").to_str().unwrap(),
    ]);
    assert!(ok, "{err}");

    let fixed = std::fs::read_to_string(dir.join("note.fixed.txt")).unwrap();
    assert!(fixed.contains("This is a document."), "{fixed}");
    assert!(!fixed.contains("Thsi"), "{fixed}");

    // Report in the existing format: entries with part/key/old/new/action.
    let report = std::fs::read_to_string(dir.join("note.fixed.txt.report.json")).unwrap();
    assert!(report.contains("\"key\": \"SpellCheck\""), "{report}");
    assert!(report.contains("\"action\": \"replace\""), "{report}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn fix_docx_rewrites_xml_preserving_structure() {
    let dir = std::env::temp_dir().join(format!("quill-fix-docx-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("report.docx");
    fixture_docx(&src, "Thsi is a docuemnt.");

    let out = dir.join("report.fixed.docx");
    let (ok, _o, err) = quill_fix(&[
        "fix",
        src.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
        "--json",
    ]);
    assert!(ok, "{err}");

    // XML structure preserved, text fixed.
    let xml = zip_part(&out, "word/document.xml");
    assert!(xml.starts_with("<w:document>"), "{xml}");
    assert!(xml.contains("<w:body>"), "{xml}");
    assert!(xml.contains("This is a document."), "{xml}");

    // The fixed file re-checks clean.
    let (ok2, stdout2, err2) = quill_fix(&["check", out.to_str().unwrap(), "--json"]);
    assert!(ok2, "{err2}");
    let _ = stdout2;
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn fix_rtf_splices_bytes() {
    let dir = std::env::temp_dir().join(format!("quill-fix-rtf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("memo.rtf");
    std::fs::write(&src, r"{\rtf1 Thsi is a docuemnt.\par}").unwrap();

    let out = dir.join("memo.fixed.rtf");
    let (ok, _o, err) = quill_fix(&[
        "fix",
        src.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
    ]);
    assert!(ok, "{err}");

    let fixed = std::fs::read_to_string(&out).unwrap();
    assert!(fixed.contains("This is a document."), "{fixed}");
    assert!(fixed.starts_with(r"{\rtf1"), "{fixed}");
    assert!(fixed.ends_with(r"\par}"), "{fixed}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn fix_pdf_is_rejected() {
    let dir = std::env::temp_dir().join(format!("quill-fix-pdf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("doc.pdf");
    std::fs::write(&src, b"%PDF-1.4 stub").unwrap();
    let (ok, _o, err) = quill_fix(&["fix", src.to_str().unwrap()]);
    assert!(!ok, "pdf fix must fail");
    assert!(err.contains("PDF"), "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn fix_interactive_y_applies_and_n_skips() {
    let dir = std::env::temp_dir().join(format!("quill-fix-int-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("note.txt");
    std::fs::write(&src, "Thsi is a docuemnt.\n").unwrap();
    let out = dir.join("note.fixed.txt");

    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_quill"))
        .args([
            "fix",
            src.to_str().unwrap(),
            "--interactive",
            "--output",
            out.to_str().unwrap(),
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"y\nn\n").unwrap();
    let res = child.wait().unwrap();
    assert!(res.success());

    let fixed = std::fs::read_to_string(&out).unwrap();
    assert!(fixed.contains("This is"), "{fixed}");
    assert!(fixed.contains("docuemnt"), "{fixed}");
    std::fs::remove_dir_all(&dir).unwrap();
}
