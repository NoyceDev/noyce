# AGENTS.md — Noyce

Rules for any AI agent (or human) working in this repo. Read this first, every session.

## 1. What this project is

Noyce, the open-source Agentic Development Environment (formerly Gnomcode), is a free (Apache-2.0), local-first runtime and orchestrator for AI coding agents on Windows, macOS and Linux. It launches supported official CLIs, stores redacted local history for continuity, compiles model handoffs and offers paired encrypted Remote alongside usage/quota reporting. 1.0 supports exactly Claude Code, Codex and Antigravity; control capabilities vary. The Rust daemon owns product logic. See `docs/PRODUCT.md` for the product brief, and tracked `docs/` for public documentation. Detailed design notes, ADRs and the launch checklist live in the maintainers' local `localdocs/` tree, which is not part of the public repository.

**Single source of truth: `localdocs/SPEC.md` (maintainer-local; `localdocs/` is git-ignored and not in the public repo).** Before working on a feature, read the relevant SPEC section. If your change alters scope, architecture, the roadmap or deliverables, update SPEC.md **in the same change**. Never let code and SPEC drift apart. Public documentation lives in tracked `docs/`.

Architectural decisions (ADRs) and the full specification are kept in the maintainers' local `localdocs/` tree, which is not part of the public repository.

## 2. Non-negotiable product invariants

1. **Protect conversation history.** Noyce-owned chat history is permitted locally for session continuity and model switches. Preserve agent-owned history. Do not add chat content to the existing unencrypted cloud sync. Do not persist unrelated file contents or tool output; activity summaries go through `core::redact` *before* persistence. Design retention, deletion and access controls in SPEC before implementing chat storage.
2. **Read-only by default.** Only `noyce integrate <agent>` may modify agent config, and it must back up first and support `--remove`.
3. **Fail open.** Hooks and integrations must never block an agent when Noyce is down, slow or erroring (hook IPC timeout: 50 ms).
4. **No telemetry.** No analytics, no phone-home. The only network traffic allowed is the opt-out update-manifest GET, the opt-in pricing refresh, opt-in vendor APIs, and the existing opt-in metadata cloud sync.
5. **Loopback only.** Servers bind to `127.0.0.1` and require the bearer token plus Host/Origin validation.
6. **Every number declares its trust level** (`exact | estimated | api | unknown`). Never present an estimate as exact.
7. **Never escalate agent permissions.** Auto-resume and guardrails must never pass `--dangerously-skip-permissions`, `--yolo` or similar flags.
8. **Keep business logic in Rust.** Parsing, pricing, quota math, rules and routing live in Rust, never in TypeScript. Noyce is open source under Apache-2.0: no string obfuscation, license checks or packers. Release builds still disable sourcemaps and Electron DevTools.
9. **No emojis anywhere.** Never use emojis in CLI output, UI components, tray labels, notifications, documentation, commit messages, or comments. Use clean typography, geometric SVG icons, or plain-text badges (`[WAIT]`, `[RUN]`, `EXACT`, `EST`).
10. **One product description, word for word.** The product is "Noyce, the open-source Agentic Development Environment". Use exactly that sentence for every package, store listing, installer, CLI `about`, page title or tagline and machine-readable summary; never invent a new tagline, and never write "Noyce IDE", "Noyce ADE" or "mission control". The site and the README add "formerly Gnomcode". Web code reads both from `web/branding.json` (`description`, `formerName`); other files repeat the sentence, and `web/test/product-description.test.mjs` fails when one drifts. To change the description, change `branding.json`, run `node scripts/sync-branding.mjs`, and update every file the test lists in the same change.

## 3. Repo map

| Path | Contents |
| :--- | :--- |
| `crates/core` | Domain types, pricing, quota, rules, redactor. **Pure: no I/O, no async.** |
| `crates/adapters` | One module per agent. `parse(bytes) -> Vec<RawEvent>`, pure and deterministic. |
| `crates/ingest` | Watcher, reconciler, tailer, checkpoints. |
| `crates/store` | SQLite schema, migrations, queries, rollups. |
| `crates/platform` | OS-specific code: paths, process scan, focus, autostart. All `cfg(target_os)` code lives here. |
| `crates/daemon` | axum HTTP/WS API, IPC server, orchestration. |
| `crates/cli` | The `noyce` binary. Thin: parse args, call into the other crates. |
| `apps/desktop` | Electron shell and tray. |
| `web/` | React dashboard (M2). |
| `npm/` | npm shim and per-platform binary packages. |
| `fixtures/` | Anonymized real agent logs, organized as `fixtures/<agent>/<version-or-date>/`. |
| `docs/` | Tracked public documentation (platform matrix, signing, threat model). |
| `localdocs/` | Maintainer-local, git-ignored: `SPEC.md`, `adr/`, `sessions/`, audits, plans. |

