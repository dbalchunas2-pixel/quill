// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! Custom dictionary: accept and reject lists in the Vale vocabulary style.
//!
//! `accept` words are merged into the harper dictionary at engine build
//! time; `reject` words are always flagged, even when the curated
//! dictionary knows them.

use anyhow::Context;
use serde::{Deserialize, Serialize};

/// The on-disk custom dictionary.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DictConfig {
    /// Words to treat as correctly spelled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accept: Vec<String>,
    /// Words to always flag, curated dictionary or not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reject: Vec<String>,
}

impl DictConfig {
    /// Load from `path`; a missing file is an empty config.
    pub fn load(path: &str) -> anyhow::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let cfg: DictConfig =
                    serde_json::from_str(&text).with_context(|| format!("parse {path}"))?;
                Ok(cfg)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(anyhow::anyhow!("read {path}: {e}")),
        }
    }

    /// Atomically-ish write the config back to `path`.
    pub fn save(&self, path: &str) -> anyhow::Result<()> {
        if let Some(dir) = std::path::Path::new(path).parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {dir:?}"))?;
        }
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(path, text + "\n").with_context(|| format!("write {path}"))
    }

    /// The config path: `QUILL_DICT_PATH` if set, else the standard
    /// `~/.config/quill/dict.json`.
    pub fn config_path() -> String {
        if let Ok(p) = std::env::var("QUILL_DICT_PATH") {
            return p;
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        format!("{home}/.config/quill/dict.json")
    }

    /// Add a word (normalized to lowercase, deduped). Returns true if new.
    pub fn add(&mut self, word: &str, reject: bool) -> bool {
        let word = normalize(word);
        let list = if reject {
            &mut self.reject
        } else {
            &mut self.accept
        };
        if list.iter().any(|w| w == &word) {
            return false;
        }
        list.push(word);
        true
    }

    /// Remove a word from both lists (normalized). Returns true if found.
    pub fn remove(&mut self, word: &str) -> bool {
        let word = normalize(word);
        let before = self.accept.len() + self.reject.len();
        self.accept.retain(|w| w != &word);
        self.reject.retain(|w| w != &word);
        before != self.accept.len() + self.reject.len()
    }
}

fn normalize(word: &str) -> String {
    word.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_through_disk() {
        let path = std::env::temp_dir().join("quill-dict-roundtrip.json");
        let _ = std::fs::remove_file(&path);
        let cfg = DictConfig::load(path.to_str().unwrap()).unwrap();
        assert_eq!(cfg, DictConfig::default());
        let mut cfg = cfg;
        cfg.add("Jestermaxxing", false);
        cfg.add("jestermaxxing", false);
        cfg.add("colour", true);
        cfg.save(path.to_str().unwrap()).unwrap();
        let loaded = DictConfig::load(path.to_str().unwrap()).unwrap();
        assert_eq!(loaded.accept, vec!["jestermaxxing"]);
        assert_eq!(loaded.reject, vec!["colour"]);
    }

    #[test]
    fn remove_clears_both_lists() {
        let mut cfg = DictConfig::default();
        cfg.add("quill", false);
        cfg.add("quill", true);
        assert!(cfg.remove("QUILL"));
        assert!(!cfg.remove("quill"));
        assert!(cfg.accept.is_empty() && cfg.reject.is_empty());
    }
}
