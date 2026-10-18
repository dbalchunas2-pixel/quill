// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! Custom-dictionary behavior: accept suppresses, reject flags, and the
//! CLI round-trips through the config file.

use quill::dict::DictConfig;
use quill::engine::Engine;

fn temp_config() -> String {
    let path = std::env::temp_dir().join(format!("quill-dict-test-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path.to_str().unwrap().to_string()
}

#[test]
fn accept_list_suppresses_spelling_flag() {
    let mut cfg = DictConfig::default();
    cfg.add("jestermaxxing", false);
    let flagged = Engine::new().check("jestermaxxing");
    assert!(!flagged.is_empty(), "without accept, the word is flagged");
    let clean = Engine::with_config(&cfg).check("jestermaxxing");
    assert!(
        !clean.iter().any(|s| s.rule_id == "SpellCheck"),
        "accept list must suppress: {clean:?}"
    );
}

#[test]
fn reject_list_flags_known_words() {
    let mut cfg = DictConfig::default();
    cfg.add("color", true);
    let out = Engine::with_config(&cfg).check("Pick your favorite color from the palette.");
    assert!(
        out.iter()
            .any(|s| s.rule_id == "Rejected word" && s.text == "color"),
        "reject must flag: {out:?}"
    );
}

#[test]
fn explain_covers_rejected_word() {
    let engine = Engine::new();
    assert!(engine.explain("Rejected word").is_some());
}

#[test]
fn cli_dict_roundtrip_through_config_file() {
    let path = temp_config();
    std::env::set_var("QUILL_DICT_PATH", &path);

    // add (accept)
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(["dict", "add", "jestermaxxing"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // add (reject)
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(["dict", "add", "irregardless", "--reject"])
        .output()
        .unwrap();
    assert!(out.status.success());

    // list
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(["dict", "list"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("jestermaxxing"), "{stdout}");
    assert!(stdout.contains("irregardless"), "{stdout}");

    // remove
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(["dict", "remove", "irregardless"])
        .output()
        .unwrap();
    assert!(out.status.success());

    let cfg = DictConfig::load(&path).unwrap();
    assert_eq!(cfg.accept, vec!["jestermaxxing"]);
    assert!(cfg.reject.is_empty());
    std::env::remove_var("QUILL_DICT_PATH");
    let _ = std::fs::remove_file(&path);
}