**Dependency direction** (enforced in review): `core` ← `adapters`, `store`, `platform` ← `ingest` ← `daemon` ← `cli`. `core` depends on no internal crate. No cycles.

## 4. Commands

```sh
cargo fmt --all                                            # format
cargo clippy --workspace --all-targets -- -D warnings      # lint (CI gate)
cargo test --workspace                                     # tests (CI gate)
cargo deny check                                           # licenses/advisories (CI gate)
cargo run -p noyce -- <subcommand>                      # run the CLI
```

To run the full local gate, use the `rust-quality-gate` skill (`.agents/skills/rust-quality-gate/`).

## 5. Rust standards

- **Edition 2024**, MSRV is set in the root `Cargo.toml` (`rust-version`). Lints are configured once in `[workspace.lints]`, and every crate has `[lints] workspace = true`.
- **Errors:** library crates use `thiserror` enums, one `Error` per crate. `anyhow` is allowed **only** in `crates/cli` and in tests. Never `unwrap()`/`expect()` in non-test code (clippy denies it). Add context when converting errors.
- **No panics on bad input.** Adapters must tolerate malformed, truncated, unknown-field and unknown-type lines: skip them, count them, move on. One bad line must never kill ingestion.
- **`unsafe`** is denied workspace-wide. It's allowed only in `crates/platform`, under a module-level `#[allow(unsafe_code)]`, with a `// SAFETY:` comment on every block.
- **Async:** tokio only, and only in `ingest`, `daemon` and `cli`. `core`, `adapters` and `store` stay sync. Run blocking SQLite work via `spawn_blocking` or a dedicated thread.
- **Logging:** `tracing`. Never log content fields or tokens. Levels: `error` = needs user action, `warn` = degraded, `info` = lifecycle, `debug`/`trace` = dev.
- **Dependencies:** prefer well-maintained crates with permissive licenses (allow-list in `deny.toml`). Add them to `[workspace.dependencies]` first, then reference with `{ workspace = true }`. Justify each new dependency in the PR description.
- **Public API:** every `pub` item in library crates gets a doc comment. Keep things `pub(crate)` unless another crate needs them.
- **Paths:** never hardcode `/` or `\`. Use `Path`/`PathBuf` and resolve home and app dirs through `platform::paths`. Respect env overrides (`NOYCE_HOME`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`).
- **Time:** store UTC (`time` or `chrono`, one only, chosen in M1). Convert to local time only in the UI.

## 6. Testing standards

- **Adapters:** golden tests against `fixtures/`. Parse the fixture and compare with a checked-in snapshot (`insta`). Every bug report about parsing becomes a new fixture first.
- **Fixtures must be anonymized** with `.agents/skills/add-agent-adapter/scripts/anonymize-fixture.mjs`. Never commit raw personal logs.
- **Ingest:** tests for truncation, rotation, partial lines, crash between read and commit (no double counting), and duplicate lines across resumed sessions.
- **Store:** migration tests start from an empty DB and from every previous schema version.
- **Platform code:** unit-test the pure parts; mark OS-only tests with `#[cfg(target_os = "...")]`. CI runs on all three OSes.
- Tests must not touch the real `~/.claude`, `~/.codex` etc. Use temp dirs (`tempfile`) and env overrides.

## 7. Cross-platform rules

- Every feature is designed for **Windows, macOS and Linux**. If a platform can't support it, implement a documented fallback (SPEC §3.12–3.13) rather than skipping it silently.
- Windows file reads use share mode `READ | WRITE | DELETE`. Never hold agent log files open while idle.
- Line endings: the repo is LF (`.gitattributes`). Parsers must accept both `\n` and `\r\n`.
- Before merging platform-touching code, run the `cross-platform-review` skill.

## Task continuity

When Wahaj authorizes a product phase, keep working until that phase is complete and reviewable. Do not end a turn for routine progress or decisions that can be resolved from the spec and repo. Report only a concrete blocker requiring Wahaj, or the finished phase with its PR and verification.

