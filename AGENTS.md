# AGENTS.md: Noyce

Rules for any AI agent (or human) working in this repo. Read this first, every session.

## 1. What this project is

Noyce, the open-source Agentic Development Environment, is an Apache-2.0 desktop app for Windows, macOS and Linux that runs a developer's existing AI coding agents side by side. Claude Code, Codex and Antigravity are supported first-class (history, usage, limits, approvals); OpenCode has a log adapter and launcher, and any other CLI agent runs as a terminal agent. The Electron shell (`apps/desktop`) hosts a React console (`web/app-ui`) over a local Rust daemon (`crates/`) that owns the product logic. The same console is served to phones and browsers over end-to-end encrypted Remote, and the Android app (`mobile/`) wraps it. The website is `web/app` (noyce.dev).

See `docs/PRODUCT.md` for the product brief and `docs/README.md` for the public docs. The maintainer keeps the full specification, ADRs and session records in an untracked `localdocs/` tree. If you have it, read the relevant `localdocs/SPEC.md` section before a feature and update it in the same change when scope or architecture moves. Without it, describe the change in the pull request and update the tracked docs it touches.

## 2. Non-negotiable product invariants

1. **Protect conversation history.** Noyce-owned chat history is stored locally for session continuity and model switches. Preserve agent-owned history. Do not add chat content to account sync. Do not persist unrelated file contents or tool output; activity summaries go through `core::redact` *before* persistence.
2. **Change agent config only on request.** Only `noyce integrate <agent>` (or the equivalent action in the app) may modify an agent's own settings, and it must back up first and support `--remove`. Per-launch options such as MCP servers, project trust and the Claude token are passed to the agent Noyce starts, never written to the agent's config.
3. **Fail open.** Hooks and integrations must never block an agent when Noyce is down, slow or erroring. The hook gives the daemon 50 ms to accept a connection and 500 ms to answer an approval; past that it prints nothing and exits 0, so the agent shows its own prompt.
4. **No telemetry.** No analytics, no phone-home. The only automatic network traffic is the update-manifest GET (off with `NOYCE_AUTO_UPDATE=0` or in Settings). Everything else is opt-in: sign-in, account sync, Remote relay, notifications, exact limits, price refresh, forge and bot integrations, and a problem report the user sends from Settings. `noyce doctor --network` lists every address and whether this install uses it; keep it in step with any new connection.
5. **Loopback only.** The daemon binds to `127.0.0.1` and requires the bearer token plus Host/Origin validation.
6. **Every number carries its trust level in the data** (`exact | estimated | api | unknown`). Never present an estimate as exact. The UI does not show confidence badges (EXACT, ESTIMATED, API, UNKNOWN or abbreviations); uncertainty is said in plain words next to the number when it matters ("~$1.20", "about", "may be out of date", "not reported"), and a missing reading is never shown as zero.
7. **Never escalate agent permissions.** Auto-resume, guardrails, unattended runs and project trust must never pass `--dangerously-skip-permissions`, `--dangerously-bypass-approvals-and-sandbox`, `--yolo` or similar flags on their own. Project trust uses each agent's own scoped options (accept edits, workspace-write sandbox, allowed tools) by default, and supports an explicit user-confirmed `SkipAll` (`--yolo`) tier per repository after an upfront warning; auto-resume and guardrails never escalate to `SkipAll`.
8. **Keep business logic in Rust.** Parsing, pricing, quota math, rules and routing live in Rust, never in TypeScript. Noyce is open source under Apache-2.0: no string obfuscation, license checks or packers. Packaged builds still disable Electron DevTools.
9. **No emojis anywhere.** Never use emojis in CLI output, UI components, tray labels, notifications, documentation, commit messages, or comments. Use clean typography, geometric SVG icons, or plain-text status words (`[WAIT]`, `[RUN]`).
10. **One product description, word for word.** The product is "Noyce, the open-source Agentic Development Environment". Use exactly that sentence for every package, store listing, installer, CLI `about`, page title or tagline and machine-readable summary; never invent a new tagline, and never add "IDE", "ADE" or "mission control" to the name. Web code reads it from `web/branding.json` (`description`); other files repeat the sentence, and `web/test/product-description.test.mjs` fails when one drifts. To change it, change `branding.json`, run `node scripts/sync-branding.mjs` (`--check` verifies), and update every file the test lists in the same change.

