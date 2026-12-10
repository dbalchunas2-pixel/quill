// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! Provenance Ledger: hash-chained, append-only audit trail of every QUILL
//! scrub / rewrite / check. One JSONL line per entry. Chain rule:
//! entry.hash = sha256(prev_hash || canonical_entry_json_without_hash).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LedgerEntry {
    pub seq: u64,
    pub ts_unix: u64,
    pub action: String,      // "scrub" | "rewrite" | "check" | "dict" | "pack"
    pub doc_name: String,
    pub doc_hash: String,    // sha256 of the document bytes
    pub policy: String,      // "safe" | "deep" | "custom" | model name for rewrites
    pub detail: String,      // short human-readable summary or JSON report digest
    pub prev_hash: String,
    pub hash: String,
}

pub struct Ledger {
    path: PathBuf,
}

impl Ledger {
    pub fn open<P: AsRef<Path>>(path: P) -> std::io::Result<Self> {
        Ok(Ledger { path: path.as_ref().to_path_buf() })
    }

    fn compute(prev_hash: &str, e: &LedgerEntry) -> String {
        let mut no_hash = e.clone();
        no_hash.hash = String::new();
        no_hash.prev_hash = prev_hash.to_string();
        let bytes = serde_json::to_vec(&no_hash).expect("ledger entry serializes");
        let mut h = Sha256::new();
        h.update(prev_hash.as_bytes());
        h.update(&bytes);
        format!("{:x}", h.finalize())
    }

    /// Append one entry; computes seq, prev_hash and hash. Returns the stored entry.
    pub fn append(
        &self,
        action: &str,
        doc_name: &str,
        doc_hash: &str,
        policy: &str,
        detail: &str,
    ) -> std::io::Result<LedgerEntry> {
        let (seq, prev_hash) = match self.last_entry()? {
            Some(last) => (last.seq + 1, last.hash),
            None => (0, GENESIS.to_string()),
        };
        let mut e = LedgerEntry {
            seq,
            ts_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            action: action.to_string(),
            doc_name: doc_name.to_string(),
            doc_hash: doc_hash.to_string(),
            policy: policy.to_string(),
            detail: detail.to_string(),
            prev_hash: prev_hash.clone(),
            hash: String::new(),
        };
        e.hash = Self::compute(&prev_hash, &e);
        let line = serde_json::to_string(&e).expect("ledger entry serializes");
        let mut f: File = OpenOptions::new().create(true).append(true).open(&self.path)?;
        writeln!(f, "{}", line)?;
        Ok(e)
    }

    pub fn last_entry(&self) -> std::io::Result<Option<LedgerEntry>> {
        self.entries().map(|v| v.last().cloned())
    }

    pub fn entries(&self) -> std::io::Result<Vec<LedgerEntry>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let f = BufReader::new(File::open(&self.path)?);
        let mut out = Vec::new();
        for line in f.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            out.push(serde_json::from_str(&line).map_err(|e| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, format!("bad ledger line: {e}"))
            })?);
        }
        Ok(out)
    }

    /// Recompute the whole chain. Ok(count) if intact, Err(msg naming first bad seq).
    pub fn verify(&self) -> Result<usize, String> {
        let entries = self.entries().map_err(|e| e.to_string())?;
        let mut prev = GENESIS.to_string();
        for e in &entries {
            let expect = Self::compute(&prev, e);
            if e.prev_hash != prev || e.hash != expect {
                return Err(format!("chain broken at seq {}: hash mismatch", e.seq));
            }
            prev = e.hash.clone();
        }
        Ok(entries.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_path(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("quill-ledger-test-{}-{}.jsonl", name, std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn chain_verifies_after_appends() {
        let p = tmp_path("ok");
        let l = Ledger::open(&p).unwrap();
        l.append("scrub", "a.docx", "h1", "safe", "12 keys changed").unwrap();
        l.append("rewrite", "a.docx", "h1", "llama3", "2 sentences").unwrap();
        l.append("check", "b.md", "h2", "harper", "3 suggestions").unwrap();
        assert_eq!(l.verify().unwrap(), 3);
        let last = l.last_entry().unwrap().unwrap();
        assert_eq!(last.seq, 2);
        assert_eq!(last.prev_hash.len(), 64);
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn tampering_is_detected() {
        let p = tmp_path("tamper");
        let l = Ledger::open(&p).unwrap();
        l.append("scrub", "a.docx", "h1", "safe", "x").unwrap();
        l.append("rewrite", "a.docx", "h1", "llama3", "y").unwrap();
        // Tamper: flip a detail value in the stored JSON.
        let raw = std::fs::read_to_string(&p).unwrap();
        let tampered = raw.replace("\"y\"", "\"z\"");
        std::fs::write(&p, tampered).unwrap();
        let err = l.verify().unwrap_err();
        assert!(err.contains("seq"), "expected chain break naming a seq, got: {err}");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn empty_ledger_verifies_zero() {
        let p = tmp_path("empty");
        let l = Ledger::open(&p).unwrap();
        assert_eq!(l.verify().unwrap(), 0);
        std::fs::remove_file(&p).ok();
    }
}
