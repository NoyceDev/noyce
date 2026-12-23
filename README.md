<h1 align="center"><img src="docs/readme/media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<h2 align="center">Run Claude Code, Codex, Antigravity, OpenCode and any CLI agent side by side.</h2>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">Download</a></b> &middot; <a href="https://noyce.dev">Website</a> &middot; <a href="https://noyce.dev/docs">Docs</a> &middot; <a href="https://noyce.dev/changelog">Changelog</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=B85A2A" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=B85A2A" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

<p align="center"><a href="https://github.com/NoyceDev/noyce/releases/latest"><picture><source srcset="docs/readme/media/parallel.webp" type="image/webp"><img src="docs/readme/media/parallel.poster.jpg" alt="Claude Code, Codex and Antigravity chats side by side in one window, then Claude Code nears its limit and hands the task to Codex with one press" width="960"></picture></a></p>

## What Noyce is

Noyce, the open-source Agentic Development Environment, is a desktop app that runs the AI coding agents you already use: Claude Code, Codex, Antigravity, OpenCode and any other CLI agent. Each agent gets its own Git worktree, branch and terminal. You review the diffs, open the pull request and carry on from your phone. It runs on your own computer, and agents can also run on your own machines over SSH. It needs no account to start and has no telemetry. The agent and its provider do the coding with your own vendor sign-in; Noyce stores or replaces it only if you save a long-lived Claude token or turn on sign-in sync.

