// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! `quill watch`: poll a directory and scrub every supported document that
//! appears or changes, writing cleaned copies to an output directory.

use crate::scrub::format::CustomMap;
use crate::scrub::handler_for;
use crate::scrub::scrub::Policy;
use anyhow::Context;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const SUPPORTED: [&str; 4] = ["docx", "odt", "rtf", "pdf"];

/// Last-seen (mtime, size) stamp per watched file.
pub type Tracker = HashMap<PathBuf, (SystemTime, u64)>;

pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .map(|e| {
            let e = e.to_string_lossy().to_lowercase();
            SUPPORTED.contains(&e.as_str())
        })
        .unwrap_or(false)
}

/// Every supported document under `dir`, recursively, sorted for stable
/// output.
pub fn collect(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if is_supported(&p) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn stamp_of(path: &Path) -> anyhow::Result<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    Ok((meta.modified()?, meta.len()))
}

/// One polling pass. Scrubs every new or changed document; returns one line
/// per action for the caller to print. Prunes vanished files from the
/// tracker.
pub fn process_once(
    dir: &Path,
    out_dir: &Path,
    policy: Policy,
    custom: Option<&CustomMap>,
    tracker: &mut Tracker,
) -> anyhow::Result<Vec<String>> {
    let mut lines = Vec::new();
    let current = collect(dir);

    for path in &current {
        let stamp = match stamp_of(path) {
            Ok(s) => s,
            Err(_) => continue, // vanished mid-pass
        };
        if tracker.get(path) == Some(&stamp) {
            continue;
        }
        let Some(ext) = path.extension().map(|e| e.to_string_lossy().to_lowercase()) else {
            continue;
        };
        let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().to_string()) else {
            continue;
        };
        let out_path = out_dir.join(format!("{stem}.clean.{ext}"));
        let handler = match handler_for(path.to_string_lossy().as_ref()) {
            Ok(h) => h,
            Err(_) => continue,
        };
        match handler.scrub(
            path.to_string_lossy().as_ref(),
            out_path.to_string_lossy().as_ref(),
            policy,
            custom,
        ) {
            Ok((report, _)) => {
                lines.push(format!(
                    "scrubbed {} -> {} ({} edits)",
                    path.display(),
                    out_path.display(),
                    report.len()
                ));
                tracker.insert(path.clone(), stamp);
            }
            Err(e) => lines.push(format!("FAILED {}: {e}", path.display())),
        }
    }

    let current_set: std::collections::HashSet<_> = current.iter().collect();
    for gone in tracker
        .keys()
        .filter(|p| !current_set.contains(p))
        .cloned()
        .collect::<Vec<_>>()
    {
        tracker.remove(&gone);
        lines.push(format!("dropped {} (vanished)", gone.display()));
    }
    Ok(lines)
}

/// Poll loop; one status line per processed file. Runs until killed.
pub fn run(
    dir: &Path,
    out_dir: &Path,
    policy: Policy,
    custom: Option<&CustomMap>,
    interval: Duration,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(out_dir)
        .with_context(|| format!("create output dir {}", out_dir.display()))?;
    let mut tracker: Tracker = HashMap::new();
    loop {
        match process_once(dir, out_dir, policy, custom, &mut tracker) {
            Ok(lines) => {
                for l in lines {
                    println!("{l}");
                }
            }
            Err(e) => eprintln!("watch pass failed: {e}"),
        }
        std::thread::sleep(interval);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp_watch_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("quill-watch-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn minimal_docx(path: &Path) {
        let file = std::fs::File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        zw.start_file(
            "docProps/core.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zw.write_all(
            br#"<?xml version="1.0"?><cp:coreProperties xmlns:cp="c" xmlns:dc="d"><dc:creator>Test Author</dc:creator></cp:coreProperties>"#,
        )
        .unwrap();
        zw.finish().unwrap();
    }

    #[test]
    fn watch_detects_new_changed_and_vanished() {
        let dir = tmp_watch_dir("t1");
        let out = tmp_watch_dir("t1-out");
        let doc = dir.join("a.docx");
        minimal_docx(&doc);
        std::fs::write(dir.join("notes.txt"), "not supported").unwrap();

        let mut tracker: Tracker = HashMap::new();
        let lines = process_once(&dir, &out, Policy::Safe, None, &mut tracker).unwrap();
        assert_eq!(lines.len(), 1, "only the docx: {lines:?}");
        assert!(lines[0].starts_with("scrubbed"));
        assert!(out.join("a.clean.docx").exists());

        // Unchanged pass: nothing to do.
        let lines = process_once(&dir, &out, Policy::Safe, None, &mut tracker).unwrap();
        assert!(lines.is_empty(), "{lines:?}");

        // A new file appears.
        let odt = dir.join("b.odt");
        let file = std::fs::File::create(&odt).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        zw.start_file("mimetype", zip::write::SimpleFileOptions::default())
            .unwrap();
        zw.write_all(b"application/vnd.oasis.opendocument.text")
            .unwrap();
        zw.finish().unwrap();
        let lines = process_once(&dir, &out, Policy::Safe, None, &mut tracker).unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("b.odt"));

        // Change the docx: mtime moves, so it is scrubbed again.
        minimal_docx(&doc);
        let lines = process_once(&dir, &out, Policy::Safe, None, &mut tracker).unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");

        // The docx vanishes: tracker prunes it.
        std::fs::remove_file(&doc).unwrap();
        let lines = process_once(&dir, &out, Policy::Safe, None, &mut tracker).unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("dropped"));
        assert!(!tracker.contains_key(&doc));
    }

    #[test]
    fn supported_filter() {
        assert!(is_supported(Path::new("/x/a.DOCX")));
        assert!(is_supported(Path::new("/x/a.pdf")));
        assert!(!is_supported(Path::new("/x/a.txt")));
        assert!(!is_supported(Path::new("/x/noext")));
    }
}
