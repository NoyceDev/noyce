# Noyce

**Noyce, the open-source Agentic Development Environment.** Formerly Gnomcode.

Noyce is local-first and works with [Claude Code](https://claude.com/product/claude-code), [Codex](https://openai.com/codex/), [Antigravity](https://antigravity.google/), and generic CLIs. Run agents in parallel across isolated Git worktrees, edit in Monaco, review diffs, open pull requests and run the review loop on GitHub, GitLab and Bitbucket, orchestrate DAG workers, test web pages and mobile apps, and approve from your phone over an end-to-end encrypted connection. It runs on your own computer, needs no account to start, and has no telemetry.

<p align="center">
  <a href="https://noyce.dev">Website</a> &middot;
  <a href="https://noyce.dev/downloads">Downloads</a> &middot;
  <a href="https://noyce.dev/docs">Documentation</a> &middot;
  <a href="https://github.com/NoyceDev/noyce/releases">Releases</a>
</p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce" alt="GitHub Release"></a>
  <a href="https://www.npmjs.com/package/@noycedev/cli"><img src="https://img.shields.io/npm/v/@noycedev/cli?label=npm" alt="npm version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
</p>

<p align="center">
  <img src=".github/assets/app-demo.gif" alt="Noyce with demo data: the new chat screen, Insights with usage and limits, and chats from different agents in one sidebar" width="780">
</p>

---

## What you can do

- **9x9 Bento Workspace & Monaco IDE.** Dock Overview, Files, Changes, Git, Terminal, and Browser panes in a grid of up to nine rows and nine columns, and save layout presets. Edit in Monaco with diagnostics, jump via Quick Open, and review inline or side-by-side diffs with line comments sent to the agent.
- **Parallel Git Worktrees & Limit Handoffs.** Isolate every agent in its own Git worktree, compare replies side by side, and hand off seamlessly when a usage limit runs out with a compact briefing of goal and changed files.
- **Git, Pull Requests & Review Loop.** Stage, stash, commit, push and open pull requests from the Git pane. Follow checks, apply review fixes, watch CI, and approve, mark ready or convert to draft on GitHub, GitLab and Bitbucket.
- **Tasks, Workers & Scriptable CLI.** Pull GitHub, Linear and Jira tasks, run outside agents as workers from the lead chat, fan out parallel DAG worker plans with quota stops and provenance, and script Noyce with `noyce worktree`, `session`, `worker`, `schedule`, `target` and `browser`.
- **Browser, Annotate & Device QA.** Preview your app in the desktop app's embedded browser and use Annotate to pin notes on a page and send them, with screenshots and the element's code, to the agent in one message, read Android logs and screen layout over ADB, and launch apps in the macOS iOS Simulator.
- **Remote Hosts, SSH & MCP.** Approve from your phone with push alerts, enroll headless hosts (`noyce host`), run agents on machines you reach over SSH (kept running in tmux, with remote worktrees, the Git pane, Files, terminals and pull requests), forward SSH ports, connect stdio MCP server and scoped gateway (`integrate --mcp`), and keep one list of MCP servers that Noyce adds to Claude Code, Codex and Antigravity chats (Settings > MCP servers).
- **Plugins.** Add plugins from a folder, zip file or git address (Settings > Plugins) for colour themes, prompts in the / menu, terminal agent presets and sandboxed panels beside a chat. Noyce shows what each adds and may access before it turns on. Examples are in `examples/plugins`.
- **Automations and Bots.** Run durable scheduled prompts, add bots that take requests from Slack, GitHub and Linear (people you list run right away, or every request waits for your approval with Ask me first; the agent works in its own branch, the bot replies in the thread and can open a draft pull request you merge yourself, follow-ups in the thread continue the same work, and each bot keeps redacted memory), get Slack notifications for agent events, and follow a unified activity feed across worktrees.

---

## Install

Download the app for your platform from [Downloads](https://noyce.dev/downloads) or the [latest release](https://github.com/NoyceDev/noyce/releases/latest); see the [changelog](https://noyce.dev/changelog) for what changed. Windows installers are unsigned and macOS apps are unnotarized; Windows automatic updates verify an Ed25519-signed manifest before installing.

### Android

Download the signed APK from [Downloads](https://noyce.dev/downloads) or the [latest release](https://github.com/NoyceDev/noyce/releases/latest) (Android 8 or later), allow installs from your browser when asked, sign in with the same account as your desktop and approve the new device once there. Each release publishes a SHA-256 checksum for the APK. See [Noyce for Android](https://noyce.dev/docs/android-app).

### npm (Windows, macOS, Linux)

```sh
npm install -g @noycedev/cli
```

### macOS & Linux

```sh
curl -fsSL https://noyce.dev/downloads/install.sh | bash
```

On macOS, open the `.dmg` for your Mac (Apple Silicon or Intel) and drag Noyce to Applications; desktop ZIPs are also available for macOS and Linux x64, with a Debian/Ubuntu `.deb` installer. On Alpine/musl, use npm or the static musl archive; the shell installer currently targets glibc Linux. The npm package `noyce` installs one of seven platform packages (Windows x64 and arm64, macOS x64 and arm64, Linux x64, arm64 and x64 musl). CLI tarball archives (`darwin-aarch64`, `darwin-x86_64`, `linux-x86_64`, `linux-aarch64`, `linux-x86_64-musl`) and `SHA256SUMS` are also published on the [Releases page](https://github.com/NoyceDev/noyce/releases) and [Downloads](https://noyce.dev/downloads).

### Windows

Download `Noyce-Setup.exe` or the `Noyce-v<version>-windows-x64.zip` archive from [Releases](https://github.com/NoyceDev/noyce/releases) or [Downloads](https://noyce.dev/downloads). Setup is a wizard: it shows the license, installs per user in `%LOCALAPPDATA%\Programs\Noyce` by default (no administrator prompt; you can pick another folder), and offers a desktop shortcut, starting Noyce at sign-in and the `noyce` command in PATH. It replaces an earlier Noyce or Gnomcode install and keeps your data in `~/.noyce`. Uninstall from Settings > Apps > Installed apps. For scripted installs, run `Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"`. Or run:

```powershell
irm https://noyce.dev/downloads/install.ps1 | iex
```

---

## Quick start (under a minute, no account)

1. Install and sign in to at least one official agent CLI yourself (`claude`, `codex`, or `agy`). Noyce never stores or replaces your vendor credentials.
2. Open the app:
   ```sh
   noyce console
   ```
   This starts the local daemon, which binds to `127.0.0.1` only, and opens the app in your browser. The desktop app opens the same window.
3. Choose a project folder and an agent, finish any initial CLI trust/login prompt in the workspace terminal, and start chatting.
4. Run `noyce doctor` to inspect detected CLIs, log roots, and every outbound endpoint the daemon can reach.

---

## CLI reference

| Command | Purpose |
| :--- | :--- |
| `noyce console` | Start the local daemon and open the app (`127.0.0.1`) |
| `noyce launch <agent> --repo <path>` | Launch `claude-code`, `codex`, or `antigravity` under a managed PTY |
| `noyce doctor` | Verify installed CLIs, log directories, and network rules (`--network`) |
| `noyce integrate <agent>` | Install optional fail-open hooks (`--remove` to revert cleanly) |
| `noyce host` | Enroll or revoke a headless host for E2E-encrypted Remote access |
| `noyce status` / `noyce report` | Show live sessions, or a usage and quota report |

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
| **Windows x64** | `Noyce-Setup.exe`, ZIP, `install.ps1`, npm | Verified locally & in CI (unsigned installer) |
| **Windows ARM64** | CLI ZIP, npm | Static-runtime CLI; native ARM64 packed-install smoke tested |
| **macOS (arm64, x64)** | Desktop `.dmg` and ZIP, CLI `.tar.gz`, `install.sh`, npm | Built & smoke-tested in CI; unnotarized (Gatekeeper) |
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
- **No telemetry:** No analytics and no phone-home. Run `noyce doctor --network` to inspect allowed outbound endpoints (opt-out update manifest, opt-in vendor quota/pricing refresh, and opt-in E2E relay).
- **Redacted local history:** Activity summaries pass through `core::redact` before SQLite persistence; agent-owned logs (`~/.claude`, `~/.codex`, `~/.gemini`) are read-only and never modified.
- **Never escalate permissions:** Noyce never passes `--dangerously-skip-permissions`, `--yolo`, or equivalent flags.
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
└── cli         Thin `noyce` binary entrypoint

web/            Next.js website, and the shared app (desktop, browser, website and Android)
apps/desktop/   Electron tray shell
```

Dependency direction: `core` <- `adapters`, `store`, `platform`, `pty` <- `ingest` <- `daemon` <- `cli`.

---

## Contributing and development

Noyce is licensed under the [Apache License 2.0](LICENSE). Contributions are welcome — see [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) (DCO sign-off required), [SECURITY.md](SECURITY.md), and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). Additional docs: [docs/PRODUCT.md](docs/PRODUCT.md), [docs/comparison.md](docs/comparison.md), and [AGENTS.md](AGENTS.md).

Run the Rust quality gate locally:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

For the app and desktop shell (`web/` and `apps/desktop/`), run `npm ci` followed by `npm test`.
