<h1 align="center"><img src="docs/readme/media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<p align="center"><a href="https://noyce.dev"><picture><source srcset="docs/readme/media/hero.webp" type="image/webp"><img src="docs/readme/media/hero.poster.jpg" alt="One agent hits its limit. The next carries on. In Noyce, a notice says Claude Code may run out and offers Switch to Codex; after one press the same chat goes on with Codex" width="960"></picture></a></p>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">Download</a></b> &middot; <b><a href="https://noyce.dev/demo">Try the demo</a></b> &middot; <a href="https://noyce.dev">Website</a> &middot; <a href="https://noyce.dev/docs">Docs</a> &middot; <a href="https://noyce.dev/changelog">Changelog</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=8CB518" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=8CB518" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

Noyce, the open-source Agentic Development Environment, is a free desktop app that runs the coding agents you already use: Claude Code, Codex, Antigravity, OpenCode and any other CLI agent.

## When one agent runs out, another carries on

Noyce watches the limits of your agents. When Claude Code is about to run out, one press moves the chat to Codex, with what is still open, what was decided and which files changed. No copying, no explaining it again.

<p align="center"><img src="docs/readme/media/handoff.png" alt="The same chat, now with Codex: it picked up the task, the two changed files and what is left, and is writing the missing test" width="960"></p>

## Your agents, side by side

Give each agent its own Git worktree, a copy of the code on its own branch, so they do not edit the same files.

<p align="center"><img src="docs/readme/media/side-by-side.png" alt="Three chats side by side in Noyce: Claude Code on the checkout flow, Codex on a flaky test and Antigravity on the deploy pipeline" width="960"></p>

## Review the diff next to the chat

Diffs with comments, Git and pull requests sit next to the chat. Comment on a line and send it to the agent.

<p align="center"><picture><source srcset="docs/readme/media/diff.webp" type="image/webp"><img src="docs/readme/media/diff.poster.jpg" alt="A changed file in Noyce: a comment is added to line 16 and sent to the agent" width="960"></picture></p>

## Meet Jake

Text Jake like you would text a friend, from your computer or your phone. He picks up the work, puts your agents on it and tells you when it is ready.

> Get Codex to check the plan, then have Antigravity build it on the Mac mini.

- **He takes the ticket.** From Linear, GitHub, GitLab or Jira, or just from your words. Name the agent, the model and the computer, or leave it to him.
- **He works while you are away.** Set a rule once and he starts matching tickets by himself. When he is stuck, he stops and tells you why.
- **He minds the small things.** Reminders, timers and lists, and your calendar and mail once you connect them.
- **He costs nothing extra.** He thinks with an agent you already have, and his work counts against that agent's limits. One of your computers has to be on.

