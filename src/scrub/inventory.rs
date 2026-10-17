// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

use anyhow::Context;

#[derive(Debug, Clone, PartialEq)]
pub struct PartRow {
    pub name: String,
    pub size: u64,
    pub class: String,
}

pub fn classify(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    match n.as_str() {
        "word/document.xml" => "document".into(),
        "docprops/core.xml" => "docProps-core".into(),
        "docprops/app.xml" => "docProps-app".into(),
        "docprops/custom.xml" => "docProps-custom".into(),
        "word/settings.xml" => "settings".into(),
        "word/people.xml" => "people".into(),
        _ if n.starts_with("word/styles") => "styles".into(),
        _ if n.starts_with("customxml/") || n == "customxml" => "customXml".into(),
        _ if n.contains("comment") || n.contains("revision") => "revisions".into(),
        _ => "other".into(),
    }
}

pub fn parts(path: &str) -> anyhow::Result<Vec<PartRow>> {
    let file = std::fs::File::open(path).with_context(|| format!("open {path}"))?;
    let mut zip = zip::ZipArchive::new(file).context("read as zip (DOCX)")?;
    let mut rows = Vec::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        rows.push(PartRow {
            name: entry.name().to_string(),
            size: entry.size(),
            class: classify(entry.name()),
        });
    }
    Ok(rows)
}

pub fn print_rows(rows: &[PartRow]) {
    println!("{:<44} {:>10}  class", "part", "size");
    println!("{:-<44} {:->10}  {:<14}", "", "", "");
    for r in rows {
        println!("{:<44} {:>10}  {}", r.name, r.size, r.class);
    }
    println!("\n{} parts", rows.len());
}

pub fn run(path: &str) -> anyhow::Result<()> {
    let rows = parts(path)?;
    print_rows(&rows);
    Ok(())
}
