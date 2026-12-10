// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at http://www.apache.org/licenses/LICENSE-2.0

use clap::{Parser, Subcommand};
use quill::scrub::scrub::Policy;
use sha2::{Digest, Sha256};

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
    /// Build or score a Voice Lock profile (personal style stylometry)
    Voice {
        #[command(subcommand)]
        action: VoiceAction,
    },
    /// Rewrite a document (or stdin text) in your voice via a local LLM
    Rewrite {
        /// Text document (.txt/.md) to rewrite; omit and pass --stdin
        doc: Option<String>,
        /// Voice profile JSON built by `quill voice build`
        #[arg(long)]
        profile: String,
        #[arg(long, default_value = "http://localhost:11434")]
        endpoint: String,
        #[arg(long, default_value = "llama3.1:8b")]
        model: String,
        #[arg(long, default_value_t = 3)]
        candidates: u32,
        /// Minimum Voice Lock score to accept a candidate
        #[arg(long, default_value_t = 70)]
        threshold: u8,
        #[arg(long, default_value_t = 0.7)]
        temperature: f64,
        /// Write the rewritten document here (default: <stem>.rewritten.<ext>)
        #[arg(long)]
        output: Option<String>,
        /// Rewrite text piped on stdin instead of a file
        #[arg(long)]
        stdin: bool,
        /// Emit the outcome as JSON
        #[arg(long)]
        json: bool,
    },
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

#[derive(clap::Subcommand)]
enum VoiceAction {
    /// Build a voice profile from one or more sample text files
    Build {
        samples: Vec<String>,
        /// Write the profile JSON here
        #[arg(short, long, default_value = "voice-profile.json")]
        out: String,
        /// Name stored inside the profile
        #[arg(long, default_value = "david")]
        name: String,
    },
    /// Score text (file, or stdin when omitted) against a profile
    Score {
        profile: String,
        doc: Option<String>,
        /// Emit the score as JSON
        #[arg(long)]
        json: bool,
    },
}

fn load_profile(path: &str) -> anyhow::Result<quill::voice_lock::Profile> {
    let raw = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&raw)?)
}

fn ledger_path() -> String {
    std::env::var("QUILL_LEDGER").unwrap_or_else(|_| {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        format!("{home}/.config/quill/ledger.jsonl")
    })
}

fn append_ledger(
    action: &str,
    doc_name: &str,
    doc_hash: &str,
    policy: &str,
    detail: &str,
) -> anyhow::Result<quill::ledger::LedgerEntry> {
    let path = ledger_path();
    if let Some(parent) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(quill::ledger::Ledger::open(&path)?.append(action, doc_name, doc_hash, policy, detail)?)
}

fn doc_sha256(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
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
        Cmd::Voice { action } => match action {
            VoiceAction::Build { samples, out, name } => {
                let mut texts = Vec::new();
                for s in &samples {
                    texts.push(std::fs::read_to_string(s)?);
                }
                let refs: Vec<&str> = texts.iter().map(|s| s.as_str()).collect();
                let profile = quill::voice_lock::Profile::build(&name, &refs);
                std::fs::write(&out, serde_json::to_string_pretty(&profile)?)?;
                println!("built profile \"{name}\" from {} sample(s) -> {out}", samples.len());
            }
            VoiceAction::Score { profile, doc, json } => {
                let p = load_profile(&profile)?;
                let text = match doc.as_deref() {
                    Some(d) => std::fs::read_to_string(d)?,
                    None => {
                        use std::io::Read;
                        let mut t = String::new();
                        std::io::stdin().read_to_string(&mut t)?;
                        t
                    }
                };
                let s = quill::voice_lock::score(&text, &p);
                if json {
                    println!("{}", serde_json::to_string_pretty(&s)?);
                } else {
                    println!("score: {}/100", s.score);
                    if !s.stock_hits.is_empty() {
                        println!("stock phrases: {}", s.stock_hits.join(", "));
                    }
                    for (name, excess) in &s.outliers {
                        println!("outlier: {name} ({excess:.2})");
                    }
                }
            }
        },
        Cmd::Rewrite {
            doc,
            profile,
            endpoint,
            model,
            candidates,
            threshold,
            temperature,
            output,
            stdin,
            json,
        } => {
            let p = load_profile(&profile)?;
            let (doc_name, text) = if stdin {
                use std::io::Read;
                let mut t = String::new();
                std::io::stdin().read_to_string(&mut t)?;
                ("<stdin>".to_string(), t)
            } else {
                let d = match doc.clone() {
                    Some(d) => d,
                    None => anyhow::bail!("provide a document path or --stdin"),
                };
                (d.clone(), std::fs::read_to_string(&d)?)
            };
            let cfg = quill::rewrite::RewriteConfig {
                endpoint,
                model,
                candidates,
                voice_threshold: threshold,
                temperature,
            };
            let outcome = quill::rewrite::rewrite(&text, &p, &cfg, &quill::rewrite::OllamaClient)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let entry = append_ledger(
                "rewrite",
                &doc_name,
                &doc_sha256(text.as_bytes()),
                &cfg.model,
                &format!(
                    "kept_original={} voice_score={}",
                    outcome.kept_original, outcome.voice_score
                ),
            )?;
            if stdin {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "doc": doc_name,
                            "kept_original": outcome.kept_original,
                            "voice_score": outcome.voice_score,
                            "candidates": outcome.candidate_scores,
                            "ledger_seq": entry.seq,
                            "text": outcome.text,
                        }))?
                );
                } else {
                    print!("{}", outcome.text);
                    eprintln!(
                        "--- kept_original={} voice_score={} ledger_seq={}",
                        outcome.kept_original, outcome.voice_score, entry.seq
                    );
                }
            } else {
                let path = std::path::Path::new(&doc_name);
                let out_path = output.clone().unwrap_or_else(|| {
                    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("doc");
                    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("txt");
                    path.with_file_name(format!("{stem}.rewritten.{ext}"))
                        .to_string_lossy()
                        .to_string()
                });
                std::fs::write(&out_path, &outcome.text)?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "doc": doc_name,
                            "output": out_path,
                            "kept_original": outcome.kept_original,
                            "voice_score": outcome.voice_score,
                            "candidates": outcome.candidate_scores,
                            "ledger_seq": entry.seq,
                        }))?
                );
                } else {
                    if outcome.kept_original {
                        println!("kept original (no candidate cleared the voice threshold)");
                    } else {
                        println!("rewrote with best candidate");
                    }
                    println!("voice score: {}/100", outcome.voice_score);
                    println!("output: {out_path}");
                    println!("ledger: seq {}", entry.seq);
                }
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
