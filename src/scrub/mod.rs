// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

pub mod docx;
pub mod format;
pub mod inventory;
pub mod keys;
pub mod odt;
pub mod pdf;
pub mod rtf;
#[allow(clippy::module_inception)]
pub mod scrub;
pub(crate) mod xmlwalk;

/// Dispatch a path to the FormatHandler for its extension.
pub fn handler_for(path: &str) -> anyhow::Result<Box<dyn format::FormatHandler>> {
    let lower = path.to_lowercase();
    if lower.ends_with(".pdf") {
        Ok(Box::new(pdf::PdfHandler))
    } else if lower.ends_with(".docx") {
        Ok(Box::new(docx::DocxHandler))
    } else if lower.ends_with(".odt") {
        Ok(Box::new(odt::OdtHandler))
    } else if lower.ends_with(".rtf") {
        Ok(Box::new(rtf::RtfHandler))
    } else {
        anyhow::bail!("unsupported format; use .docx, .odt, .rtf or .pdf")
    }
}