**Status:** Noyce is new and changing quickly. If something breaks, [open an issue](https://github.com/NoyceDev/noyce/issues/new/choose) or tell us on [Discord](https://discord.gg/PbGx9hz766).

## Why Noyce

- **One worktree per agent.** Agents work in parallel without editing the same checkout.
- **Your machines.** Run agents on this computer, in WSL or on an SSH machine, with a full terminal on each.
- **One place to review.** Diffs with line comments, the Git pane and pull request review sit next to the chat.
- **Limits and handoff.** Usage and limits for every agent, and a brief of what is open, decided and changed that lets another agent pick up the task when one runs out.
- **Jake, the sidekick you can text.** Tell him what you need. He puts your coding agents on it, and nothing goes out until you say yes.
- **Test on a real device.** The agent drives an Android phone or an iOS Simulator in the Device pane beside the chat, and you watch every tap.
- **A phone remote.** Follow chats, answer approvals and agent questions, and use terminals from your phone or a browser over an end-to-end encrypted connection.
- **Local, with no telemetry.** Servers bind to `127.0.0.1`, and `noyce doctor --network` lists every connection Noyce can make.

## Download

Last verified: 2026-12-24 (v2.5.0)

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

Windows installers are not Authenticode-signed, so SmartScreen may warn. If it warns, choose More info, then Run anyway. macOS apps are not notarized, so macOS may say Noyce is damaged or cannot be verified: allow it in System Settings > Privacy & Security, or run `xattr -dr com.apple.quarantine /Applications/Noyce.app`. [Open Noyce the first time](https://noyce.dev/docs/install-unsigned) has every step. Windows (x64 and ARM64) is the only platform whose desktop app installs updates itself. The Windows on ARM desktop app (Noyce-Setup-arm64.exe) is built natively for ARM64, so it runs without x64 emulation. On Windows, Noyce reads running WSL distros and launches agents inside them. Your data stays in `~/.noyce` when you update or reinstall.

</details>

## Quick start

1. Install and sign in to at least one agent CLI yourself, for example `claude`, `codex`, `agy` or `opencode`.
2. Start Noyce from the desktop app, or run `noyce console` to open it in your browser. The local daemon binds to `127.0.0.1` only.
3. Choose a project folder or a repository and an agent, finish any first-run prompt in the workspace terminal and start chatting.
4. Run `noyce doctor` to check detected CLIs, log folders and every outbound connection.

## Jake

Jake is your sidekick in Noyce. You text him in plain words, on your computer, your phone, or from Slack or Discord with your own bot.

- **Work.** Give him a ticket from Linear, GitHub, GitLab or Jira, a review, or a question about the code. Name the agent, model and computer, or leave it to him. A tap opens the chat he started.
- **Several agents, several computers.** One text is enough: "Get Codex to check the plan, then have Antigravity build it on the Mac mini." The steps run in order, the code goes along without being pushed or merged, and one message shows who does what and where.
- **Everyday things.** Reminders, timers, lists, and your calendar and mail once you connect them.
- **While you are away.** He starts tickets by himself only when they match a rule you set. When he is stuck, he stops and tells you why.
- **Your yes.** He asks before he pushes, merges, deletes, comments or sends. You can allow single kinds of action; mail always asks.

He thinks with one of the agents you already have, so there is no extra subscription, and his work counts against that agent's limits. One of your computers has to be on.

## See it work

Every clip below is the real app running on made-up demo data.

<table>
<tr>
<td width="40%" valign="top">

<h3>Limits and fallback</h3>

Claude Code is close to its limit. One press moves the chat to Codex: whole if it is short, otherwise as a brief of what is open, decided, changed and failing.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/limits.webp" type="image/webp"><img src="docs/readme/media/limits.poster.jpg" alt="Pressing Switch to Codex on a limit notice, after which the chat continues with Codex" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Device pane</h3>

Your agent tests on a real phone. Connect an Android phone over USB or Wi-Fi, an emulator, or an iOS Simulator on a Mac, and its screen shows live beside the chat. Through the `noyce_device` tool the agent reads the screen layout, taps, types, and checks logs and crashes. It installs and launches only the app you bound, and you can stop it at any time.

<a href="https://noyce.dev/docs/devices-and-targets">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/devices.webp" type="image/webp"><img src="docs/readme/media/devices.poster.jpg" alt="An agent tapping through a demo app on an Android phone in the Device pane beside the chat" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Agents on SSH machines</h3>

Add a machine you reach over SSH and Noyce checks which agents are installed and signed in there. Open a full terminal on it, or run the install or sign-in command there with one button. Its chats are named after it, like "Codex on build-box".

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/machines.webp" type="image/webp"><img src="docs/readme/media/machines.poster.jpg" alt="Settings, Machines: an SSH machine with its agents, a terminal open on it, and Run in terminal typing the Codex sign-in command" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Start from a repository</h3>

Pick a repository from GitHub, GitLab or Bitbucket, or paste a clone address. Noyce clones it, makes the chat's worktree and asks how far to trust the project before the agent starts. It works on an SSH machine too: the clone goes to that machine, and your sign-in here is used for that clone only, never saved there.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/repository.webp" type="image/webp"><img src="docs/readme/media/repository.poster.jpg" alt="Choosing a GitHub repository for a new chat, the clone steps, and the project trust question before the agent starts" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Workers</h3>

Hand parts of a job to other agents. Each worker runs in its own worktree, and Noyce starts the next ones as earlier ones finish.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/workers.webp" type="image/webp"><img src="docs/readme/media/workers.poster.jpg" alt="The workers pane and the New plan button for handing parts of a job to other agents" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Review diffs</h3>

Open a changed file, comment on a line and send the review to the agent. Comments stay anchored to their lines.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/review.webp" type="image/webp"><img src="docs/readme/media/review.poster.jpg" alt="Adding a review comment to a line in a diff and sending it to the agent" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Pull requests</h3>

See the state of a pull request, its checks and review threads, and send failing checks to the agent without leaving Noyce. Works with GitHub, GitLab and Bitbucket.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/pr.webp" type="image/webp"><img src="docs/readme/media/pr.poster.jpg" alt="A pull request with its conversation, changed files and one failing check" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Phone remote</h3>

Open the same workspace from a phone or any browser through an end-to-end encrypted relay while your computer is online. Chats, approvals and terminals all work there.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/phone.webp" type="image/webp"><img src="docs/readme/media/phone.poster.jpg" alt="The Noyce workspace on a phone: opening a chat and pressing Switch to Codex on the limit notice" width="100%"></picture>

</td>
</tr>
</table>

<details>
<summary><b>More features</b></summary>

<table>
<tr>
<td width="40%" valign="top">

<h3>Workspace, editor and terminals</h3>

Dock panes in a grid, jump to any file with Quick Open, edit in Monaco and run commands in a workspace terminal next to the chat.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/workspace.webp" type="image/webp"><img src="docs/readme/media/workspace.poster.jpg" alt="Opening a file with Quick Open into the editor, with a workspace terminal below it" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Git pane</h3>

Stage changes, write a commit message and commit without leaving Noyce. Branches, stashes and recent commits sit in the same pane.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/git.webp" type="image/webp"><img src="docs/readme/media/git.poster.jpg" alt="Staging a changed file in the Git pane and committing it with a message" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Agent graph</h3>

See turns, tool calls and subagents as a graph, and spot the request that is waiting for you.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/graph.webp" type="image/webp"><img src="docs/readme/media/graph.poster.jpg" alt="The agent graph filling the window, with a permission request that needs an answer" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Usage and limits</h3>

Tokens, API-price estimates and limit windows for every agent. An estimate reads as one (~$1.20), and a missing reading is never shown as zero.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/insights.webp" type="image/webp"><img src="docs/readme/media/insights.poster.jpg" alt="The Insights screen switching between ranges, with an activity heatmap, spend per agent and limits" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Automations</h3>

Run a prompt on a schedule or when something happens on GitHub, and review what each run changed.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/automations.webp" type="image/webp"><img src="docs/readme/media/automations.poster.jpg" alt="Scheduled tasks with their last runs, then the list of runs that need attention" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Bots</h3>

Add a bot that takes requests from Slack, Discord, GitHub or Linear. People you list run right away, or every request waits for your approval.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/bots.webp" type="image/webp"><img src="docs/readme/media/bots.poster.jpg" alt="The Bots tab in Automations and the Add a bot form" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Plugins</h3>

Add plugins for colour themes, prompts, terminal agent presets and panels. Noyce shows what each one adds and may access before it turns on.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/plugins.webp" type="image/webp"><img src="docs/readme/media/plugins.poster.jpg" alt="The Plugins settings with two installed plugins and the Add a plugin dialog" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>MCP servers</h3>

Keep one list of MCP servers and Noyce adds it to every chat, whichever agent runs it. Each chat shows which servers its agent got and why any were left out.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/mcp.webp" type="image/webp"><img src="docs/readme/media/mcp.poster.jpg" alt="A chat's Overview listing the MCP servers its agent got, and one left out with the reason" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Project trust</h3>

Choose Ask, Trust edits, Trust fully or Skip all permissions for each project. The last two show a warning before you save them.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/trust.webp" type="image/webp"><img src="docs/readme/media/trust.poster.jpg" alt="Choosing Trust edits, then Trust fully with its warning" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Report a problem</h3>

Send a bug report or feedback from the status bar. Logs are attached only if you tick them, and you can preview the redacted text first.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/report.webp" type="image/webp"><img src="docs/readme/media/report.poster.jpg" alt="Typing a message in the Report a problem form and ticking Include Noyce logs" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>First-run checks</h3>

On first run Noyce checks each agent CLI and shows the command that fixes a missing step.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="docs/readme/media/onboarding.webp" type="image/webp"><img src="docs/readme/media/onboarding.poster.jpg" alt="The first-run setup checking which agent CLIs are installed" width="100%"></picture>

</td>
</tr>
</table>

### Also included

- **Tasks.** GitHub issues, Linear and Jira on one page. Filter to what is assigned to you, then start a chat or a worktree for an issue, on this computer or an SSH machine, or send it to a chat already working.
- **Worktrees.** Every agent can run in its own worktree, with its branch shown in the chat header.
- **Compare.** Send one request to two agents, each in its own worktree, and keep the answer you prefer.
- **Side chat.** Select text in a reply and ask a question in a side chat without disturbing the main one.
- **Select to agent.** Select text in any open file, or drag over part of a picture or PDF page, and send it with the file's name and lines.
- **Activity feed.** One feed of what agents did, across worktrees, with the items that need you at the top.
- **Browser pane and Annotate.** In the desktop app, pin notes on a page and send them with a screenshot and the element code to the agent.
- **Remote hosts.** Sign a headless host in with `noyce account login` and enroll it with `noyce host`, or add SSH machines under Settings > Machines.
- **The `noyce` CLI.** Script worktrees, sessions, workers, schedules and the browser.
- **Question cards and plan mode.** Answer a Claude Code or Codex question on a card, on the desktop or your phone. A Plan mode toggle appears for agents that have one.
- **Every slash command.** Type `/` to list the agent's own commands. Commands that need the agent's own screen open in its terminal, with an Open in terminal button.
- **Thinking effort and compact.** Pick Claude Code's thinking effort per chat, and compact a long context with one button.
- **Long-chat handoff.** When a long chat moves to another agent, it goes as a brief: what is still open, what was decided, which files changed, which tests fail and the latest conversation. Read and edit it first, say what to do next, or have the outgoing agent add a summary.
- **Chat state.** Overview shows the open requests, tasks, tests, decisions and changed files Noyce found in a chat. Tick them off, correct them, or mark a message yourself.
- **Agents in the Browser pane.** Agents can click, type and scroll in their own chat's Browser pane while you watch, with a Stop button. They can fill a password field, but Noyce shows only its length and never returns the value, and they cannot type into card, bank or one-time-code fields.
- **Running.** See the background tasks, processes and ports each chat's agent left running, plus Docker containers and Kubernetes pods on this computer and your SSH machines. Stop also ends the background terminals Codex started.
- **Integration tools.** Sign in to GitHub, GitLab, Bitbucket, Jira and Linear. Agents use typed tools for them, and each write asks you first unless you allow it under Agent tools. On Linear, agents can list, read, create and comment on issues and change their state.
- **Agents arrange panes.** Agents can see, open, split and resize the workspace panes in their own chat.
- **Terminal copy and paste.** Ctrl+C copies a selection and otherwise interrupts, Ctrl+V or Shift+Insert pastes, and right-click copies or pastes.
- **Claude model versions.** The model menu names Claude models by the version your chats ran, such as Opus 5.5.
- **Your colors.** A true black dark theme, the default, and a warm light one. Settings > Appearance has a preset, background, text and accent color for each, and a font size.
- **Waiting messages.** What you send while the agent works waits at the end of the chat. Send it now, edit it or remove it there.
- **Notifications.** They name the chat and start with what the agent said, encrypted for your phone. Choose what you hear about, and set quiet hours.
- **Stay connected on Android.** Optional: keep the link while agents work, with a small notification that says who is working and who needs you.
- **Agent habits.** Ask every agent to check its limits before long work, globally or per project.
- **Exact limits for every provider.** One switch each for Claude, Codex and Antigravity, on that agent's card in Settings > Agents.
- **Shell picker.** Open a workspace terminal in PowerShell, Command Prompt, Git Bash, a WSL distro or any shell in `/etc/shells`.
- **Discord bot.** Take requests from Discord with `/noyce` commands and Approve and Deny buttons. When two computers share a bot token, only one answers. Mentioning the bot's role works too, and messages it did not answer are logged with the reason.
- **Default for all bots.** Set one agent, model and thinking effort for every bot left on Default.
- **Sign-ins per environment.** This computer and each WSL distro keep their own Claude sign-in (unless you turn on sign-in sync for that distro) and their own long-lived token. Bots and schedules check the agent is signed in before they start and say how to fix it if not.
- **Sign-in sync.** Off until you turn it on under Settings > Machines. Keeps the Claude Code, Codex and OpenCode sign-ins you pick the same on your SSH machines, your WSL distros and the other computers running Noyce that you approve by typing their 20-digit code. Between computers they travel end-to-end encrypted through your account. A Codex or Claude Code sign-in renewed on an SSH machine or in WSL comes back only for the same account; OpenCode renewals there are never taken back. A renewal on this computer always goes there.
- **MCP tool approvals for Codex.** In Codex protocol chats, Codex's request to run an MCP tool shows as an approval card on the desktop and phone.
- **Offline chats on the phone.** The phone keeps an encrypted copy of your 30 most recent chats, readable while the desktop is off.
- **Media player.** See what is playing and control it from the status bar. Connect Spotify for its queue, devices and library.

</details>

## Works with

Noyce runs the official CLIs you have installed. What works for each depends on the CLI version, your sign-in and your provider plan.

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; any CLI agent on your PATH</p>

| Agent | Sessions, usage, limits | Launch and resume | Remote approvals | Handoff target |
| :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | Yes | Yes | Yes | Yes |
| **Codex** | Yes | Yes | Opt-in protocol mode | Yes |
| **Antigravity** | Yes | Yes | Opt-in protocol mode | Yes |
| **OpenCode** | Log adapter | Launcher | Not covered | Not covered |
| **Any other CLI** | No | Terminal agent in its own worktree | No | No |

Approvals depend on what the provider exposes. Observing an agent does not prove hosted control, complete history, model switching or limit coverage, so test your own CLI version.

## Platforms

| Platform | Distribution | Verified in |
| :--- | :--- | :--- |
| **Windows x64** | `Noyce-Setup.exe`, zip, npm, Scoop | CI, including install, reinstall and uninstall |
| **Windows ARM64** | `Noyce-Setup-arm64.exe`, portable zip, CLI zip, npm, Scoop | CI on a Windows on ARM runner, including install, reinstall and uninstall |
| **macOS** (Apple silicon, Intel) | `Noyce-<version>-arm64.dmg`, `Noyce-<version>-x64.dmg`, zip, CLI, npm | CI build and packaged smoke test |
| **Linux x64** | `noyce-desktop_<version>_amd64.deb`, zip, CLI, npm | CI build and packaged smoke test |
| **Linux arm64** | CLI, npm | CI native build |
| **Android 8+** | APK | Pairs with the desktop app |

## Privacy and trust

- **Loopback only.** Local servers bind to `127.0.0.1` and need a bearer token plus `Host` and `Origin` checks.
- **No telemetry.** No analytics and no phone-home. `noyce doctor --network` lists every outbound endpoint: the update check, the daily model price list, optional vendor limit refreshes and the optional encrypted relay.
- **Redacted history.** Activity summaries are redacted before they are saved. For each command or edit an agent makes, Noyce keeps a short record (the command, the files, whether it worked, test counts, the first error line) on your computer, never file contents or full output, and deletes it with the chat. Redaction reduces exposure but is not a confidentiality guarantee. Agent-owned logs are read-only.
- **No escalation on its own.** Noyce passes `--dangerously-skip-permissions` (Claude Code, Antigravity) or `--dangerously-bypass-approvals-and-sandbox` (Codex) only for a project you set to Skip all permissions, never for auto-resume, scheduled tasks or bot runs.
- **Honest numbers.** Every token count, cost and limit is kept with how it was measured. Estimates say so in plain words, and what an agent does not report is shown as not reported.
- **Encrypted Remote.** Phone and browser access goes through an end-to-end encrypted relay. It has not had an independent security review.

## How Noyce compares

A capability comparison with similar open-source tools. Capabilities change often, so check each project before relying on a row.

| Feature | Noyce | ccusage | CodexBar | Happy | Vibe Kanban |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Usage and cost from agent logs | Yes | Yes | Yes | No | Partial |
| Live limit windows | Yes | Partial | Yes | No | No |
| Launch and resume agents | Yes | No | No | Partial | Yes |
| Handoff to another agent when a limit runs out | Yes | No | No | No | No |
| Phone or browser remote, end-to-end encrypted | Yes | No | No | Yes | Partial |
| Windows and Linux | Yes | Yes | macOS-focused | Varies | Yes |

Noyce is newer than the single-purpose tools, and its Remote and handoff paths have had less real-world use. More detail in [docs/comparison.md](docs/comparison.md).

## FAQ

<details>
<summary><b>Do I need an account?</b></summary>

No. Noyce starts without one. You do need to sign in to the agent CLIs yourself. A Noyce account is only needed for phone and browser Remote.

</details>

<details>
<summary><b>Which agents work?</b></summary>

Claude Code, Codex and Antigravity are first-class. OpenCode has a log adapter and a launcher. Any other CLI on your PATH runs as a terminal agent in its own worktree, without structured chat, usage, limits, resume or handoff.

</details>

<details>
<summary><b>Does it send my code anywhere?</b></summary>

Noyce itself has no telemetry and keeps its state in `~/.noyce`. Your agent CLIs talk to their own providers as they always do. Run `noyce doctor --network` to see every connection Noyce can make.

</details>

<details>
<summary><b>How is this different from running agents in a terminal?</b></summary>

Each agent gets its own worktree, branch and terminal, and you get diff review, pull requests, usage and limits, handoff and a phone remote in one app. The agents are still the official CLIs.

</details>

<details>
<summary><b>Windows or macOS warns me when I install it.</b></summary>

The Windows installers are not Authenticode-signed and the macOS app is not notarized. Each release publishes SHA-256 checksums so you can verify the files.

</details>

<details>
<summary><b>Where is my data stored?</b></summary>

In `~/.noyce`, or the folder in `NOYCE_HOME`. Agent-owned logs under `~/.claude`, `~/.codex` and `~/.gemini` are only read.

</details>

<details>
<summary><b>How do I report a problem?</b></summary>

Use the flag button in the status bar, or open an [issue](https://github.com/NoyceDev/noyce/issues/new/choose). Never paste raw agent logs that contain private prompts, code or keys.

</details>

## Community

- Ask a question or share an idea in [Discussions](https://github.com/NoyceDev/noyce/discussions).
- Report a bug or request a feature in [Issues](https://github.com/NoyceDev/noyce/issues/new/choose), or ask for a new agent with the adapter request form.
- Look for a first task under [good first issues](https://github.com/NoyceDev/noyce/contribute).

## Contributing

Contributions are welcome. Read [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) (a DCO sign-off is required), [SECURITY.md](SECURITY.md) and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). The business logic is in Rust under `crates/`, and the app is TypeScript under `web/` and `apps/desktop/`.

<details>
<summary>Development commands</summary>

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cd web && npm ci && npm test
```

</details>

## Architecture

<details>
<summary>Crate layout</summary>

Dependency direction: `core` <- `adapters`, `store`, `platform`, `pty` <- `ingest` <- `daemon` <- `cli`.

```text
crates/
├── core        Domain types, pricing, quota math, routing, redactor (no I/O)
├── adapters    Parsers for Claude Code, Codex, Antigravity and OpenCode logs
├── store       SQLite schema, migrations and rollups
├── platform    OS paths, process scan, window focus, autostart, sleep inhibition
├── pty         Managed PTY host and prompt and limit state detection
├── ingest      Filesystem watcher, reconciler and checkpoints
├── daemon      axum HTTP and WebSocket API, IPC server, relay client, scheduler
└── cli         The `noyce` binary

web/            Website and the shared app (desktop, browser, website, Android)
apps/desktop/   Electron shell and tray
```

</details>

## License

Noyce is licensed under the [Apache License 2.0](LICENSE). The name and logo are covered by [TRADEMARKS.md](TRADEMARKS.md).
