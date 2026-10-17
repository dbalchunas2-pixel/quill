// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at http://www.apache.org/licenses/LICENSE-2.0

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "quill", version, about = "Local-first document hygiene: inventory, scrub, report")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List and classify every part inside a DOCX
    Inventory { doc: String },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Inventory { doc } => quill::scrub::inventory::run(&doc),
    }
}
