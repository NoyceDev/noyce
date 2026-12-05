# ADR: Worktree Setup Recipe

- Status: Accepted
- Date: 2026-12-02
- The worktrees folder is `~/.noyce/worktrees` on a fresh install.

## Context

When Noyce isolates an agent session in a new Git worktree, the fresh checkout lacks git-ignored local files (such as `.env` or `.env.local`), installed dependencies, and the developer's preferred starting panes. Users had to copy files and run bootstrap commands manually on every worktree.

At the same time, repository-supplied setup commands are untrusted input from the checkout. Running them silently on worktree creation would create a code-execution vector when opening unfamiliar repositories.

## Decision

1. **Recipe formats (pure Rust in `crates/core`)**
   - `.noyce/worktree.yaml`: structured recipe with three optional list fields:
     - `copy`: relative file or directory paths to copy from the main checkout into the worktree.
     - `setup`: shell commands to execute in the worktree root.
     - `tabs`: default UI tabs/panes to open (`terminal`, `files`, `changes`, `overview`, or `file:<relative-path>`).
   - `.worktreeinclude`: newline-delimited list of relative paths to copy (comments starting with `#` and blank lines ignored). When both files exist, `.worktreeinclude` entries are merged into `copy` without duplicates.
   - Parsing uses a small, zero-dependency, deterministic parser in `crates/core/src/worktree_recipe.rs` so no new external YAML crate is required and parsing remains pure and synchronous.

2. **Path confinement and no-overwrite safety**
   - Every `copy` path is validated in `core` before I/O: must be relative, non-empty, contain no `..` components, no drive prefixes, and must not target `.git`.
   - At copy time in `crates/daemon/src/worktree_recipe.rs`, source and destination paths are canonicalized/checked against their respective roots to prevent symlink escapes outside the repository or worktree.
   - If a destination file already exists in the worktree and `overwrite` is not explicitly approved, Noyce refuses to overwrite it and reports a structured failure explaining what exists, why it was skipped, and how to recover.

3. **Hash-bound consent gate**
   - `core::worktree_recipe::consent_hash(&recipe)` computes a deterministic SHA-256 hex digest over the canonical recipe representation.
   - Recipes with no `setup` commands (copy-only or tabs-only) may run immediately without blocking on command consent.
   - Recipes with `setup` commands require user consent the first time a repository is seen and whenever `consent_hash` changes.
   - Choices:
     - **Allow once**: runs setup for this worktree session without persisting repo-wide approval.
     - **Always for this repo**: persists `(canonical_repo_path -> consent_hash)` in `<worktrees folder>/recipe-consent.json` and runs setup.
     - **Skip**: marks setup as skipped for this worktree; default tabs may still be opened.

4. **Progress, error reporting, and retry**
   - Setup state is persisted alongside the worktree record (`<worktrees folder>/setup/<session_id>.json`) and exposed via:
     - `GET /api/v1/sessions/{id}/worktree/setup`
     - `POST /api/v1/sessions/{id}/worktree/setup/consent` (`{ decision: "allow_once" | "always" | "skip", overwrite?: boolean }`)
     - `POST /api/v1/sessions/{id}/worktree/setup/retry` (`{ overwrite?: boolean }`)
     - Matching Remote commands (`worktree_setup_status`, `worktree_setup_consent`, `worktree_setup_retry`).
   - Every failure carries `what`, `why`, and `recovery` in plain English so the UI can show actionable guidance and a **Retry** button.

## Consequences

- Worktrees become ready to work in with one click (or automatically after a repo is trusted).
- Untrusted repo scripts can never execute without explicit review of the exact commands and files, and any modification to the recipe invalidates prior consent.
- All parsing, path validation, and hashing logic stays pure in `crates/core` with fast unit tests, while filesystem and command execution stay isolated in `crates/daemon`.

## Execution, recovery, and safety decisions (review follow-up)

- **Non-blocking.** Consent and retry requests return immediately with phase `running`; setup continues in the daemon and the UI polls the persisted state. Consent and retry are rejected (state returned unchanged) while a run is active, so a desktop and a phone cannot double-run. Only a session in `awaiting_consent` accepts a decision.
- **Agent start policy.** The agent launches without waiting for setup. This keeps launch fast and avoids a hung session when a command stalls. The chat shows a banner while setup runs ("The agent may start before this finishes") and a failure banner with what/why/recovery otherwise.
- **Resume.** Retry keeps steps that already completed (same recipe hash) and resumes at the failed step, so a copied `.env` is never an obstacle to rerunning `npm ci`. "Retry and overwrite" replaces existing files for the remaining copy steps.
- **Interrupted runs.** A persisted `running` state with no live task (app closed) is reported as `failed` with a Retry hint.
- **Retry consent.** Commands rerun without a prompt only when the user already decided on the identical recipe and it ran (failed or completed). A skipped recipe asks again.
- **Destination safety.** Copy refuses any symlink between the worktree root and the destination (the worktree is repo content), and creates new files with `create_new`.
- **Status is read-only.** Setup is initialized only when the worktree is created; opening an older worktree never runs a recipe. State is written atomically (temp file then rename).
- **Hash.** The consent hash length-prefixes every field (a newline inside a command cannot collide with two commands). It covers exact text, so even a whitespace-only edit asks for consent again.