## 3. Repo map

| Path | Contents |
| :--- | :--- |
| `crates/core` | Domain types, pricing, quota, rules, routing, redactor, Remote crypto, worktree recipe parser. **Pure: no I/O, no async.** |
| `crates/adapters` | One module per agent log format (Claude Code, Codex, Antigravity, OpenCode, generic CLI). `parse(bytes) -> Vec<RawEvent>`, pure and deterministic. |
| `crates/ingest` | Watcher, reconciler, tailer, checkpoints, live ingest. |
| `crates/store` | SQLite schema, migrations, queries, rollups. |
| `crates/platform` | OS-specific code: paths, process scan, listening ports, WSL discovery, secret store, editors, keep-awake, autostart. All `cfg(target_os)` code lives here. |
| `crates/pty` | Agent launch and the independent session host (`noyce pty-host`): PTY, protocol hosts for Codex and Antigravity, MCP server and project-trust launch options, WSL launch, worktree dev ports. |
| `crates/daemon` | axum HTTP/WS API (including the hook and approval endpoints), orchestration, Remote, worktrees, git, PR review, workers, automations and bots, MCP, plugins, updates. Embeds the built console (`app-ui.js`). Heavy list and usage reads use pooled read-only SQLite connections (`reads.rs`) so they do not queue behind the shared writer. |
| `crates/cli` | The `noyce` binary and the `noyce-hook` launcher. Thin: parse args, call into the other crates. |
| `crates/tray` | Tray status text, notifications and window focus helpers. |
| `apps/desktop` | Electron shell: window, tray, browser pane, updater, installers (`installer/windows/noyce.iss`, macOS disk image, Linux deb/rpm through Electron Forge). |
| `web/app-ui` | The React console shared by the desktop app, the local daemon, phones and browsers. |
| `web/app` | The Next.js site (noyce.dev): landing, downloads, docs, account and the hosted Remote console. |
| `web/e2e`, `web/test`, `web/web-e2e` | Playwright console tests against a real daemon binary, Node unit tests, public-site browser tests. |
| `mobile/` | Capacitor wrapper that builds the Android APK. |
| `workers/remote-relay` | The encrypted-relay worker (frames are opaque to it). |
| `supabase/` | SQL migrations for accounts, devices, push and usage backup. |
| `npm/` | npm launcher (`@noycedev/cli`) and per-platform binary packages. |
| `pkg/` | Homebrew, Scoop, winget and AUR manifest drafts. |
| `examples/plugins` | Sample plugins. |
| `fixtures/` | Anonymized real agent logs, organized as `fixtures/<agent>/<version-or-date>/`. |
| `scripts/` | Build, check, release and smoke scripts. |
| `docs/` | Tracked public documentation. |
| `localdocs/` | Maintainer-local, untracked: `SPEC.md`, `adr/`, `sessions/`, audits, plans. |

**Dependency direction** (enforced in review): `core` <- `adapters`, `store`, `platform` <- `ingest`, `pty` <- `daemon` <- `cli`, `tray`. `core` depends on no internal crate. No cycles.

The built console lives in the repo as `crates/daemon/src/app-ui.js`. After changing anything under `web/app-ui`, run `node scripts/build-local-console.mjs` and commit the result; `node scripts/build-local-console.mjs --check` (also run by `npm run build` in `web/`) fails when it is stale.

## 4. Commands

```sh
cargo fmt --all                                            # format
cargo clippy --workspace --all-targets -- -D warnings      # lint (CI gate)
cargo test --workspace                                     # tests (CI gate)
cargo deny check                                           # licenses/advisories (CI runs advisories, bans, sources)
cargo run -p noyce -- <subcommand>                         # run the CLI

node scripts/build-local-console.mjs                       # rebuild the embedded console (needs web/ npm ci)
node scripts/sync-branding.mjs [--check]                   # propagate web/branding.json

cd web && npm ci && npm run lint && npm run typecheck && npm test   # site and console unit tests
cd web && npm run test:e2e                                 # console e2e; set NOYCE_BINARY to a built noyce
cd apps/desktop && npm ci && npm run lint && npm run typecheck && npm test
```

