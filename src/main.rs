// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at http://www.apache.org/licenses/LICENSE-2.0

use clap::{Parser, Subcommand};
use quill::scrub::docx::DocxHandler;
use quill::scrub::format::FormatHandler;
use quill::scrub::odt::OdtHandler;
use quill::scrub::rtf::RtfHandler;
use quill::scrub::pdf::PdfHandler;
use quill::scrub::scrub::Policy;

#[derive(Parser)]
#[command(
    name = "quill",
    version,
    about = "Local-first document hygiene: inventory, scrub, report"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List and classify every part inside a document
    Inventory { doc: String },
    /// List every metadata key with its risk class
    Keys { doc: String },
    /// Scrub a document according to a policy, writing a new file + JSON report
    Scrub {
        doc: String,
        #[arg(short, long)]
        out: String,
        #[arg(long, default_value = "safe")]
        policy: String,
        #[arg(long)]
        custom: Option<String>,
    },
}

fn is_pdf(path: &str) -> bool {
    path.to_lowercase().ends_with(".pdf")
}

fn handler_for(path: &str) -> anyhow::Result<Box<dyn FormatHandler>> {
    if is_pdf(path) {
        Ok(Box::new(PdfHandler))
    } else if path.to_lowercase().ends_with(".docx") {
        Ok(Box::new(DocxHandler))
    } else if path.to_lowercase().ends_with(".odt") {
        Ok(Box::new(OdtHandler))
    } else if path.to_lowercase().ends_with(".rtf") {
        Ok(Box::new(RtfHandler))
    } else {
        anyhow::bail!("unsupported format; use .docx, .odt, .rtf or .pdf")
    }
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Inventory { doc } => {
            let rows = handler_for(&doc)?.inventory(&doc)?;
            if is_pdf(&doc) {
                quill::scrub::pdf::print_rows(&rows);
            } else {
                quill::scrub::inventory::print_rows(&rows);
            }
        }
        Cmd::Keys { doc } => {
            let rows = handler_for(&doc)?.key_inventory(&doc)?;
            quill::scrub::keys::print_rows(&rows);
        }
        Cmd::Scrub {
            doc,
            out,
            policy,
            custom,
        } => {
            let p = match policy.as_str() {
                "safe" => Policy::Safe,
                "deep" => Policy::Deep,
                "custom" => Policy::Custom,
                other => anyhow::bail!("unknown policy {other}; use safe|deep|custom"),
            };
            let custom_map = match custom.as_deref() {
                Some(path) => {
                    let raw = std::fs::read_to_string(path)?;
                    Some(serde_json::from_str::<quill::scrub::format::CustomMap>(
                        &raw,
                    )?)
                }
                None => None,
            };
            let handler = handler_for(&doc)?;
            let (report, report_path) = handler.scrub(&doc, &out, p, custom_map.as_ref())?;
            quill::scrub::scrub::print_report(&report, &report_path);
        }
    }
    Ok(())
}
