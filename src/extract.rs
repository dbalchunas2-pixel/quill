// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! Plain-text extraction with byte-offset spans back into the source parts.
//!
//! Every format handler surfaces the same shape: the document body text plus
//! pieces that map each visible region to a byte range in the raw source
//! part, so check reports can point at the original bytes and later fix
//! passes can rewrite them in place.

use anyhow::Context;
use std::io::Read;

/// A contiguous region of visible text and where it lives in the source.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TextPiece {
    /// Visible text of this piece.
    pub text: String,
    /// Source part the text came from, e.g. "word/document.xml".
    pub part: String,
    /// Byte offset of this piece's content inside the raw source part.
    pub raw_start: usize,
    /// Byte offset one past the end of this piece's content.
    pub raw_end: usize,
    /// Char offset of this piece inside the extracted document text.
    pub text_offset: usize,
}

/// Body text of a document plus the map back into its source parts.
#[derive(Debug, Clone)]
pub struct ExtractedText {
    /// Full body text (paragraphs joined with newlines).
    pub text: String,
    /// Pieces in text order; text between piece boundaries is separator.
    pub pieces: Vec<TextPiece>,
}

/// A piece clipped to a char range of the document text.
#[derive(Debug)]
pub struct ClippedPiece<'a> {
    pub piece: &'a TextPiece,
    /// Char offset inside `piece.text` where the overlap starts.
    pub char_start: usize,
    /// Char offset inside `piece.text` one past where the overlap ends.
    pub char_end: usize,
}

impl ExtractedText {
    /// Map a char index in `text` to (offset inside the piece, piece).
    pub fn locate(&self, char_idx: usize) -> Option<(usize, &TextPiece)> {
        self.pieces.iter().find_map(|p| {
            let start = p.text_offset;
            let end = start + p.text.chars().count();
            if char_idx >= start && char_idx < end {
                Some((char_idx - start, p))
            } else {
                None
            }
        })
    }

    /// Pieces overlapping the char range [a, b), clipped to it.
    pub fn clip_range(&self, a: usize, b: usize) -> Vec<ClippedPiece<'_>> {
        let mut out = Vec::new();
        for p in &self.pieces {
            let start = p.text_offset;
            let end = start + p.text.chars().count();
            let cs = a.max(start);
            let ce = b.min(end);
            if cs < ce {
                out.push(ClippedPiece {
                    piece: p,
                    char_start: cs - start,
                    char_end: ce - start,
                });
            }
        }
        out
    }
}

/// Accumulates visible-text pieces into the extracted document text.
pub struct PieceBuilder {
    part: String,
    text: String,
    pieces: Vec<TextPiece>,
}

impl PieceBuilder {
    pub fn new(part: &str) -> Self {
        Self {
            part: part.to_string(),
            text: String::new(),
            pieces: Vec::new(),
        }
    }

    /// Relabel subsequent pieces (e.g. one PDF page at a time).
    pub fn set_part(&mut self, part: &str) {
        self.part = part.to_string();
    }

    /// Append visible text that occupies `raw` bytes in the source part.
    pub fn piece(&mut self, text: &str, raw: (usize, usize)) {
        if text.is_empty() {
            return;
        }
        self.pieces.push(TextPiece {
            text: text.to_string(),
            part: self.part.clone(),
            raw_start: raw.0,
            raw_end: raw.1,
            text_offset: self.text.chars().count(),
        });
        self.text.push_str(text);
    }

    /// Append separator text that belongs to no piece.
    pub fn sep(&mut self, s: &str) {
        self.text.push_str(s);
    }

    /// End the current paragraph with a newline separator.
    pub fn paragraph(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
    }

    pub fn finish(self) -> ExtractedText {
        ExtractedText {
            text: self.text,
            pieces: self.pieces,
        }
    }
}