Maintain an up-to-date ignored session record under `localdocs/sessions/` throughout the task. Keep `localdocs/sessions/CONTINUE.md` pointed at the active record with a paste-ready continuation prompt, current branch/base, preserved pre-existing changes, completed edits, verification evidence, running checks, remaining work and blockers. Update both after meaningful phases and before handing off or stopping, including when a usage limit approaches. Continuation agents must inspect actual Git/runtime/test state before relying on recorded claims; never include credentials in handoff material.

## 8. Workflow

- **Conventional Commits:** `feat(adapters): …`, `fix(ingest): …`, `docs(spec): …`, `chore(ci): …`. Scope = crate or area.
- **Branch & PR workflow:** Never commit directly to `main`. Create a focused feature branch (`feat/...`, `fix/...`, `docs/...`), keep each commit small and atomic, verify locally with `.agents/skills/rust-quality-gate/scripts/check.ps1` (`check.sh` on Unix), and merge to `main` via a GitHub Pull Request (`gh pr create` + `gh pr merge`).
- **Session records (`localdocs/sessions/`, maintainer-local, git-ignored):** Create a separate dated Markdown file in every phase/PR with goals, outcomes, problems encountered, root-cause fixes, decisions and verification. Add it to `localdocs/sessions/README.md`.
- Keep each change small and focused. When a roadmap item finishes, update its status in `localdocs/SPEC.md` §5.
- New agent support → the `add-agent-adapter` skill. Releases → the `cut-release` skill.
- **Deferred launch packaging:** Until Wahaj says otherwise, release builds only produce the **Android APK** and **Windows desktop setup** (skip macOS/Linux/other platform packages to save time), incrementing the `1.x.x` patch version.
- **Installed engineering skills (`.agents/skills/`):**
  - `ponytail` (`ponytail`, `ponytail-review`, `ponytail-audit`, `ponytail-debt`, `ponytail-gain`): minimalist filter ladder — write the smallest code that works, reuse stdlib/existing crates, avoid speculative abstractions.
  - `test-driven-development`, `systematic-debugging`, `verification-before-completion` (`obra/superpowers`): strict red-green-refactor TDD, root-cause debugging, and evidence-backed completion checks.
  - `rust-best-practices`, `supabase-postgres-best-practices`: domain guides for idiomatic Rust and Supabase RLS/schema design.
  - `caveman` (`juliusbrussee/caveman`) and `ponytail`: required for all agent work to keep token usage low. caveman governs chat and reports (terse, payload verbatim; never applies to code, docs, commits or PRs); ponytail governs code size.
  - `apple-design` (`dickwu/apple-design-skill`): UI/UX review against Apple's Human Interface Guidelines plus a craft lens; `impeccable`: frontend design and polish. Use both for every console, tray, web console and PWA UI change.
  - `rust-quality-gate`, `add-agent-adapter`, `cross-platform-review`, `cut-release`: Noyce-specific runbooks.
- **SEO and AI-search plugins (`.claude/settings.json`, `.mcp.json`):** use these for any change to the website in `web/app` (pages, metadata, sitemap, robots, llms.txt, structured data).
  - Plugins, each pinned to a reviewed commit: `claude-seo` (AgriciDaniel/claude-seo; `/seo audit`, technical, schema, content and GEO checks), `geo-optimizer` (Auriti-Labs/geo-optimizer-skill; `geo audit --no-plugins` scores AI-search readiness 0-100), `openseo` (duckduckdeploy/openseo; keyword, rank and audit tools over MCP).
  - Install once per clone after trusting the folder: `claude plugin install claude-seo@agricidaniel-claude-seo --scope project` (same for `geo-optimizer@geoready` and `openseo@openseo`).
  - `openseo` needs `OPENSEO_API_KEY` in your environment. The `search-console` MCP server (`mcp-search-console`, read-only) needs `GSC_OAUTH_CLIENT_SECRETS_FILE` or `GSC_CREDENTIALS_PATH` pointing at a Google credentials file outside the repo. Never commit keys or credential files.
  - Audit tools refuse `localhost`; audit the deployed site (noyce.dev or a Vercel preview URL).
- Don't add features that aren't in SPEC. Propose them in SPEC (and an ADR if architectural) first.
- Don't rewrite or delete existing comments and docs that are unrelated to your change.
