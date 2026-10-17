// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Risk {
    Identifying,
    Behavioral,
    AiProvenance,
    Structural,
}

impl std::fmt::Display for Risk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Risk::Identifying => "IDENTIFYING",
            Risk::Behavioral => "BEHAVIORAL",
            Risk::AiProvenance => "AI_PROVENANCE",
            Risk::Structural => "STRUCTURAL",
        };
        f.write_str(s)
    }
}

const AI_MARKERS: [&str; 5] = [
    "copilot",
    "ai-generated",
    "machinegenerated",
    "aimetadata",
    "llm",
];
const IDENTIFYING: [&str; 7] = [
    "creator",
    "lastmodifiedby",
    "lastprinted",
    "company",
    "manager",
    "author",
    "appversion",
];

/// Parts that ARE the document body, not metadata: their text runs and
/// attributes must never show up in the key inventory.
fn is_body_part(part: &str) -> bool {
    let p = part.to_ascii_lowercase();
    p == "content.xml"
        || p.starts_with("word/document")
        || p.starts_with("word/footnotes")
        || p.starts_with("word/endnotes")
        || p.starts_with("word/header")
        || p.starts_with("word/footer")
}

pub fn classify_key(key: &str) -> Risk {
    let lower = key.to_lowercase();
    if AI_MARKERS.iter().any(|m| lower.contains(m)) {
        return Risk::AiProvenance;
    }
    if IDENTIFYING.contains(&lower.as_str()) {
        return Risk::Identifying;
    }
    if lower.starts_with("rsid")
        || lower.starts_with("w:rsid")
        || lower.contains("revision")
        || lower == "totaltime"
        || lower == "generator"
        || lower == "application"
        || lower == "created"
        || lower == "modified"
        || lower == "keywords"
        || lower == "keyword"
        || lower == "template"
    {
        return Risk::Behavioral;
    }
    Risk::Structural
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct KeyRow {
    pub part: String,
    pub key: String,
    pub value: String,
    pub risk: Risk,
}

/// Pull flat `<tag>text</tag>` pairs and attribute names out of an XML part.
fn scan_xml(part: &str, xml: &str, out: &mut Vec<KeyRow>) {
    let pair =
        regex::Regex::new(r"<([A-Za-z_][\w.:-]*)(?:\s[^>]*)?>([^<]*)</\s*[A-Za-z_][\w.: -]*>")
            .unwrap();
    for cap in pair.captures_iter(xml) {
        let full = &cap[1];
        let local = full.rsplit(':').next().unwrap_or(full);
        let value = cap[2].trim().to_string();
        if value.is_empty() {
            continue;
        }
        // A value naming an AI assistant marks provenance regardless of the
        // key it lives in ("Drafted with Copilot" in doccomm, creator, ...).
        let risk = if AI_MARKERS.iter().any(|m| value.to_lowercase().contains(m)) {
            Risk::AiProvenance
        } else {
            classify_key(local)
        };
        out.push(KeyRow {
            part: part.into(),
            key: local.into(),
            value,
            risk,
        });
    }
    let attr = regex::Regex::new(r#"\s([\w:.-]*rsid\w*)="[^"]*""#).unwrap();
    for cap in attr.captures_iter(xml) {
        let name = cap[1].to_string();
        out.push(KeyRow {
            part: part.into(),
            key: name.clone(),
            value: "(attribute)".into(),
            risk: classify_key(&name),
        });
    }
}

pub fn scan_part(part: &str, bytes: &[u8], out: &mut Vec<KeyRow>) {
    let lower = part.to_lowercase();
    let is_xml = lower.ends_with(".xml") || lower.ends_with(".rels");
    if !is_xml || is_body_part(part) {
        return;
    }
    let Ok(xml) = std::str::from_utf8(bytes) else {
        return;
    };
    scan_xml(part, xml, out);
}

/// Compute the key inventory of a document (no printing).
pub fn keys_of(path: &str) -> anyhow::Result<Vec<KeyRow>> {
    let file = std::fs::File::open(path)?;
    let mut zip = zip::ZipArchive::new(file)?;
    let mut rows: Vec<KeyRow> = Vec::new();
    for i in 0..zip.len() {
        let mut e = zip.by_index(i)?;
        let mut buf = Vec::with_capacity(e.size() as usize);
        std::io::Read::read_to_end(&mut e, &mut buf)?;
        scan_part(e.name(), &buf, &mut rows);
    }
    Ok(rows)
}

pub fn print_rows(rows: &[KeyRow]) {
    println!("{:<26} {:<22} {:<12} value", "part", "key", "risk");
    println!("{:-<26} {:-<22} {:-<12} ", "", "", "");
    for r in rows {
        println!(
            "{:<26} {:<22} {:<12} {}",
            r.part,
            r.key,
            r.risk,
            truncate(&r.value)
        );
    }
    println!("\n{} keys", rows.len());
}

pub fn run(path: &str) -> anyhow::Result<()> {
    let rows = keys_of(path)?;
    print_rows(&rows);
    Ok(())
}

fn truncate(s: &str) -> String {
    if s.chars().count() > 40 {
        format!("{}...", s.chars().take(37).collect::<String>())
    } else {
        s.to_string()
    }
}
