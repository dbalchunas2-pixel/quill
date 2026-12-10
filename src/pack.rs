// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! Rule packs: directories of TOML rule files installed under the config
//! directory. Simple text patterns are regex; token-aware rules embed Weir
//! DSL source that compiles through harper's WeirLinter.

use anyhow::Context;
use harper_core::weir::WeirLinter;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The fix a pack rule hands to the report.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum FixSpec {
    Simple(String),
    Replace { replace: String },
    Edit { edit: String },
}

/// How a rule finds its targets.
pub enum RuleKind {
    /// Regex over the raw text (case-insensitive by default).
    Regex(regex::Regex),
    /// A compiled Weir rule run over the parsed document.
    Weir(WeirLinter),
}

impl std::fmt::Debug for RuleKind {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            RuleKind::Regex(re) => f.debug_tuple("Regex").field(re).finish(),
            RuleKind::Weir(_) => f.write_str("Weir(<compiled>)"),
        }
    }
}

/// One loaded, ready-to-run pack rule.
#[derive(Debug)]
pub struct PackRule {
    pub pack: String,
    pub name: String,
    pub message: String,
    /// error | warning | suggestion
    pub level: String,
    pub fix: crate::engine::FixAction,
    pub kind: RuleKind,
}

/// Summary of an installed pack for `quill pack list`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PackInfo {
    pub name: String,
    pub rules: usize,
    pub enabled: bool,
}

#[derive(Deserialize)]
struct RuleToml {
    name: String,
    message: String,
    level: Option<String>,
    fix: Option<FixSpec>,
    pattern: Option<String>,
    weir: Option<String>,
}

static PACKS_DIR_OVERRIDE: std::sync::RwLock<Option<PathBuf>> =
    std::sync::RwLock::new(None);

/// Thread-safe override for the packs directory. Tests use this instead of
/// mutating the process-global environment, which races with concurrent
/// getenv calls on macOS and made list() miss freshly installed packs.
#[doc(hidden)]
pub fn set_packs_dir_override(dir: Option<PathBuf>) {
    *PACKS_DIR_OVERRIDE.write().unwrap() = dir;
}

/// The packs directory: the override if set, else `QUILL_PACKS_DIR` if set,
/// else the standard `~/.config/quill/packs`.
pub fn packs_dir() -> PathBuf {
    if let Some(p) = PACKS_DIR_OVERRIDE.read().unwrap().clone() {
        return p;
    }
    if let Ok(p) = std::env::var("QUILL_PACKS_DIR") {
        return PathBuf::from(p);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(format!("{home}/.config/quill/packs"))
}

fn fix_action(spec: &Option<FixSpec>) -> crate::engine::FixAction {
    match spec {
        Some(FixSpec::Replace { replace }) => crate::engine::FixAction::Replace(replace.clone()),
        Some(FixSpec::Edit { edit }) => crate::engine::FixAction::Edit(edit.clone()),
        Some(FixSpec::Simple(s)) if s == "remove" => crate::engine::FixAction::Remove,
        _ => crate::engine::FixAction::Suggest,
    }
}

fn load_rule_file(path: &Path, pack: &str) -> anyhow::Result<Vec<PackRule>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let doc: toml::Table =
        toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    let mut out = Vec::new();
    for (key, value) in &doc {
        let rule: RuleToml = value
            .clone()
            .try_into()
            .with_context(|| format!("rule {key} in {}", path.display()))?;
        let level = rule.level.unwrap_or_else(|| "warning".to_string());
        if !matches!(level.as_str(), "error" | "warning" | "suggestion") {
            anyhow::bail!(
                "{}: rule {} has unknown level {level}",
                path.display(),
                rule.name
            );
        }
        let kind = match (&rule.pattern, &rule.weir) {
            (Some(_), Some(_)) => anyhow::bail!(
                "{}: rule {} must set exactly one of pattern or weir",
                path.display(),
                rule.name
            ),
            (Some(pattern), None) => {
                let re = regex::Regex::new(&format!("(?i){pattern}"))
                    .with_context(|| format!("{}: rule {}", path.display(), rule.name))?;
                RuleKind::Regex(re)
            }
            (None, Some(weir)) => {
                let linter = WeirLinter::new(weir)
                    .map_err(|e| anyhow::anyhow!("{}: rule {}: {e}", path.display(), rule.name))?;
                RuleKind::Weir(linter)
            }
            (None, None) => anyhow::bail!(
                "{}: rule {} needs a pattern or a weir block",
                path.display(),
                rule.name
            ),
        };
        out.push(PackRule {
            pack: pack.to_string(),
            name: rule.name,
            message: rule.message,
            level,
            fix: fix_action(&rule.fix),
            kind,
        });
    }
    Ok(out)
}

