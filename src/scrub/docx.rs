// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! DOCX (OOXML) implementation of `FormatHandler`.

use super::format::{CustomMap, FormatHandler};
use super::inventory::PartRow;
use super::keys::KeyRow;
use super::scrub::{Policy, ReportEntry};

pub struct DocxHandler;

impl FormatHandler for DocxHandler {
    fn name(&self) -> &'static str {
        "docx"
    }

    fn inventory(&self, path: &str) -> anyhow::Result<Vec<PartRow>> {
        super::inventory::parts(path)
    }

    fn key_inventory(&self, path: &str) -> anyhow::Result<Vec<KeyRow>> {
        super::keys::keys_of(path)
    }

    fn scrub(
        &self,
        doc: &str,
        out: &str,
        policy: Policy,
        custom: Option<&CustomMap>,
    ) -> anyhow::Result<(Vec<ReportEntry>, String)> {
        super::scrub::scrub_file(doc, out, policy, custom)
    }
}
