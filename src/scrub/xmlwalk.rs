// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! quick-xml document walking shared by the DOCX and ODF scrubbers.
//!
//! These helpers replace the previous flat-regex rewriting. Elements are
//! selected by walking the document with quick-xml (so nesting, quoted
//! attributes containing `>` and CDATA sections are handled correctly), while
//! untouched content is written back verbatim byte for byte.

use quick_xml::events::Event;
use quick_xml::Reader;

/// What to do with one leaf element.
pub enum LeafDecision {
    Keep,
    Remove,
    ReplaceValue(String),
}

struct Frame {
    full: String,
    start_raw: String,
    char_data: String,
    inner: String,
    has_markup: bool,
}

fn emit_event(out: &mut String, ev: &Event) {
    match ev {
        Event::Start(e) => {
            out.push('<');
            out.push_str(e);
            out.push('>');
        }
        Event::Empty(e) => {
            out.push('<');
            out.push_str(e);
            out.push_str("/>");
        }
        Event::End(e) => {
            out.push_str("</");
            out.push_str(e);
            out.push('>');
        }
        Event::Text(e) => out.push_str(e),
        Event::CData(e) => {
            out.push_str("<![CDATA[");
            out.push_str(e);
            out.push_str("]]>");
        }
        Event::Comment(e) => {
            out.push_str("<!--");
            out.push_str(e);
            out.push_str("-->");
        }
        Event::PI(e) => {
            out.push_str("<?");
            out.push_str(e);
            out.push_str("?>");
        }
        Event::Decl(e) => {
            out.push_str("<?");
            out.push_str(e);
            out.push_str("?>");
        }
        Event::DocType(e) => {
            out.push_str("<!DOCTYPE ");
            out.push_str(e);
            out.push('>');
        }
        Event::GeneralRef(e) => {
            out.push('&');
            out.push_str(e);
            out.push(';');
        }
        _ => {}
    }
}

/// Walk well-formed XML and visit every leaf element (elements whose content
/// is only character data: text, entity references and CDATA sections).
/// `decide(full_name, local_name, raw_attrs, raw_char_data)` returns what to
/// do with the element; everything else is written back verbatim. On a parse
/// error the input is returned unchanged.
pub fn rewrite_leaf_elements<F>(xml: &str, mut decide: F) -> String
where
    F: FnMut(&str, &str, &str, &str) -> LeafDecision,
{
    let mut reader = Reader::from_str(xml);
    let mut out = String::with_capacity(xml.len());
    let mut stack: Vec<Frame> = Vec::new();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let ev = match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) => break,
            Ok(ev) => ev,
            Err(_) => return xml.to_string(),
        };
        match &ev {
            Event::Start(e) => {
                stack.push(Frame {
                    full: e.name().as_ref().to_string(),
                    start_raw: format!("<{}>", &**e),
                    char_data: String::new(),
                    inner: String::new(),
                    has_markup: false,
                });
            }
            Event::Empty(e) => {
                let raw = format!("<{}/>", &**e);
                match stack.last_mut() {
                    Some(p) => {
                        p.has_markup = true;
                        p.inner.push_str(&raw);
                    }
                    None => out.push_str(&raw),
                }
            }
            Event::End(e) => {
                let end_full = e.name().as_ref().to_string();
                let frame = match stack.pop() {
                    Some(f) => f,
                    None => {
                        emit_event(&mut out, &ev);
                        continue;
                    }
                };
                let rendered = render_frame(frame, &end_full, &mut decide);
                match stack.last_mut() {
                    Some(p) => {
                        p.has_markup = true;
                        p.inner.push_str(&rendered);
                    }
                    None => out.push_str(&rendered),
                }
            }
            Event::Text(_) | Event::GeneralRef(_) | Event::CData(_) => {
                let mut piece = String::new();
                emit_event(&mut piece, &ev);
                match stack.last_mut() {
                    Some(p) => {
                        p.char_data.push_str(&piece);
                        p.inner.push_str(&piece);
                    }
                    None => out.push_str(&piece),
                }
            }
            other => {
                let mut piece = String::new();
                emit_event(&mut piece, other);
                match stack.last_mut() {
                    Some(p) => {
                        p.has_markup = true;
                        p.inner.push_str(&piece);
                    }
                    None => out.push_str(&piece),
                }
            }
        }
    }
    if stack.is_empty() {
        out
    } else {
        xml.to_string()
    }
}

fn render_frame<F>(frame: Frame, end_full: &str, decide: &mut F) -> String
where
    F: FnMut(&str, &str, &str, &str) -> LeafDecision,
{
    let end_tag = format!("</{}>", end_full);
    if frame.has_markup {
        return format!("{}{}{}", frame.start_raw, frame.inner, end_tag);
    }
    let local = frame.full.rsplit(':').next().unwrap_or(&frame.full);
    let attrs_raw = &frame.start_raw[1 + frame.full.len()..frame.start_raw.len() - 1];
    match decide(&frame.full, local, attrs_raw, &frame.char_data) {
        LeafDecision::Keep => format!("{}{}{}", frame.start_raw, frame.inner, end_tag),
        LeafDecision::Remove => String::new(),
        LeafDecision::ReplaceValue(v) => format!(
            "{}{}{}",
            frame.start_raw,
            quick_xml::escape::escape(&v),
            end_tag
        ),
    }
}

