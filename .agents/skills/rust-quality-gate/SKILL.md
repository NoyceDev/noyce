---
name: rust-quality-gate
description: >-
  Run the full Noyce Rust quality gate (rustfmt, clippy with -D warnings,
  unit/golden tests, cargo-deny, and architectural dependency-direction checks)
  before committing or opening a PR. Activate whenever finishing a Rust code
  change or validating workspace health.
---

# Rust Quality Gate

Use this skill before committing any Rust change to ensure the workspace passes every CI gate and obeys `AGENTS.md`.

## Steps

1. **Run the automated gate script:**
   - On Windows (PowerShell): [`scripts/check.ps1`](./scripts/check.ps1)
   - On macOS / Linux (POSIX sh): [`scripts/check.sh`](./scripts/check.sh)

2. **Verify architectural dependency rules (`AGENTS.md` §3):**
   - `noyce-core` has **zero** internal crate dependencies and **zero** async/I/O crates (`tokio`, `rusqlite`, `notify`, `axum`).
   - `unsafe` blocks exist **only** in `crates/platform` and every block has a preceding `// SAFETY:` comment.
   - No `.unwrap()` or `.expect()` in non-test code.

3. **Verify privacy invariants (`AGENTS.md` §2):**
   - Confirm no prompt text, code, file contents, or raw tool outputs are stored in SQLite structs or emitted in `tracing` macros.
   - Confirm any activity summary string flows through `noyce_core::redact` before persistence.

4. **Verify documentation sync:**
   - If scope, data schema, CLI flags or deliverables changed, update the affected tracked docs (`docs/PRODUCT.md`, `docs/PLATFORMS.md`, the site's `web/app/docs` pages) and, when you have the maintainer's `localdocs/SPEC.md`, that too, in the same commit.
