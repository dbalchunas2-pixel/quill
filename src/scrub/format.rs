// Copyright 2026 David Balchunas Jr.
// Licensed under the Apache License, Version 2.0; see http://www.apache.org/licenses/LICENSE-2.0

//! Format-agnostic interface for the scrubber. Each document format (DOCX,
//! PDF, ODT, RTF) implements this trait so the CLI can treat them uniformly.

use super::inventory::PartRow;
use super::keys::KeyRow;
use super::scrub::{CustomAction, Policy, ReportEntry};
use std::collections::BTreeMap;

/// Key -> action overrides used by the Custom policy.
pub type CustomMap = BTreeMap<String, CustomAction>;

pub trait FormatHandler {
    /// Short lowercase name of the format, e.g. "docx".
    fn name(&self) -> &'static str;

    /// Classify every part of the document at `path`.
    fn inventory(&self, path: &str) -> anyhow::Result<Vec<PartRow>>;

    /// Collect every metadata key with its risk class.
    fn key_inventory(&self, path: &str) -> anyhow::Result<Vec<KeyRow>>;

    /// Extract the document body text with byte-offset spans back into the
    /// source parts. The default implementation dispatches on the handler's
    /// format name, keeping the per-format scanners in `crate::extract`.
    fn extract_text(&self, path: &str) -> anyhow::Result<crate::extract::ExtractedText> {
        crate::extract::extract(self.name(), path)
    }

    /// Scrub `doc` into `out` under `policy`; returns the diff report and the
    /// path of the JSON report file that was written next to the output.
    fn scrub(
        &self,
        doc: &str,
        out: &str,
        policy: Policy,
        custom: Option<&CustomMap>,
    ) -> anyhow::Result<(Vec<ReportEntry>, String)>;
}