[More about Jake](https://noyce.dev/jake)

## Nothing goes out without your yes

Jake asks before he pushes, merges, deletes, comments or sends, and you read exactly what goes out. You can trust him with single kinds of action, one at a time. Mail always asks.

## All your agents, all your computers

- **Anywhere you have a computer.** This one, WSL, or any machine you reach over SSH.
- **From your phone.** Follow along, answer and approve over an end-to-end encrypted connection.

[See everything Noyce does](docs/FEATURES.md), with a clip for each part.

## Download

Last verified: 2026-12-31 (v2.7.0)

| Platform | Get Noyce |
| :--- | :--- |
| **macOS, Linux** (no prompts) | `curl -fsSL https://noyce.dev/downloads/install.sh \| bash`, then `noyce console` opens Noyce in your browser |
| **Any platform** (no prompts) | `npm install -g @noycedev/cli`, then `noyce console` |
| **Homebrew** (macOS, Linux) | `brew install noycedev/noyce/noyce`, then `noyce console` |
| **Scoop** (Windows desktop app) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`, then `scoop install noyce` |
| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) (x64), [Noyce-Setup-arm64.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup-arm64.exe) (Windows on ARM, built natively for ARM64); per-user install, no administrator prompt, updates itself |
| **macOS desktop app** | `Noyce-<version>-arm64.dmg` (Apple silicon), `Noyce-<version>-x64.dmg` (Intel), from the [downloads page](https://noyce.dev/downloads) |
| **Linux desktop app** | `noyce-desktop_<version>_amd64.deb`, `Noyce-linux-x64-<version>.zip`, from the [downloads page](https://noyce.dev/downloads) |
| **Android** | `noyce-android-<version>.apk` (Android 8 or later, allow installs from your browser when asked) |
| **CLI archives** | The CLI archives and `SHA256SUMS` on the releases page |

Every file is listed with its SHA-256 checksum on [noyce.dev/downloads](https://noyce.dev/downloads).

The desktop installers are not signed with Apple or Microsoft certificates. Every release is built in public CI from tagged source with published checksums, and the install script and npm never show a warning. The first time you open a downloaded installer, macOS or Windows asks you to confirm once; [Open Noyce the first time](https://noyce.dev/docs/install-unsigned) shows how, and how to check the file first.

<details>
<summary>Silent install, checksums and WSL</summary>

```powershell
# Windows (PowerShell)
irm https://noyce.dev/downloads/install.ps1 | iex

# Silent install (Noyce-Setup-arm64.exe on Windows on ARM takes the same switches)
Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"
```

Windows installers are not Authenticode-signed, so SmartScreen may warn. If it warns, choose More info, then Run anyway. macOS apps are not notarized, so macOS may say Noyce is damaged or cannot be verified: allow it in System Settings > Privacy & Security, or run `xattr -dr com.apple.quarantine /Applications/Noyce.app`. [Open Noyce the first time](https://noyce.dev/docs/install-unsigned) has every step. The desktop app updates itself on Windows (x64 and ARM64), macOS and Linux. The Windows on ARM desktop app (Noyce-Setup-arm64.exe) is built natively for ARM64, so it runs without x64 emulation. On Windows, Noyce reads running WSL distros and launches agents inside them. Your data stays in `~/.noyce` when you update or reinstall.

</details>

## Quick start

1. Install and sign in to at least one agent CLI yourself, for example `claude`, `codex`, `agy` or `opencode`.
2. Start Noyce from the desktop app, or run `noyce console` to open it in your browser. The local daemon binds to `127.0.0.1` only.
3. Choose a project folder or a repository and an agent, finish any first-run prompt in the workspace terminal and start chatting.
4. Run `noyce doctor` to check detected CLIs, log folders and every outbound connection.

Noyce is new and changing quickly. If something breaks, [open an issue](https://github.com/NoyceDev/noyce/issues/new/choose) or tell us on [Discord](https://discord.gg/PbGx9hz766).

## Works with

Noyce runs the official CLIs you have installed. What works for each depends on the CLI version, your sign-in and your provider plan.

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; any CLI agent on your PATH</p>

| Agent | Sessions, usage, limits | Launch and resume | Remote approvals | Handoff target | Suggests your next message |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | Yes | Yes | Yes | Yes | Yes, in the message box |
| **Codex** | Yes | Yes | Opt-in protocol mode | Yes | Not made by the agent |
| **Antigravity** | Yes | Yes | Opt-in protocol mode | Yes | Not made by the agent |
| **OpenCode** | Log adapter | Launcher | Not covered | Not covered | Not covered |
| **Any other CLI** | No | Terminal agent in its own worktree | No | No | No |

Approvals depend on what the provider exposes. Observing an agent does not prove hosted control, complete history, model switching or limit coverage, so test your own CLI version.

## Private by design

- **It runs on your computer.** No account to start. Local servers bind to `127.0.0.1`, and your data stays in `~/.noyce`.
- **No telemetry.** No analytics and no phone-home. `noyce doctor --network` lists every connection Noyce can make.
- **Your sign-ins stay yours.** The agents are the official CLIs, signed in by you. Noyce stores a sign-in only if you save a long-lived Claude token or turn on sign-in sync.
- **It never raises permissions by itself.** Skipping an agent's permission prompts is your choice per project, never something a schedule, a bot or Jake turns on.
- **Remote is end-to-end encrypted.** The relay cannot read it. It has not had an independent security review.

More in [platform support](docs/PLATFORMS.md) and [the Remote threat model](docs/remote-threat-model.md).

## Contributing

Questions and ideas go to [Discussions](https://github.com/NoyceDev/noyce/discussions), bugs and requests to [Issues](https://github.com/NoyceDev/noyce/issues/new/choose), and there are [good first issues](https://github.com/NoyceDev/noyce/contribute). Read [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) before a pull request (a DCO sign-off is required), and [SECURITY.md](SECURITY.md) and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). The core is Rust under `crates/`; the app is TypeScript under `web/` and `apps/desktop/`. [AGENTS.md](AGENTS.md) has the map.

## License

Noyce is licensed under the [Apache License 2.0](LICENSE). The name and logo are covered by [TRADEMARKS.md](TRADEMARKS.md).
