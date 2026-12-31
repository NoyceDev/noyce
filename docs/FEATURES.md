# Everything Noyce does

Last verified: 2026-12-31 (main after v2.6.2)

The whole list, with clips. Every clip is the real app running on made-up demo data. For the short version, see the [README](../README.md); for guides, see [noyce.dev/docs](https://noyce.dev/docs).

<table>
<tr>
<td width="40%" valign="top">

<h3>Limits and fallback</h3>

Claude Code is close to its limit. One press moves the chat to Codex: whole if it is short, otherwise as a brief of what is open, decided, changed and failing.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/limits.webp" type="image/webp"><img src="readme/media/limits.poster.jpg" alt="Pressing Switch to Codex on a limit notice, after which the chat continues with Codex" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Device pane</h3>

Your agent tests on a real phone. Connect an Android phone over USB or Wi-Fi, an emulator, or an iOS Simulator on a Mac, and its screen shows live beside the chat. Through the `noyce_device` tool the agent reads the screen layout, taps, types, and checks logs and crashes. It installs and launches only the app you bound, and you can stop it at any time.

<a href="https://noyce.dev/docs/devices-and-targets">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/devices.webp" type="image/webp"><img src="readme/media/devices.poster.jpg" alt="An agent tapping through a demo app on an Android phone in the Device pane beside the chat" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Agents on SSH machines</h3>

Add a machine you reach over SSH and Noyce checks which agents are installed and signed in there. Open a full terminal on it, or run the install or sign-in command there with one button. Its chats are named after it, like "Codex on build-box".

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/machines.webp" type="image/webp"><img src="readme/media/machines.poster.jpg" alt="Settings, Machines: an SSH machine with its agents, a terminal open on it, and Run in terminal typing the Codex sign-in command" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Start from a repository</h3>

Pick a repository from GitHub, GitLab or Bitbucket, or paste a clone address. Noyce clones it, makes the chat's worktree and asks how far to trust the project before the agent starts. It works on an SSH machine too: the clone goes to that machine, and your sign-in here is used for that clone only, never saved there.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/repository.webp" type="image/webp"><img src="readme/media/repository.poster.jpg" alt="Choosing a GitHub repository for a new chat, the clone steps, and the project trust question before the agent starts" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Workers</h3>

Hand parts of a job to other agents. Each worker runs in its own worktree, and Noyce starts the next ones as earlier ones finish. The main chat hears when a worker finishes, fails or needs you. From the chat, the Workers pane or `noyce worker` you can write to a worker, stop one, add one to a plan, or pause them all and go on later, also after a restart. When a worker finishes, Noyce runs your checks; opening its pull request and merging it stay your step unless you turn on automatic merging for the chat. A plan can have a spending limit: you are told at 80 percent, and at the limit nothing new starts. Builds and long tests of workers take turns with `noyce turn -- <command>`, so they do not slow each other down.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/workers.webp" type="image/webp"><img src="readme/media/workers.poster.jpg" alt="The workers pane and the New plan button for handing parts of a job to other agents" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Review diffs</h3>

Open a changed file, comment on a line and send the review to the agent. Comments stay anchored to their lines.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/review.webp" type="image/webp"><img src="readme/media/review.poster.jpg" alt="Adding a review comment to a line in a diff and sending it to the agent" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Pull requests</h3>

See the state of a pull request, its checks and review threads, and send failing checks to the agent without leaving Noyce. One page lists the open pull requests of all your projects, with the ones waiting for your review. Works with GitHub, GitLab and Bitbucket.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/pr.webp" type="image/webp"><img src="readme/media/pr.poster.jpg" alt="A pull request with its conversation, changed files and one failing check" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Phone remote</h3>

Open the same workspace from a phone or any browser through an end-to-end encrypted relay while your computer is online. Chats, approvals and terminals all work there.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/phone.webp" type="image/webp"><img src="readme/media/phone.poster.jpg" alt="The Noyce workspace on a phone: opening a chat and pressing Switch to Codex on the limit notice" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Workspace, editor and terminals</h3>

Dock panes in a grid, jump to any file with Quick Open, edit in Monaco and run commands in a workspace terminal next to the chat.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/workspace.webp" type="image/webp"><img src="readme/media/workspace.poster.jpg" alt="Opening a file with Quick Open into the editor, with a workspace terminal below it" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Git pane</h3>

Stage changes, write a commit message and commit without leaving Noyce. Branches, stashes and recent commits sit in the same pane.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/git.webp" type="image/webp"><img src="readme/media/git.poster.jpg" alt="Staging a changed file in the Git pane and committing it with a message" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Agent graph</h3>

See turns, tool calls and subagents as a graph, and spot the request that is waiting for you.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/graph.webp" type="image/webp"><img src="readme/media/graph.poster.jpg" alt="The agent graph filling the window, with a permission request that needs an answer" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Usage and limits</h3>

Tokens, API-price estimates and limit windows for every agent. An estimate reads as one (~$1.20), and a missing reading is never shown as zero.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/insights.webp" type="image/webp"><img src="readme/media/insights.poster.jpg" alt="The Insights screen switching between ranges, with an activity heatmap, spend per agent and limits" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Automations</h3>

Run a prompt on a schedule or when something happens on GitHub, and review what each run changed.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/automations.webp" type="image/webp"><img src="readme/media/automations.poster.jpg" alt="Scheduled tasks with their last runs, then the list of runs that need attention" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Bots</h3>

Add a bot that takes requests from Slack, Discord, GitHub or Linear. People you list run right away, or every request waits for your approval.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/bots.webp" type="image/webp"><img src="readme/media/bots.poster.jpg" alt="The Bots tab in Automations and the Add a bot form" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Plugins</h3>

Add plugins for colour themes, prompts, terminal agent presets and panels. Noyce shows what each one adds and may access before it turns on.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/plugins.webp" type="image/webp"><img src="readme/media/plugins.poster.jpg" alt="The Plugins settings with two installed plugins and the Add a plugin dialog" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>MCP servers</h3>

Keep one list of MCP servers and Noyce adds it to every chat, whichever agent runs it. Each chat shows which servers its agent got and why any were left out.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/mcp.webp" type="image/webp"><img src="readme/media/mcp.poster.jpg" alt="A chat's Overview listing the MCP servers its agent got, and one left out with the reason" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Project trust</h3>

Choose Ask, Trust edits, Trust fully or Skip all permissions for each project. The last two show a warning before you save them.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/trust.webp" type="image/webp"><img src="readme/media/trust.poster.jpg" alt="Choosing Trust edits, then Trust fully with its warning" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Report a problem</h3>

Send a bug report or feedback from the status bar. Logs are attached only if you tick them, and you can preview the redacted text first.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/report.webp" type="image/webp"><img src="readme/media/report.poster.jpg" alt="Typing a message in the Report a problem form and ticking Include Noyce logs" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>First-run checks</h3>

On first run Noyce checks each agent CLI and shows the command that fixes a missing step.

<a href="https://noyce.dev/docs">Learn more</a>

</td>
<td width="60%">

<picture><source srcset="readme/media/onboarding.webp" type="image/webp"><img src="readme/media/onboarding.poster.jpg" alt="The first-run setup checking which agent CLIs are installed" width="100%"></picture>

</td>
</tr>
</table>

## Also included

- **Tasks.** GitHub issues, Linear and Jira on one page. Descriptions are shown as they were written, and a very long one says where it was cut. Filter to what is assigned to you, then start a chat or a worktree for an issue, on this computer or an SSH machine, or send it to a chat already working.
- **Worktrees.** Every agent can run in its own worktree, with its branch shown in the chat header.
- **A tidy chat list.** Pin a chat to the top of its project, or snooze it until later; it comes back at its time, or sooner when it needs you. If you turn it on in Settings, finished chats are archived after some days, and Noyce offers to remove worktrees that are merged and clean. You can also review every old worktree and delete the ones you choose, merged or not.
- **Compare.** Send one request to two agents, each in its own worktree, and keep the answer you prefer.
- **Side chat.** Select text in a reply and ask a question in a side chat without disturbing the main one.
- **Select to agent.** Select text in any open file, or drag over part of a picture or PDF page, and send it with the file's name and lines.
- **Activity feed.** One feed of what agents did, across worktrees, with the items that need you at the top.
- **Browser pane and Annotate.** In the desktop app, pin notes on a page and send them with a screenshot and the element code to the agent. A page stays open, as you left it, while you are in another chat or on another page of Noyce.
- **Pages that are there at once.** Coming back to a page of Noyce shows what it showed last, while it is read again behind that. Lists from GitHub, Linear and Jira are asked for again after five minutes, or when you select Refresh.
- **Remote hosts.** Sign a headless host in with `noyce account login` and enroll it with `noyce host`, or add SSH machines under Settings > Machines.
- **The `noyce` CLI.** Script worktrees, sessions, workers, schedules and the browser.
- **Question cards and plan mode.** Answer a Claude Code or Codex question on a card, on the desktop or your phone. A Plan mode toggle appears for agents that have one.
- **Every slash command.** Type `/` to list the agent's own commands. Commands that need the agent's own screen open in its terminal, with an Open in terminal button.
- **Replies while they are written.** In a chat Noyce runs, the reply of Claude Code, Codex or Antigravity appears sentence by sentence while the agent writes it, on the computer and on a phone the chat is shared with. The finished message from the agent's own log takes its place. The text in between is kept in memory only.
- **Suggested messages.** When Claude Code has finished, the next message it suggests shows in grey in the empty message box. Tab puts it in the box to edit. It is never sent by itself, and one switch in Settings > Agents turns it off.
- **Earlier messages and large pastes.** Up arrow on the first line of the message box brings back what you sent before in that chat, newest first, with its pictures where they still exist; Down goes forward again to what you had half-written. The new-chat box does the same for what was sent from it for that project. A paste of 32 KB or more is attached as a text file, and "Put it in the message" puts it back as words.
- **Thinking effort and compact.** Pick Claude Code's thinking effort per chat, and compact a long context with one button.
- **Long-chat handoff.** When a long chat moves to another agent, it goes as a brief: what is still open, what was decided, which files changed, which tests fail and the latest conversation. Read and edit it first, say what to do next, or have the outgoing agent add a summary.
- **Chat state.** Overview shows the open requests, tasks, tests, decisions and changed files Noyce found in a chat. Tick them off, correct them, or mark a message yourself.
- **Agents in the Browser pane.** Agents can click, type and scroll in their own chat's Browser pane while you watch, with a Stop button. They can fill a password field, but Noyce shows only its length and never returns the value, and they cannot type into card, bank or one-time-code fields.
- **Live output of background tasks.** Choose a background task in the running activity above a chat's message box, and what it prints opens in a pane beside the chat and grows as it is printed. On the Running page, Output shows the same in a window. It is to read, copy and quote only: nothing is typed into the task. Claude Code, Codex and Antigravity tasks on this computer have it; other agents do not say where their output goes, so their tasks show only a name and a time.
- **Running.** See the background tasks, processes and ports each chat's agent left running, plus Docker containers and Kubernetes pods on this computer and your SSH machines. A task Antigravity may only run with your permission says that it waits for you. Stop also ends the background terminals Codex started.
- **Integration tools.** Sign in to GitHub, GitLab, Bitbucket, Jira and Linear. Agents use typed tools for them, and each write asks you first unless you allow it under Agent tools. On Linear, agents can list, read, create and comment on issues and change their state.
- **Agents arrange panes.** Agents can see, open, split and resize the workspace panes in their own chat.
- **Terminal copy and paste.** Ctrl+C copies a selection and otherwise interrupts, Ctrl+V or Shift+Insert pastes, and right-click copies or pastes.
- **Claude model versions.** The model menu names Claude models by the version your chats ran, such as Opus 5.5.
- **Diagrams and formulas.** Mermaid diagrams and `$...$` or `$$...$$` formulas in replies and Markdown files are drawn on your computer, desktop and phone. Nothing is fetched from the internet, links and scripts in a diagram do not run, and one that cannot be drawn shows its text.
- **Your own keyboard shortcuts.** Settings > Keyboard lists every shortcut, changes them, puts them back, and says when two clash or your system or browser keeps a key.
- **Your colors.** A true black dark theme, the default, and a warm light one. Settings > Appearance has a preset, background, text and accent color for each, and a font size.
- **Waiting messages.** What you send while the agent works waits at the end of the chat. Send it now, edit it or remove it there.
- **Notifications.** They name the chat and start with what the agent said, encrypted for your phone. Each kind has its own switch, and you can set quiet hours.
- **Stay connected on Android.** Optional: keep the link while agents work, with a small notification that says who is working and who needs you.
- **Agent habits.** Ask every agent to check its limits before long work and to hand off work to Noyce workers instead of helpers of its own, globally or per project.
- **Reopen after a restart.** When Noyce or the computer restarted, one line offers the chats that were running. Reopen all or choose; nothing starts by itself.
- **Exact limits for every provider.** One switch each for Claude, Codex and Antigravity, on that agent's card in Settings > Agents.
- **Shell picker.** Open a workspace terminal in PowerShell, Command Prompt, Git Bash, a WSL distro or any shell in `/etc/shells`.
- **Discord bot.** Take requests from Discord with `/noyce` commands and Approve and Deny buttons. When two computers share a bot token, only one answers. Mentioning the bot's role works too, and messages it did not answer are logged with the reason.
- **Default for all bots.** Set one agent, model and thinking effort for every bot left on Default.
- **Sign-ins per environment.** This computer and each WSL distro keep their own Claude sign-in (unless you turn on sign-in sync for that distro) and their own long-lived token. Bots and schedules check the agent is signed in before they start and say how to fix it if not.
- **Sign-in sync.** Off until you turn it on under Settings > Machines. Keeps the Claude Code, Codex and OpenCode sign-ins you pick the same on your SSH machines, your WSL distros and the other computers running Noyce that you approve by typing their 20-digit code. Between computers they travel end-to-end encrypted through your account. A Codex or Claude Code sign-in renewed on an SSH machine or in WSL comes back only for the same account; OpenCode renewals there are never taken back. A renewal on this computer always goes there.
- **MCP tool approvals for Codex.** In Codex protocol chats, Codex's request to run an MCP tool shows as an approval card on the desktop and phone.
- **Show a chat to somebody.** Share chat makes a link for one person. They open it in a browser, without an account, and you let them in after comparing a code. Let them only read, or also suggest messages that wait for your yes. End their access at any time.
- **Offline chats on the phone.** The phone keeps an encrypted copy of your 30 most recent chats, readable while the desktop is off. A message you write meanwhile waits on the phone, encrypted, and goes out once, in order, when the desktop is back. Change or remove it until then; after a day it asks first. Messages to Jake wait too, but a late one never approves anything.
- **Nothing happens twice.** When an answer is lost, a message, new chat, merge, push or pull request asked for again gets the first result, also after Noyce restarted.
- **Media player.** See what is playing and control it from the status bar. Connect Spotify for its queue, devices and library.
