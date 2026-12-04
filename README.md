# Gnomcode ADE

**The open-source Agentic Development Environment.**

Gnomcode ADE is an open-source, local-first Agentic Development Environment for [Claude Code](https://claude.com/product/claude-code), [Codex](https://openai.com/codex/), [Antigravity](https://antigravity.google/), and generic CLIs. Run agents in parallel across isolated Git worktrees, edit in Monaco, review diffs, open pull requests and run the review loop on GitHub, GitLab and Bitbucket, orchestrate DAG workers, test web/mobile/desktop surfaces, and approve from your phone over an end-to-end encrypted connection. It runs on your own computer, needs no account to start, and has no telemetry.

<p align="center">
  <a href="https://gnomcode.vercel.app">Website</a> &middot;
  <a href="https://gnomcode.vercel.app/downloads">Downloads</a> &middot;
  <a href="https://gnomcode.vercel.app/docs">Documentation</a> &middot;
  <a href="https://github.com/mwahaj36/gnomcode/releases">Releases</a>
</p>

<p align="center">
  <a href="https://github.com/mwahaj36/gnomcode/actions/workflows/ci.yml"><img src="https://github.com/mwahaj36/gnomcode/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/mwahaj36/gnomcode/releases"><img src="https://img.shields.io/github/v/release/mwahaj36/gnomcode" alt="GitHub Release"></a>
  <a href="https://www.npmjs.com/package/gnomcode"><img src="https://img.shields.io/npm/v/gnomcode?label=npm" alt="npm version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
</p>

<p align="center">
  <img src=".github/assets/app-demo.gif" alt="Gnomcode with demo data: the new chat screen, Insights with usage and limits, and chats from different agents in one sidebar" width="780">
</p>

---

## What you can do

- **9x9 Bento Workspace & Monaco IDE.** Dock Overview, Files, Changes, Git, Terminal, and Browser panes in a grid of up to nine rows and nine columns, and save layout presets. Edit in Monaco with diagnostics, jump via Quick Open, and review inline or side-by-side diffs with line comments sent to the agent.
- **Parallel Git Worktrees & Limit Handoffs.** Isolate every agent in its own Git worktree, compare replies side by side, and hand off seamlessly when a usage limit runs out with a compact briefing of goal and changed files.
- **Git, Pull Requests & Review Loop.** Stage, stash, commit, push and open pull requests from the Git pane. Follow checks, apply review fixes, watch CI, and approve, mark ready or convert to draft on GitHub, GitLab and Bitbucket.
- **Tasks, Workers & Scriptable CLI.** Pull GitHub, Linear and Jira tasks, run outside agents as workers from the lead chat, fan out parallel DAG worker plans with quota stops and provenance, and script Gnomcode with `gnomcode worktree`, `session`, `worker`, `schedule`, `target` and `browser`.
- **Multi-Surface QA & Design Mode.** Inspect live UI in embedded Browser or Remote Design Mode, run Playwright presets, drive Android ADB and macOS iOS Simulator, and run window-scoped Desktop QA with emergency stop.
- **Remote Hosts, SSH, Cloud & MCP.** Approve from your phone with push alerts, enroll headless hosts (`gnomcode host`), forward SSH workspace ports, provision cloud worktrees, and connect stdio MCP server, scoped gateway (`integrate --mcp`), and TOML plugins.
- **Automations, Bots & Local Dictation.** Run durable scheduled prompts, enable GitHub/Linear/Slack bot inboxes with write approval and redacted Markdown memory, get Slack notifications for agent events, follow a unified activity feed across worktrees, and dictate locally with press-to-talk (no remote audio transfers).

---

## Install

Download the app for your platform from [Downloads](https://gnomcode.vercel.app/downloads) or the [latest release](https://github.com/mwahaj36/gnomcode/releases/latest); see the [changelog](https://gnomcode.vercel.app/changelog) for what changed. Windows installers are unsigned and macOS apps are unnotarized; Windows automatic updates verify an Ed25519-signed manifest before installing.

### Android

Download the signed APK from [Downloads](https://gnomcode.vercel.app/downloads) or the [latest release](https://github.com/mwahaj36/gnomcode/releases/latest) (Android 8 or later), allow installs from your browser when asked, sign in with the same account as your desktop and approve the new device once there. Each release publishes a SHA-256 checksum for the APK. See [Gnomcode for Android](https://gnomcode.vercel.app/docs/android-app).

### npm (Windows, macOS, Linux)

```sh
npm install -g gnomcode
```

### macOS & Linux

```sh
curl -fsSL https://gnomcode.vercel.app/downloads/install.sh | bash
```

Desktop ZIPs are available for macOS Intel/Apple Silicon and Linux x64, with a Debian/Ubuntu `.deb` installer. On Alpine/musl, use npm or the static musl archive; the shell installer currently targets glibc Linux. The npm package `gnomcode` installs one of seven platform packages (Windows x64 and arm64, macOS x64 and arm64, Linux x64, arm64 and x64 musl). CLI tarball archives (`darwin-aarch64`, `darwin-x86_64`, `linux-x86_64`, `linux-aarch64`, `linux-x86_64-musl`) and `SHA256SUMS` are also published on the [Releases page](https://github.com/mwahaj36/gnomcode/releases) and [Downloads](https://gnomcode.vercel.app/downloads).

### Windows

Download `Gnomcode-Setup.exe` or the `Gnomcode-v<version>-windows-x64.zip` archive from [Releases](https://github.com/mwahaj36/gnomcode/releases) or [Downloads](https://gnomcode.vercel.app/downloads), or run:

```powershell
irm https://gnomcode.vercel.app/downloads/install.ps1 | iex
```

---

## Quick start (under a minute, no account)

1. Install and sign in to at least one official agent CLI yourself (`claude`, `codex`, or `agy`). Gnomcode never stores or replaces your vendor credentials.
2. Open the app:
   ```sh
   gnomcode console
   ```
   This starts the local daemon, which binds to `127.0.0.1` only, and opens the app in your browser. The desktop app opens the same window.
3. Choose a project folder and an agent, finish any initial CLI trust/login prompt in the workspace terminal, and start chatting.
4. Run `gnomcode doctor` to inspect detected CLIs, log roots, and every outbound endpoint the daemon can reach.

---

## CLI reference

| Command | Purpose |
| :--- | :--- |
| `gnomcode console` | Start the local daemon and open the app (`127.0.0.1`) |
| `gnomcode launch <agent> --repo <path>` | Launch `claude-code`, `codex`, or `antigravity` under a managed PTY |
| `gnomcode doctor` | Verify installed CLIs, log directories, and network rules (`--network`) |
| `gnomcode integrate <agent>` | Install optional fail-open hooks (`--remove` to revert cleanly) |
| `gnomcode host` | Enroll or revoke a headless host for E2E-encrypted Remote access |
| `gnomcode status` / `gnomcode report` | Show live sessions, or a usage and quota report |

---

## Supported agents

| Agent | Observe sessions, usage, quota | Launch and resume | Approve prompts remotely | Handoff target |
| :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | Yes | Yes | Yes | Yes |
| **Codex** | Yes | Yes | Opt-in protocol mode | Yes |
| **Antigravity** | Yes | Yes | Opt-in protocol mode | Yes |

What works in practice depends on your installed CLI version, authentication state, and provider entitlements. Log observation is the most complete path; hosted control and model-switch behavior are actively hardened against CLI updates.

## Platforms

| Platform | Distribution | Status |
| :--- | :--- | :--- |
| **Windows x64** | `Gnomcode-Setup.exe`, ZIP, `install.ps1`, npm | Verified locally & in CI (unsigned installer) |
| **Windows ARM64** | CLI ZIP, npm | Static-runtime CLI; native ARM64 packed-install smoke tested |
| **macOS (arm64, x64)** | Desktop ZIP, CLI `.tar.gz`, `install.sh`, npm | Built & smoke-tested in CI; unnotarized (Gatekeeper) |
| **Linux (x64, arm64)** | x64 desktop ZIP/DEB; CLI `.tar.gz`, `install.sh`, npm | Built & smoke-tested in CI; live DE tray/Wayland unverified |
| **Android 8+** | Signed APK (phone companion) | Pairs with the desktop app; distributed outside the Play Store |

Linux x64 musl is also available as a static CLI archive and npm package. npm registry publication is separate from GitHub release publication; check the npm version badge for the published version.

See [docs/PLATFORMS.md](docs/PLATFORMS.md) for the full verification matrix and known platform gaps.

---

## Key capabilities

- **Launch, chat and terminal** — run official CLIs inside a managed PTY with paged, redacted local history, a workspace terminal, and an agent terminal for native prompts.
- **Cross-vendor handoff** — a bounded briefing (objective, changed files, recent activity) lets another agent pick up the task when your quota runs out. No extra LLM call is used to build it.
- **Reasoning, tool steps and screenshots** — shown in every chat for all three agents; only redacted one-line summaries are stored.
- **Compare mode and search** — two agents on one request in separate worktrees; local full-text search across all history.
- **Usage and quota with trust labels** — every token count, API-equivalent cost estimate and quota window declares its trust level. Estimates are never presented as exact.
- **Encrypted Remote** — pair a phone or browser over an end-to-end encrypted relay to follow sessions, send prompts, inspect files and diffs, and answer approvals.
- **Guardrails and auto-routing** — local budget rules, loop detection, scheduled prompts and quota-aware fallback routing. Hard-stop enforcement is Claude-specific and fails open.

---

## Privacy and security invariants

- **Loopback only:** Local HTTP/WS servers bind strictly to `127.0.0.1` and require a bearer token plus `Host`/`Origin` validation.
- **No telemetry:** No analytics and no phone-home. Run `gnomcode doctor --network` to inspect allowed outbound endpoints (opt-out update manifest, opt-in vendor quota/pricing refresh, and opt-in E2E relay).
- **Redacted local history:** Activity summaries pass through `core::redact` before SQLite persistence; agent-owned logs (`~/.claude`, `~/.codex`, `~/.gemini`) are read-only and never modified.
- **Never escalate permissions:** Gnomcode never passes `--dangerously-skip-permissions`, `--yolo`, or equivalent flags.
- **Fail open:** Hooks use a 50 ms IPC timeout and never block an agent CLI if the daemon is stopped or slow.

---

## Architecture

Business logic lives in Rust (`crates/`); TypeScript (`web/` and `apps/desktop/`) handles presentation and shell integration only.

```text
crates/
├── core        Pure domain types, pricing, quota math, routing, redactor (no I/O)
├── adapters    Deterministic parsers for Claude Code, Codex, and Antigravity logs
├── store       SQLite schema, migrations, and rollups
├── platform    OS paths, process scan, window focus, autostart, sleep inhibition
├── pty         Managed PTY host and prompt/limit state detection
├── ingest      Filesystem watcher, reconciler, and checkpoints
├── daemon      axum HTTP/WS API, IPC server, relay client, automation scheduler
└── cli         Thin `gnomcode` binary entrypoint

web/            Next.js website, and the shared app (desktop, browser, website and Android)
apps/desktop/   Electron tray shell
```

Dependency direction: `core` <- `adapters`, `store`, `platform`, `pty` <- `ingest` <- `daemon` <- `cli`.

---

## Contributing and development

Gnomcode is licensed under the [Apache License 2.0](LICENSE). Contributions are welcome — see [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) (DCO sign-off required), [SECURITY.md](SECURITY.md), and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). Additional docs: [docs/PRODUCT.md](docs/PRODUCT.md), [docs/comparison.md](docs/comparison.md), and [AGENTS.md](AGENTS.md).

Run the Rust quality gate locally:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

For the app and desktop shell (`web/` and `apps/desktop/`), run `npm ci` followed by `npm test`.
