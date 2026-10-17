// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at http://www.apache.org/licenses/LICENSE-2.0

use clap::{Parser, Subcommand};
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
    /// Check a document's body text and print suggestions grouped by span
    Check {
        doc: String,
        /// Emit the report as JSON
        #[arg(long)]
        json: bool,
    },
    /// Explain what a rule id means in plain English
    Explain { rule_id: String },
    /// Watch a directory and scrub every new or changed document
    Watch {
        /// Directory to watch
        dir: String,
        /// Directory that receives cleaned copies
        #[arg(short, long)]
        out: String,
        #[arg(long, default_value = "safe")]
        policy: String,
        /// Seconds between polling passes
        #[arg(long, default_value = "2")]
        interval: f64,
        #[arg(long)]
        custom: Option<String>,
    },
}

fn parse_policy(s: &str) -> anyhow::Result<Policy> {
    match s {
        "safe" => Ok(Policy::Safe),
        "deep" => Ok(Policy::Deep),
        "custom" => Ok(Policy::Custom),
        other => anyhow::bail!("unknown policy {other}; use safe|deep|custom"),
    }
}

fn load_custom(custom: &Option<String>) -> anyhow::Result<Option<quill::scrub::format::CustomMap>> {
    match custom.as_deref() {
        Some(path) => {
            let raw = std::fs::read_to_string(path)?;
            Ok(Some(serde_json::from_str(&raw)?))
        }
        None => Ok(None),
    }
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Inventory { doc } => {
            let rows = quill::scrub::handler_for(&doc)?.inventory(&doc)?;
            if doc.to_lowercase().ends_with(".pdf") {
                quill::scrub::pdf::print_rows(&rows);
            } else {
                quill::scrub::inventory::print_rows(&rows);
            }
        }
        Cmd::Keys { doc } => {
            let rows = quill::scrub::handler_for(&doc)?.key_inventory(&doc)?;
            quill::scrub::keys::print_rows(&rows);
        }
        Cmd::Scrub {
            doc,
            out,
            policy,
            custom,
        } => {
            let p = parse_policy(&policy)?;
            let custom_map = load_custom(&custom)?;
            let handler = quill::scrub::handler_for(&doc)?;
            let (report, report_path) = handler.scrub(&doc, &out, p, custom_map.as_ref())?;
            quill::scrub::scrub::print_report(&report, &report_path);
        }
        Cmd::Check { doc, json } => {
            quill::check::run(&doc, json)?;
        }
        Cmd::Explain { rule_id } => {
            let engine = quill::engine::Engine::new();
            match engine.explain(&rule_id) {
                Some(text) => println!("{rule_id}: {text}"),
                None => anyhow::bail!(
                    "unknown rule id {rule_id} (see harper rule names in check output)"
                ),
            }
        }
        Cmd::Watch {
            dir,
            out,
            policy,
            interval,
            custom,
        } => {
            if interval <= 0.0 || interval > 3600.0 {
                anyhow::bail!("interval must be between 0 and 3600 seconds");
            }
            let p = parse_policy(&policy)?;
            let custom_map = load_custom(&custom)?;
            quill::watch::run(
                std::path::Path::new(&dir),
                std::path::Path::new(&out),
                p,
                custom_map.as_ref(),
                std::time::Duration::from_secs_f64(interval),
            )?;
        }
    }
    Ok(())
}
