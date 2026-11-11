# Quill

Version 0.3.0.

Free, open-source document metadata scrubber. Key-by-key: see exactly what metadata a document carries, then scrub it with a full audit report — original always untouched.

**Four formats, one contract:** DOCX, ODT, RTF, PDF — same risk taxonomy, same policy semantics, same report structure, verified by a cross-format parity test suite.

## Why

Every document you share carries behavioral breadcrumbs: who wrote it, when, how many editing sessions, what software, and increasingly — which AI assistant helped. Quill shows you all of it and scrubs it deterministically.

## Build

```sh
cargo build --release
```

## Usage

```sh
# What parts does this document have?
quill inventory report.docx

# Every metadata key, its value, and its risk class
# (IDENTIFYING / BEHAVIORAL / STRUCTURAL / AI_PROVENANCE)
quill keys report.docx

# Scrub to a NEW file + JSON audit report (the original is never modified)
quill scrub report.docx -o clean.docx --policy safe

# Watch a directory: every new or changed document gets scrubbed automatically
quill watch ~/incoming -o ~/clean --policy safe --interval 2
```

## Policies

| Policy | Identifying | Behavioral | Structural | AI provenance |
|---|---|---|---|---|
| `safe` | `[REDACTED]` | normalized / removed | kept | removed |
| `deep` | removed | removed | kept | removed |
| `custom` | per-key overrides | per-key overrides | kept | per-key overrides |

Custom overrides via `--custom keys.json`:

```json
{
  "creator": "keep",
  "lastModifiedBy": "remove",
  "author": { "replace": "Anonymous" }
}
```

## What gets scrubbed

- **DOCX** — `docProps/core.xml` (creator, lastModifiedBy, timestamps, revision, keywords), `docProps/app.xml` (application, company, app version), custom properties
- **ODT** — `meta.xml` (creator, generator, editing duration/cycles, user-defined keys), `settings.xml` (on deep), `Thumbnails/` (always)
- **RTF** — `\info` group (author, company, keywords, doccomm, creatim), `\*\generator`
- **PDF** — Info dictionary, XMP metadata streams, custom properties

AI-provenance markers (Copilot, LLM, generative-AI indicators) are detected in key names, values and attributes, and reported as `AI_PROVENANCE`.

## Reports

Every scrub writes `<output>.report.json`: one entry per key touched, with the old value, new value, and the action taken. That report is the product.

## License

Apache-2.0
