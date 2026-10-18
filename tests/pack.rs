// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! Rule-pack end-to-end behavior: install, list, enable/disable, and the
//! shipped packs measurably affecting check output.

use quill::engine::Engine;
use std::path::PathBuf;

fn temp_packs_dir() -> String {
    let dir = std::env::temp_dir().join(format!("quill-pack-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.to_str().unwrap().to_string()
}

/// One serial test: the packs directory is process-global (env var), so
/// the shipped-pack flow and the CLI round-trip must not run in parallel.
#[test]
fn pack_e2e_serial() {
    let packs = temp_packs_dir();
    std::env::set_var("QUILL_PACKS_DIR", &packs);

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let ap = manifest.join("packs").join("ap-style");
    let scouting = manifest.join("packs").join("scouting");

    // -- library flow: install, list, check, disable --
    let ap_name = quill::pack::install(ap.to_str().unwrap()).unwrap();
    let sc_name = quill::pack::install(scouting.to_str().unwrap()).unwrap();
    assert_eq!(ap_name, "ap-style");
    assert_eq!(sc_name, "scouting");

    let list = quill::pack::list().unwrap();
    assert_eq!(list.len(), 2);
    for p in &list {
        assert_eq!(p.rules, 10, "pack {} should carry 10 rules", p.name);
        assert!(p.enabled);
    }

    let loaded = quill::pack::load_enabled().unwrap();
    assert_eq!(loaded.len(), 20);
    let mut engine = Engine::new();
    engine.add_pack_rules(loaded);
    let text = "The Boy Scouts of America e-mailed me about the e-mail policy.";
    let out = engine.check(text);
    assert!(
        out.iter().any(|s| s.rule_id == "scouting-america-rebrand"),
        "{out:?}"
    );
    assert!(
        out.iter().any(|s| s.rule_id == "ap-email-no-hyphen"),
        "{out:?}"
    );
    let rebrand = out
        .iter()
        .find(|s| s.rule_id == "scouting-america-rebrand")
        .unwrap();
    assert_eq!(rebrand.level, "warning");
    assert!(rebrand.fixes.contains(&quill::engine::FixAction::Replace(
        "Scouting America".into()
    )));

    quill::pack::set_enabled("scouting", false).unwrap();
    let mut engine2 = Engine::new();
    engine2.add_pack_rules(quill::pack::load_enabled().unwrap());
    let out2 = engine2.check(text);
    assert!(
        !out2.iter().any(|s| s.rule_id == "scouting-america-rebrand"),
        "{out2:?}"
    );
    assert!(
        out2.iter().any(|s| s.rule_id == "ap-email-no-hyphen"),
        "{out2:?}"
    );

    quill::pack::set_enabled("scouting", true).unwrap();

    // -- CLI flow: install, list, disable --
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(["pack", "install", ap.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = std::process::Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(["pack", "list"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("ap-style"), "{stdout}");
    assert!(stdout.contains("10 rule(s)"), "{stdout}");

    let out = std::process::Command::new(env!("CARGO_BIN_EXE_quill"))
        .args(["pack", "disable", "ap-style"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let list = quill::pack::list().unwrap();
    assert!(list.iter().any(|p| p.name == "ap-style" && !p.enabled));

    std::env::remove_var("QUILL_PACKS_DIR");
    let _ = std::fs::remove_dir_all(&packs);
}
