# QUILL - Post-P2 Fixes (Oct 20, 2026)

## STANDING CONTEXT
- Repo: /Users/davidbalchunas/quill (crate `quill`, lib + bin, Apache-2.0 engine)
- State at handoff: tests green, clippy clean, Cargo.toml version 0.2.0, git clean
- harper-core =2.13.0 embedded; NOTICE.md present and stays
- FIRST COMMAND ALWAYS: `export PATH="$HOME/.cargo/bin:$PATH"` then verify cargo and rustc respond. If the toolchain is missing, stop and report.
- One task = one commit containing its green tests. Run `cargo test` and `cargo clippy -- -D warnings` before every commit. Pipe long outputs through `head -40`.
- When rewriting text in place, exclude text the current pass just inserted (the spaced() self-recursion lesson from commit a34d7547).

## TASK 1 - LICENSE file (commit 1)
- Add the complete Apache License 2.0 text as LICENSE at the repo root, matching the existing `license = "Apache-2.0"` field in Cargo.toml.
- Keep NOTICE.md in place alongside it.
- DoD: LICENSE contains the full Apache-2.0 text (begins "Apache License", ends with the apply-the-license appendix); `cargo test` green.

## TASK 2 - Report schema version (commit 2)
- Add a top-level `schema_version` field (integer 1) to the scrub report JSON output so every report carries it.
- Update any tests that assert report structure to expect "schema_version": 1.
- DoD: a produced report JSON contains "schema_version": 1; full test suite green.

## TASK 3 - quick-xml DOM rewrite for XML scrubbing (commits 3..n)
- Replace flat regex element/attribute rewriting with quick-xml document walking in: src/scrub/keys.rs (element+value scan), src/scrub/odt.rs (meta.xml rewrite paths), src/scrub/scrub.rs (DOCX element removal, rsid attribute and section rewrite, person element removal).
- Preserve existing behavior exactly: same risk taxonomy results, same policy semantics (safe/deep/custom), same report entry shape including schema_version, same terminal table output.
- quick-xml is already a dependency. Keep the FormatHandler trait and its public API unchanged.
- tests/parity.rs is the contract: all four formats keep identical taxonomy, semantics, and report structure.
- Add an adversarial fixture test: nested elements, an attribute value containing '>', a CDATA section, and multiline elements - scrubbed to well-formed output with correct keys reported.
- DoD: full suite green, clippy 0 warnings, adversarial test passes, DOCX round-trip opens without repair (existing docx_content_types test extended if useful).

## TASK 4 - Version bump + tag (final commit)
- Bump Cargo.toml version to 0.3.0 and update any version references in README.md.
- DoD: `cargo build --release` succeeds; final commit tagged v0.3.0.

## FINAL REPORT
- List each commit with its task, the tag on HEAD, and test + clippy summary.