/// Call `f` with the raw name of every attribute on every element.
pub fn visit_attr_names<F: FnMut(&str)>(xml: &str, mut f: F) {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) => break,
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                for a in e.attributes().flatten() {
                    f(a.key.as_ref());
                }
            }
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

/// Strip attributes selected by their parsed names, never by text in values.
pub fn strip_attrs_matching<F>(xml: &str, mut pred: F) -> (String, usize)
where
    F: FnMut(&str) -> bool,
{
    let mut reader = Reader::from_str(xml);
    let mut out = String::with_capacity(xml.len());
    let mut total = 0;
    loop {
        let ev = match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(ev) => ev,
            Err(_) => return (xml.to_string(), 0),
        };
        match &ev {
            Event::Start(e) | Event::Empty(e) => {
                let mut cleaned = e.to_owned();
                cleaned.clear_attributes();
                let mut removed = 0;
                for attr in e.attributes() {
                    let Ok(mut attr) = attr else {
                        return (xml.to_string(), 0);
                    };
                    if pred(attr.key.as_ref()) {
                        removed += 1;
                    } else {
                        // Attribute values are already escaped. Preserve them as
                        // parsed attributes rather than escaping a second time.
                        attr.value = attr.value.replace('"', "&quot;").into();
                        cleaned.push_attribute(attr);
                    }
                }
                if removed == 0 {
                    emit_event(&mut out, &ev);
                } else {
                    total += removed;
                    let event = if matches!(ev, Event::Empty(_)) {
                        Event::Empty(cleaned)
                    } else {
                        Event::Start(cleaned)
                    };
                    emit_event(&mut out, &event);
                }
            }
            other => emit_event(&mut out, other),
        }
    }
    (out, total)
}

/// Read one attribute value with XML quoting and entity handling.
pub fn attribute_value(attrs: &str, name: &str) -> Option<String> {
    let start = quick_xml::events::BytesStart::from_content(format!("e{attrs}"), 1);
    start.attributes().flatten().find_map(|a| {
        (a.key.as_ref() == name)
            .then(|| {
                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .ok()
                    .map(|v| v.into_owned())
            })
            .flatten()
    })
}

/// Remove every element (self-closing or with its whole subtree) for which
/// `pred(full_name, local_name, raw_attrs)` returns true. Returns the
/// rewritten document and the number of elements removed.
pub fn remove_elements<F>(xml: &str, mut pred: F) -> (String, usize)
where
    F: FnMut(&str, &str, &str) -> bool,
{
    let mut reader = Reader::from_str(xml);
    let mut out = String::with_capacity(xml.len());
    let mut buf = Vec::new();
    let mut count = 0usize;
    let mut skip_depth = 0usize;
    loop {
        buf.clear();
        let ev = match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) => break,
            Ok(ev) => ev,
            Err(_) => return (xml.to_string(), 0),
        };
        if skip_depth > 0 {
            match &ev {
                Event::Start(_) => skip_depth += 1,
                Event::End(_) => skip_depth -= 1,
                _ => {}
            }
            continue;
        }
        match &ev {
            Event::Start(e) => {
                let full = e.name().as_ref().to_string();
                let local = full.rsplit(':').next().unwrap_or(&full).to_string();
                if pred(&full, &local, e.attributes_raw()) {
                    count += 1;
                    skip_depth = 1;
                } else {
                    emit_event(&mut out, &ev);
                }
            }
            Event::Empty(e) => {
                let full = e.name().as_ref().to_string();
                let local = full.rsplit(':').next().unwrap_or(&full).to_string();
                if pred(&full, &local, e.attributes_raw()) {
                    count += 1;
                } else {
                    emit_event(&mut out, &ev);
                }
            }
            other => emit_event(&mut out, other),
        }
    }
    (out, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_preserves_declarations_entities_comments_and_cdata() {
        let xml = "<?xml version=\"1.0\"?><!DOCTYPE root [<!ENTITY name 'Alice'>]><?test ok?><root note='a > b'><!--keep--><title>A &amp; B &name;<![CDATA[ > C]]></title><empty/></root>";
        assert_eq!(
            rewrite_leaf_elements(xml, |_, _, _, _| LeafDecision::Keep),
            xml
        );
        assert_eq!(remove_elements(xml, |_, _, _| false), (xml.into(), 0));
        assert_eq!(strip_attrs_matching(xml, |_| false), (xml.into(), 0));
    }

    #[test]
    fn incomplete_document_is_not_truncated() {
        let xml = "<root><title>keep</title>";
        assert_eq!(
            rewrite_leaf_elements(xml, |_, _, _, _| LeafDecision::Keep),
            xml
        );
    }
}
