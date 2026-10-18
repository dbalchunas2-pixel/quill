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
    /// Apply check suggestions to a document, writing a new file
    Fix {
        doc: String,
        /// Prompt per suggestion instead of applying safe fixes only
        #[arg(long)]
        interactive: bool,
        /// Write the fixed document here (default: <stem>.fixed.<ext>)
        #[arg(long)]
        output: Option<String>,
        /// Emit the report as JSON
        #[arg(long)]
        json: bool,
    },
    /// Manage rule packs (TOML rule directories)
    Pack {
        #[command(subcommand)]
        action: PackAction,
    },
    /// Manage the custom dictionary (accept/reject word lists)
    Dict {
        #[command(subcommand)]
        action: DictAction,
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
#[derive(clap::Subcommand)]
enum DictAction {
    /// Add a word to the accept list (or reject list with --reject)
    Add {
        word: String,
        /// Add to the reject list instead: always flag this word
        #[arg(long)]
        reject: bool,
    },
    /// Remove a word from both lists
    Remove { word: String },
    /// Print the custom dictionary
    List {
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
}
#[derive(clap::Subcommand)]
enum PackAction {
    /// Install a pack from a directory of TOML rule files
    Install { path: String },
    /// List installed packs and their rule counts
    List {
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Re-enable a disabled pack
    Enable { name: String },
    /// Disable a pack without uninstalling it
    Disable { name: String },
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
        Cmd::Fix {
            doc,
            interactive,
            output,
            json,
        } => {
            quill::fix::run(&doc, interactive, output.as_deref(), json)?;
        }
        Cmd::Pack { action } => match action {
            PackAction::Install { path } => {
                let name = quill::pack::install(&path)?;
                println!("installed pack {name}");
            }
            PackAction::List { json } => {
                let packs = quill::pack::list()?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&packs)?);
                } else if packs.is_empty() {
                    println!("no packs installed");
                } else {
                    for p in packs {
                        let name = p.name.clone();
                        let rules = p.rules;
                        println!(
                            "{name}: {rules} rule(s), {}",
                            if p.enabled { "enabled" } else { "disabled" }
                        );
                    }
                }
            }
            PackAction::Enable { name } => {
                quill::pack::set_enabled(&name, true)?;
                println!("enabled {name}");
            }
            PackAction::Disable { name } => {
                quill::pack::set_enabled(&name, false)?;
                println!("disabled {name}");
            }
        },
        Cmd::Dict { action } => match action {
            DictAction::Add { word, reject } => {
                let path = quill::dict::DictConfig::config_path();
                let mut cfg = quill::dict::DictConfig::load(&path)?;
                if cfg.add(&word, reject) {
                    cfg.save(&path)?;
                    let list = if reject { "reject" } else { "accept" };
                    println!("added {word} to {list} ({path})");
                } else {
                    println!("{word} already present");
                }
            }
            DictAction::Remove { word } => {
                let path = quill::dict::DictConfig::config_path();
                let mut cfg = quill::dict::DictConfig::load(&path)?;
                if cfg.remove(&word) {
                    cfg.save(&path)?;
                    println!("removed {word} ({path})");
                } else {
                    println!("{word} not in dictionary");
                }
            }
            DictAction::List { json } => {
                let path = quill::dict::DictConfig::config_path();
                let cfg = quill::dict::DictConfig::load(&path)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&cfg)?);
                } else {
                    let a = if cfg.accept.is_empty() {
                        "-".to_string()
                    } else {
                        cfg.accept.join(", ")
                    };
                    let r = if cfg.reject.is_empty() {
                        "-".to_string()
                    } else {
                        cfg.reject.join(", ")
                    };
                    println!("accept: {a}");
                    println!("reject: {r}");
                }
            }
        },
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