/// Resolve the five XML predefined entities plus numeric references.
pub fn unescape_xml(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        let semi = tail.find(';');
        match semi {
            Some(end) if end <= 10 => {
                let ent = &tail[..=end];
                let decoded = match ent {
                    "&amp;" => Some("&".to_string()),
                    "&lt;" => Some("<".to_string()),
                    "&gt;" => Some(">".to_string()),
                    "&quot;" => Some("\"".to_string()),
                    "&apos;" => Some("'".to_string()),
                    _ => {
                        let body = &tail[1..end];
                        if let Some(hex) =
                            body.strip_prefix("#x").or_else(|| body.strip_prefix("#X"))
                        {
                            u32::from_str_radix(hex, 16)
                                .ok()
                                .and_then(char::from_u32)
                                .map(String::from)
                        } else if let Some(dec) = body.strip_prefix('#') {
                            dec.parse::<u32>()
                                .ok()
                                .and_then(char::from_u32)
                                .map(String::from)
                        } else {
                            None
                        }
                    }
                };
                match decoded {
                    Some(d) => {
                        out.push_str(&d);
                        rest = &tail[end + 1..];
                    }
                    None => {
                        out.push('&');
                        rest = &tail[1..];
                    }
                }
            }
            _ => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Read one named part out of a zip container as UTF-8 text.
fn read_zip_part(path: &str, name: &str) -> anyhow::Result<String> {
    let file = std::fs::File::open(path).with_context(|| format!("open {path}"))?;
    let mut zip = zip::ZipArchive::new(file)?;
    let mut e = zip.by_name(name).with_context(|| format!("part {name}"))?;
    let mut buf = Vec::with_capacity(e.size() as usize);
    e.read_to_end(&mut buf)?;
    String::from_utf8(buf).with_context(|| format!("decode {name}"))
}

/// DOCX body text: `<w:t>` run contents inside `word/document.xml`, with
/// paragraph breaks at `</w:p>`, tabs and line breaks honored.
pub fn docx(path: &str) -> anyhow::Result<ExtractedText> {
    let part = read_zip_part(path, "word/document.xml")?;
    let mut b = PieceBuilder::new("word/document.xml");
    let re = regex::Regex::new(
        r#"(?s)</w:p>|<w:tab(?:\s[^>]*)?/>|<w:br(?:\s[^>]*)?/>|<w:t(?:\s[^>]*)?>([^<]*)</w:t>"#,
    )
    .unwrap();
    for cap in re.captures_iter(&part) {
        let m = cap.get(0).unwrap();
        if let Some(t) = cap.get(1) {
            let open_end = part[m.start()..m.end()].find(">").unwrap_or(0) + m.start() + 1;
            let raw = (open_end, m.end() - "</w:t>".len());
            b.piece(&unescape_xml(t.as_str()), raw);
        } else if m.as_str().starts_with("</w:p") {
            b.paragraph();
        } else if m.as_str().starts_with("<w:tab") {
            b.sep("\t");
        } else {
            b.paragraph();
        }
    }
    Ok(b.finish())
}

/// ODT body text: `text:p` / `text:h` paragraph contents in `content.xml`,
/// with tabs, line breaks, and `text:s` spaces honored.
pub fn odt(path: &str) -> anyhow::Result<ExtractedText> {
    let part = read_zip_part(path, "content.xml")?;
    let mut b = PieceBuilder::new("content.xml");
    let para = regex::Regex::new(r#"(?s)<text:(?:p|h)(?:\s[^>]*)?>(.*?)</text:(?:p|h)>"#).unwrap();
    let tok = regex::Regex::new(
        r#"(?s)<text:tab\s*/>|<text:line-break\s*/>|<text:s(?:\s[^>]*)?\s*/>|[^<]+|<[^>]*>"#,
    )
    .unwrap();
    for pcap in para.captures_iter(&part) {
        let pm = pcap.get(1).unwrap();
        for tcap in tok.find_iter(pm.as_str()) {
            let raw_start = pm.start() + tcap.start();
            let raw_end = pm.start() + tcap.end();
            let s = tcap.as_str();
            if s.starts_with("<text:tab") {
                b.sep("\t");
            } else if s.starts_with("<text:line-break") {
                b.sep("\n");
            } else if s.starts_with("<text:s") {
                b.sep(" ");
            } else if s.starts_with('<') {
                // Any other tag carries no text.
            } else {
                b.piece(&unescape_xml(s), (raw_start, raw_end));
            }
        }
        b.paragraph();
    }
    Ok(b.finish())
}

/// Destination groups whose contents are not body text.
const RTF_SKIP_DESTS: [&str; 14] = [
    "fonttbl",
    "colortbl",
    "stylesheet",
    "info",
    "pict",
    "object",
    "listtable",
    "listoverridetable",
    "revtbl",
    "rsidtbl",
    "xmlnstbl",
    "themedata",
    "colorschememapping",
    "dataproxy",
];

/// RTF body text: plain text runs outside metadata destination groups, with
/// `\par`, `\line`, `\tab`, `\'hh` and `\uN` escapes decoded.
pub fn rtf(path: &str) -> anyhow::Result<ExtractedText> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
    let b = text.as_bytes();
    let mut p = PieceBuilder::new("(rtf)");
    // Per-group skip flag; groups nest.
    let mut stack: Vec<bool> = vec![false];
    let mut run: Option<(usize, String)> = None;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'{' {
            // Peek the group head to decide whether to skip its contents.
            let mut j = i + 1;
            while j < b.len() && (b[j] as char).is_ascii_whitespace() {
                j += 1;
            }
            let mut skip = *stack.last().unwrap_or(&false);
            if j < b.len() && b[j] == b'\\' {
                let mut name = String::new();
                let mut k = j + 1;
                if b.get(k) == Some(&b'*') {
                    k += 1;
                    skip = true; // \* destinations are never body text
                    if b.get(k) == Some(&b'\\') {
                        k += 1;
                    }
                }
                while k < b.len() && (b[k] as char).is_ascii_alphabetic() {
                    name.push(b[k] as char);
                    k += 1;
                }
                skip = skip || RTF_SKIP_DESTS.contains(&name.as_str());
            } else if j < b.len() && b[j] == b'}' {
                skip = true; // empty group
            }
            if let Some((start, s)) = run.take() {
                p.piece(&s, (start, i));
            }
            stack.push(skip);
            i += 1;
            continue;
        }
        if b[i] == b'}' {
            if let Some((start, s)) = run.take() {
                p.piece(&s, (start, i));
            }
            stack.pop();
            i += 1;
            continue;
        }
        if *stack.last().unwrap_or(&false) {
            i += 1;
            continue;
        }
        if b[i] == b'\\' {
            let mut j = i + 1;
            match b.get(j) {
                Some(c @ (b'\\' | b'{' | b'}')) => {
                    match run.as_mut() {
                        Some(r) => r.1.push(*c as char),
                        None => run = Some((i, (*c as char).to_string())),
                    }
                    j += 1;
                }
                Some(b'\'') => {
                    let hex = text.get(j + 1..j + 3).unwrap_or("");
                    if let Ok(v) = u8::from_str_radix(hex, 16) {
                        if let Some(r) = run.as_mut() {
                            if r.1.is_empty() {
                                r.0 = i;
                            }
                            r.1.push(v as char);
                        } else {
                            run = Some((i, (v as char).to_string()));
                        }
                    }
                    j += 3;
                }
                Some(c) if c.is_ascii_alphabetic() => {
                    let mut name = String::new();
                    while j < b.len() && (b[j] as char).is_ascii_alphabetic() {
                        name.push(b[j] as char);
                        j += 1;
                    }
                    // Optional numeric parameter (possibly negative).
                    let num_start = j;
                    if b.get(j) == Some(&b'-') {
                        j += 1;
                    }
                    while j < b.len() && (b[j] as char).is_ascii_digit() {
                        j += 1;
                    }
                    let num: Option<i64> = text.get(num_start..j).and_then(|s| s.parse().ok());
                    // A following space is the control word delimiter.
                    if b.get(j) == Some(&b' ') {
                        j += 1;
                    }
                    match name.as_str() {
                        "par" | "line" => {
                            if let Some((start, s)) = run.take() {
                                p.piece(&s, (start, i));
                            }
                            p.paragraph();
                        }
                        "tab" => {
                            if let Some((start, s)) = run.take() {
                                p.piece(&s, (start, i));
                            }
                            p.sep("\t");
                        }
                        "u" => {
                            if let Some((start, s)) = run.take() {
                                p.piece(&s, (start, i));
                            }
                            if let Some(n) = num {
                                let cp = if n < 0 {
                                    (n as i32 + 65536) as u32
                                } else {
                                    n as u32
                                };
                                if let Some(ch) = char::from_u32(cp) {
                                    p.piece(&ch.to_string(), (i, j));
                                }
                            }
                            // Skip the fallback character(s) after \uN.
                            let mut fb = 1usize;
                            if b.get(j) == Some(&b'\\') && b.get(j + 1) == Some(&b'\'') {
                                fb = 4; // hex-escaped fallback
                            }
                            j += fb;
                        }
                        "bin" => {
                            if let Some((start, s)) = run.take() {
                                p.piece(&s, (start, i));
                            }
                            j += num.unwrap_or(0).max(0) as usize;
                        }
                        _ => {
                            if let Some((start, s)) = run.take() {
                                p.piece(&s, (start, i));
                            }
                        }
                    }
                }
                _ => {
                    if let Some((start, s)) = run.take() {
                        p.piece(&s, (start, i));
                    }
                }
            }
            i = j;
            continue;
        }
        // Plain text byte.
        if let Some(r) = run.as_mut() {
            if r.1.is_empty() {
                r.0 = i;
            }
            r.1.push(b[i] as char);
        } else {
            run = Some((i, (b[i] as char).to_string()));
        }
        i += 1;
    }
    if let Some((start, s)) = run.take() {
        p.piece(&s, (start, b.len()));
    }
    Ok(p.finish())
}

/// Decode one PDF literal string starting at `open` (the `(`). Returns the
/// decoded bytes and the index one past the closing `)`.
fn pdf_literal(content: &[u8], open: usize) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    let mut i = open + 1;
    let mut depth = 1usize;
    while i < content.len() && depth > 0 {
        match content[i] {
            b'\\' => {
                i += 1;
                match content.get(i) {
                    Some(b'n') => out.push(b'\n'),
                    Some(b'r') => out.push(b'\r'),
                    Some(b't') => out.push(b'\t'),
                    Some(b'b') => out.push(0x08),
                    Some(b'f') => out.push(0x0C),
                    Some(c @ (b'(' | b')' | b'\\')) => out.push(*c),
                    Some(_) => {
                        // Octal escape \ddd (up to three digits).
                        let mut v = 0u32;
                        let mut n = 0;
                        while n < 3 && i < content.len() && (b'0'..=b'7').contains(&content[i]) {
                            v = v * 8 + (content[i] - b'0') as u32;
                            i += 1;
                            n += 1;
                        }
                        if n > 0 {
                            out.push((v & 0xFF) as u8);
                            continue;
                        }
                    }
                    None => {}
                }
                i += 1;
            }
            b'(' => {
                depth += 1;
                out.push(b'(');
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth > 0 {
                    out.push(b')');
                }
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    (out, i)
}

/// Skip horizontal whitespace and embedded newlines.
fn skip_ws(content: &[u8], mut i: usize) -> usize {
    while i < content.len() && (content[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// Read an operator token (letters plus quote chars) starting at `i`.
fn read_op(content: &[u8], mut i: usize) -> String {
    let start = i;
    while i < content.len() {
        let c = content[i];
        if c.is_ascii_alphabetic() || c == b'\'' || c == b'"' {
            i += 1;
        } else {
            break;
        }
    }
    String::from_utf8_lossy(&content[start..i]).to_string()
}

/// Extract the text-showing operations of one decoded content stream into
/// pieces; byte offsets point into the decoded stream.
fn pdf_stream(content: &[u8], b: &mut PieceBuilder) {
    let mut i = 0;
    while i < content.len() {
        match content[i] {
            b'(' => {
                let (bytes, end) = pdf_literal(content, i);
                let op_at = skip_ws(content, end);
                let op = read_op(content, op_at);
                if op == "Tj" || op == "'" || op == "\"" {
                    let txt = String::from_utf8_lossy(&bytes);
                    b.piece(txt.trim_start_matches('\n'), (i, end));
                }
                i = if op.is_empty() { end } else { op_at + op.len() };
            }
            b'[' => {
                // TJ array: collect string elements until the closing ].
                let mut joined = String::new();
                let mut j = i + 1;
                let mut first_span = None;
                while j < content.len() && content[j] != b']' {
                    if content[j] == b'(' {
                        let (bytes, end) = pdf_literal(content, j);
                        if first_span.is_none() {
                            first_span = Some((j, end));
                        }
                        joined.push_str(&String::from_utf8_lossy(&bytes));
                        j = end;
                    } else {
                        j += 1;
                    }
                }
                let op_at = skip_ws(content, j + 1);
                let op = read_op(content, op_at);
                if op == "TJ" {
                    b.piece(&joined, first_span.unwrap_or((i, j)));
                }
                i = if op.is_empty() {
                    j + 1
                } else {
                    op_at + op.len()
                };
            }
            _ => i += 1,
        }
    }
}

/// PDF body text: text-showing operators from every page's decoded content
/// streams. Byte offsets point into the decoded stream of the owning page.
pub fn pdf(path: &str) -> anyhow::Result<ExtractedText> {
    let doc = lopdf::Document::load(path).map_err(|e| anyhow::anyhow!("load PDF: {e}"))?;
    let mut b = PieceBuilder::new("(pdf content)");
    for (page_num, object_id) in doc.get_pages() {
        b.set_part(&format!("page {page_num} content stream"));
        let page = match doc.get_object(object_id) {
            Ok(o) => o,
            Err(_) => continue,
        };
        let dict = match page.as_dict() {
            Ok(d) => d,
            Err(_) => continue,
        };
        let contents = match dict.get_deref(b"Contents", &doc) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let streams: Vec<Vec<u8>> = match contents {
            lopdf::Object::Stream(s) => vec![s
                .decompressed_content()
                .unwrap_or_else(|_| s.content.clone())],
            lopdf::Object::Array(items) => items
                .iter()
                .filter_map(|o| o.as_stream().ok())
                .map(|s| {
                    s.decompressed_content()
                        .unwrap_or_else(|_| s.content.clone())
                })
                .collect(),
            _ => Vec::new(),
        };
        for stream in streams {
            pdf_stream(&stream, &mut b);
            b.paragraph();
        }
    }
    Ok(b.finish())
}

/// Dispatch extraction by the handler's format name.
/// Whole-file text for plain-text formats: one piece, raw = file bytes.
fn plain(path: &str) -> anyhow::Result<ExtractedText> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
    let raw_len = text.len();
    let mut b = PieceBuilder::new("(text)");
    b.piece(&text, (0, raw_len));
    Ok(b.finish())
}

pub fn extract(format: &str, path: &str) -> anyhow::Result<ExtractedText> {
    match format {
        "docx" => docx(path),
        "odt" => odt(path),
        "rtf" => rtf(path),
        "pdf" => pdf(path),
        "txt" | "md" => plain(path),
        other => anyhow::bail!("unsupported format {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_tracks_offsets_and_locate() {
        let mut b = PieceBuilder::new("test.xml");
        b.piece("hello", (10, 15));
        b.sep("\n");
        b.piece("world", (20, 25));
        let e = b.finish();
        assert_eq!(e.text, "hello\nworld");
        assert_eq!(e.pieces.len(), 2);
        assert_eq!(e.pieces[1].text_offset, 6);
        let (off, p) = e.locate(7).unwrap();
        assert_eq!(off, 1);
        assert_eq!(p.text, "world");
        assert!(e.locate(5).is_none());
    }

    #[test]
    fn clip_range_clips_pieces() {
        let mut b = PieceBuilder::new("t");
        b.piece("abcdefghij", (0, 10));
        let e = b.finish();
        let clips = e.clip_range(2, 5);
        assert_eq!(clips.len(), 1);
        assert_eq!(
            &e.pieces[0].text[clips[0].char_start..clips[0].char_end],
            "cde"
        );
    }

    #[test]
    fn unescape_handles_entities() {
        assert_eq!(unescape_xml("a&amp;b &lt;c&gt; &#65;&#x42;"), "a&b <c> AB");
        assert_eq!(unescape_xml("plain"), "plain");
        assert_eq!(unescape_xml("dangling &nb"), "dangling &nb");
    }

    #[test]
    fn pdf_literal_decodes_escapes() {
        let s = b"(Hello \\nWorld)(nested \\(x\\))";
        let (bytes, end) = pdf_literal(s, 0);
        assert_eq!(String::from_utf8(bytes).unwrap(), "Hello \nWorld");
        let (bytes2, _) = pdf_literal(s, end);
        assert_eq!(String::from_utf8(bytes2).unwrap(), "nested (x)");
    }

    #[test]
    fn pdf_stream_finds_tj_and_tj_array() {
        let content = b"BT (Hello PDF) Tj 0 10 Td [(A) -250 (B)] TJ ET";
        let mut b = PieceBuilder::new("page 1 content stream");
        pdf_stream(content, &mut b);
        let e = b.finish();
        assert_eq!(e.text, "Hello PDFAB");
        assert_eq!(e.pieces.len(), 2);
    }
}
