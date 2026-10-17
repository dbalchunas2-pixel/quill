// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at http://www.apache.org/licenses/LICENSE-2.0

use clap::{Parser, Subcommand};
use quill::scrub::docx::DocxHandler;
use quill::scrub::format::FormatHandler;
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
    /// List and classify every part inside a DOCX
    Inventory { doc: String },
    /// List every metadata key with its risk class
    Keys { doc: String },
    /// Scrub a DOCX according to a policy, writing a new file + JSON report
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

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let handler = DocxHandler;
    match cli.cmd {
        Cmd::Inventory { doc } => {
            let rows = handler.inventory(&doc)?;
            quill::scrub::inventory::print_rows(&rows);
        }
        Cmd::Keys { doc } => {
            let rows = handler.key_inventory(&doc)?;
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
            let (report, report_path) = handler.scrub(&doc, &out, p, custom_map.as_ref())?;
            quill::scrub::scrub::print_report(&report, &report_path);
        }
    }
    Ok(())
}