To run the full gate on Windows, use `scripts/check-local.ps1` (`-SkipE2E`, `-E2EGrep <pattern>`, `-Quick`, `-RustPackages a,b`, `-E2ESpecs e2e/x.spec.ts`; console e2e runs only with `NOYCE_LOCAL_E2E=1`). For Rust alone, use the `rust-quality-gate` skill (`.agents/skills/rust-quality-gate/scripts/check.ps1` or `check.sh`).

CI (`.github/workflows/ci.yml`) runs on pushes to `main` and on pull requests: rustfmt, clippy and tests on Linux, Windows and macOS, the embedded-update-key check, MSRV, cargo-deny, handoff evals (report only), web lint, typecheck, tests and site checks, console e2e on Linux and Windows, desktop tests, the npm shim on three OSes, and (with `package=true`) native archives, desktop packages and packaged smoke tests. The npm workflows are manual.

## 5. Rust standards

- **Edition 2024**, MSRV is set in the root `Cargo.toml` (`rust-version`). Lints are configured once in `[workspace.lints]`, and every crate has `[lints] workspace = true`.
- **Errors:** library crates use `thiserror` enums, one `Error` per crate. `anyhow` is allowed **only** in `crates/cli` and in tests. Never `unwrap()`/`expect()` in non-test code (clippy denies it). Add context when converting errors.
- **No panics on bad input.** Adapters must tolerate malformed, truncated, unknown-field and unknown-type lines: skip them, count them, move on. One bad line must never kill ingestion.
- **`unsafe`** is denied workspace-wide. It's allowed only in `crates/platform`, under a module-level `#[allow(unsafe_code)]`, with a `// SAFETY:` comment on every block.
- **Async:** tokio only, and only in `ingest`, `pty`, `daemon`, `tray` and `cli`. `core`, `adapters`, `store` and `platform` stay sync. Run blocking SQLite work via `spawn_blocking` or a dedicated thread.
- **Logging:** `tracing`. Never log content fields or tokens. Levels: `error` = needs user action, `warn` = degraded, `info` = lifecycle, `debug`/`trace` = dev.
- **Dependencies:** prefer well-maintained crates with permissive licenses (allow-list in `deny.toml`). Add them to `[workspace.dependencies]` first, then reference with `{ workspace = true }`. Justify each new dependency in the PR description.
- **Public API:** every `pub` item in library crates gets a doc comment. Keep things `pub(crate)` unless another crate needs them.
- **Paths:** never hardcode `/` or `\`. Use `Path`/`PathBuf` and resolve home and app dirs through `platform::paths`. Respect env overrides (`NOYCE_HOME`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`).
- **Time:** store UTC with `chrono`. Convert to local time only in the UI.

## 6. Testing standards

- **Adapters:** golden tests against `fixtures/`. Parse the fixture and compare with a checked-in snapshot (`insta`). Every bug report about parsing becomes a new fixture first.
- **Fixtures must be anonymized** with `.agents/skills/add-agent-adapter/scripts/anonymize-fixture.mjs`. Never commit raw personal logs.
- **Ingest:** tests for truncation, rotation, partial lines, crash between read and commit (no double counting), and duplicate lines across resumed sessions.
- **Store:** migration tests start from an empty DB and from every previous schema version.
- **Platform code:** unit-test the pure parts; mark OS-only tests with `#[cfg(target_os = "...")]`. CI runs on all three OSes.
- Tests must not touch the real `~/.claude`, `~/.codex` etc. Use temp dirs (`tempfile`) and env overrides.

## 7. Cross-platform rules

- Every feature is designed for **Windows, macOS and Linux**. If a platform can't support it, implement a documented fallback and say so in `docs/PLATFORMS.md` rather than skipping it silently.
- Windows file reads use share mode `READ | WRITE | DELETE`. Never hold agent log files open while idle.
- Line endings: the repo is LF (`.gitattributes`). Parsers must accept both `\n` and `\r\n`.
- Before merging platform-touching code, run the `cross-platform-review` skill.

## Task continuity

When Wahaj authorizes a product phase, keep working until that phase is complete and reviewable. Do not end a turn for routine progress or decisions that can be resolved from the spec and repo. Report only a concrete blocker requiring Wahaj, or the finished phase with its PR and verification.