/// Copy a source directory of TOML rule files into the packs directory,
/// keeping the directory's file name as the pack name. Returns the name.
pub fn install(src: &str) -> anyhow::Result<String> {
    let src_path = Path::new(src);
    let name = src_path
        .file_name()
        .and_then(|n| n.to_str())
        .context("pack path has no file name")?
        .to_string();
    let dest = packs_dir().join(&name);
    std::fs::create_dir_all(&dest).with_context(|| format!("create {}", dest.display()))?;
    let mut count = 0;
    for entry in std::fs::read_dir(src_path).with_context(|| format!("read {src}"))? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("toml") {
            let target = dest.join(entry.file_name());
            std::fs::copy(&path, &target).with_context(|| format!("copy {}", path.display()))?;
            count += 1;
        }
    }
    anyhow::ensure!(count > 0, "no TOML rule files found in {src}");
    Ok(name)
}

/// Every pack in the packs directory with its rule count and state.
pub fn list() -> anyhow::Result<Vec<PackInfo>> {
    let root = packs_dir();
    let mut out = Vec::new();
    if !root.exists() {
        return Ok(out);
    }
    for entry in std::fs::read_dir(&root)? {
        let dir = entry?.path();
        if !dir.is_dir() {
            continue;
        }
        let name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("?")
            .to_string();
        let mut rules = 0;
        for file in std::fs::read_dir(&dir)?.filter_map(Result::ok) {
            if file.path().extension().and_then(|e| e.to_str()) == Some("toml") {
                rules += load_rule_file(&file.path(), &name)?.len();
            }
        }
        let enabled = !dir.join(".disabled").exists();
        out.push(PackInfo {
            name,
            rules,
            enabled,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Enable or disable a pack by touching its `.disabled` marker.
pub fn set_enabled(name: &str, enabled: bool) -> anyhow::Result<bool> {
    let dir = packs_dir().join(name);
    anyhow::ensure!(dir.is_dir(), "no installed pack named {name}");
    let marker = dir.join(".disabled");
    if enabled {
        if marker.exists() {
            std::fs::remove_file(&marker)?;
        }
    } else if !marker.exists() {
        std::fs::write(&marker, "")?;
    }
    Ok(true)
}

/// Every enabled pack rule, ready for the engine.
pub fn load_enabled() -> anyhow::Result<Vec<PackRule>> {
    let mut out = Vec::new();
    for pack in list()? {
        if !pack.enabled {
            continue;
        }
        let dir = packs_dir().join(&pack.name);
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                out.extend(load_rule_file(&path, &pack.name)?);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGEX_TOML: &str = r#"
[email_rule]
name = "email-not-e-mail"
message = "AP style prefers email."
level = "warning"
fix = { replace = "email" }
pattern = 'e-mail'
"#;

    const WEIR_TOML: &str = r#"
[cannot_rule]
name = "cannot"
message = "Use the single word cannot."
weir = '''
expr main <(can not)>
let message "Use cannot."
let description "Flags can not."
let becomes "cannot"
'''
"#;

    const PLAIN_TOML: &str = r#"
[x_rule]
name = "x"
message = "m"
pattern = 'x'
"#;

    /// Uses the thread-safe packs dir override, never env mutation, so
    /// this test cannot race with other tests reading the environment.
    #[test]
    fn pack_lifecycle() {
        let packs = std::env::temp_dir().join("quill-pack-lifecycle");
        let _ = std::fs::remove_dir_all(&packs);
        set_packs_dir_override(Some(packs.clone()));

        // Regex rule installs and loads.
        let src = std::env::temp_dir().join("quill-pack-src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("rules.toml"), REGEX_TOML).unwrap();
        let _name = install(src.to_str().unwrap()).unwrap();

        let loaded = load_enabled().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "email-not-e-mail");
        let _ = std::fs::remove_dir_all(&src);

        // Weir rule parses (packs dir override already set).
        let src = std::env::temp_dir().join("quill-pack-weir");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("rules.toml"), WEIR_TOML).unwrap();
        let rules = load_rule_file(&src.join("rules.toml"), "test").unwrap();
        assert_eq!(rules.len(), 1);
        assert!(matches!(rules[0].kind, RuleKind::Weir(_)));
        let _ = std::fs::remove_dir_all(&src);

        // Disable silences; enable restores.
        let src = std::env::temp_dir().join("quill-pack-toggle");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("rules.toml"), PLAIN_TOML).unwrap();
        let toggle_name = install(src.to_str().unwrap()).unwrap();
        assert!(list()
            .unwrap()
            .iter()
            .any(|p| p.name == toggle_name && p.enabled));
        set_enabled(&toggle_name, false).unwrap();
        assert!(list()
            .unwrap()
            .iter()
            .any(|p| p.name == toggle_name && !p.enabled));
        set_enabled(&toggle_name, true).unwrap();
        let _ = std::fs::remove_dir_all(&src);

        set_packs_dir_override(None);
        let _ = std::fs::remove_dir_all(&packs);
    }
}