Maintain an up-to-date ignored session record under `localdocs/sessions/` throughout the task. Keep `localdocs/sessions/CONTINUE.md` pointed at the active record with a paste-ready continuation prompt, current branch/base, preserved pre-existing changes, completed edits, verification evidence, running checks, remaining work and blockers. Update both after meaningful phases and before handing off or stopping, including when a usage limit approaches. Continuation agents must inspect actual Git/runtime/test state before relying on recorded claims; never include credentials in handoff material.

## 8. Workflow

- **Conventional Commits:** `feat(adapters): …`, `fix(ingest): …`, `docs(product): …`, `chore(ci): …`. Scope = crate or area. Sign off with `git commit -s` (see `docs/CONTRIBUTING.md`).
- **Branch & PR workflow:** Never commit directly to `main`. Create a focused feature branch (`feat/...`, `fix/...`, `docs/...`), keep each commit small and atomic, verify locally (section 4), and merge to `main` via a GitHub Pull Request (`gh pr create` + `gh pr merge`).
- **Session records (`localdocs/sessions/`, maintainer-local, git-ignored):** Create a separate dated Markdown file in every phase/PR with goals, outcomes, problems encountered, root-cause fixes, decisions and verification. Add it to `localdocs/sessions/README.md`.
- Keep each change small and focused.
- New agent support → the `add-agent-adapter` skill. Releases → the `cut-release` skill.
- **Releases:** versions move in lockstep (`bump-version.mjs`). The Windows setup (`Noyce-Setup.exe`, Inno Setup), the Android APK and the update manifest are built locally; macOS (`.dmg`, `.zip`), Linux and npm packages come from CI. Follow the `cut-release` skill and `docs/release-signing.md`; release builds embed the update public key.
- **Release setup (where everything is):** before any release build, read the maintainer-local `localdocs/release-local.md`. It lists where the update public key, the Android keystore and signing properties, `google-services.json` and the reference APK live, plus the JDK, Android SDK, Inno Setup and release cargo target paths, the signed-in `gh`/Vercel/Fly accounts, the local build drivers and the pre-release and stable steps. It holds paths only: never print, copy or commit a key, password or properties file, and never copy that file into the repository. The `cut-release` skill has the tracked procedure.
- **Release scope (owner terminology):** A **full release** means the complete stable release: merge reviewed changes through green CI, synchronize versions and changelog, build and verify Windows/Android plus all supported macOS/Linux/CLI artifacts, sign the update manifest with the existing release key, publish the stable GitHub release and checksums, update production website/downloads and automatic updates, and prepare/publish the npm packages. If the owner reserves npm publishing, prepare the verified packages and exact commands for them and do not publish npm. A **prerelease** defaults to only the Windows setup and consistently signed Android APK plus checksums on a GitHub prerelease; do not mark it latest or change stable automatic updates, the production website or npm. Explicit owner scope overrides either default. Planning a release or naming its version does not authorize building/publishing when the owner says to wait.
- **Immediate cleanup:** Keep build caches and staging on `D:\noyce-build` on this machine, not in the checkout. At each completed phase, remove task-owned temporary profiles, extracted artifacts, staging and obsolete ignored archives as soon as their outputs are verified and preserved and no remaining step needs them. Finish cleanup before reporting the phase/release complete, not in a later task. At release completion, also remove disposable task build outputs/caches after confirming no active process or other task uses them. Keep the requested Desktop deliverables, published assets, checksums/evidence, and packages needed for the owner's pending npm commands. Never remove signing keys, external secrets/config, chat history, source/Git data, private roadmaps/session records or another task's files. Check resolved paths before deletion; if automatic approval blocks cleanup, report the exact remaining paths and give the owner a scoped PowerShell command rather than silently relocating the files.
- **Installed engineering skills (`.agents/skills/`):**
  - `ponytail` (`ponytail`, `ponytail-review`, `ponytail-audit`, `ponytail-debt`, `ponytail-gain`): minimalist filter ladder: write the smallest code that works, reuse stdlib/existing crates, avoid speculative abstractions.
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
- Don't add features that aren't in `docs/PRODUCT.md` or an accepted issue. Propose them first (in `localdocs/SPEC.md` with an ADR if architectural, when you have it).
- Don't rewrite or delete existing comments and docs that are unrelated to your change.
