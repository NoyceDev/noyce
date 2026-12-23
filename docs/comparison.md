# How Noyce compares

A feature-level comparison with similar open-source tools for watching and running AI coding agents. It covers capabilities only, and Noyce is open source too.

## Similar tools

- **ccusage** - reads Claude Code logs and reports token usage and cost. CLI and a menubar companion.
- **CodexBar** - macOS menubar app showing Codex (and some Claude) usage and quota.
- **Happy** - mobile and web client that pairs with a coding agent for remote prompting.
- **Vibe Kanban** - a board for running and tracking multiple agent tasks.

Capabilities change often; check each project directly before relying on a row.

## Feature matrix

| Feature | Noyce | ccusage | CodexBar | Happy | Vibe Kanban |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Usage and cost from agent logs | Yes | Yes | Yes | No | Partial |
| Live quota and reset windows | Yes | Partial | Yes | No | No |
| Says how each number was measured | Yes | No | No | No | No |
| Assistant you can text that runs the agents | Yes (Jake) | No | No | No | No |
| Multiple agents in one view | Claude Code, Codex, Antigravity, OpenCode, any CLI agent | Claude only | Codex (+some Claude) | Varies | Varies |
| Launch and resume agents | Yes | No | No | Partial | Yes |
| Cross-vendor handoff (quota -> another agent) | Yes | No | No | No | No |
| Remote access from phone/browser (E2EE) | Yes | No | No | Yes | Partial |
| Guardrails, alerts, resume queue | Yes | No | No | No | Partial |
| Windows and Linux | Yes | Yes | macOS-focused | Varies | Yes |
| Local-first, no account, no telemetry | Yes (Remote needs a free account) | Yes | Yes | Varies | Varies |

## Where Noyce is different

Noyce is a workspace as well as a monitor. Each agent can run in its own Git worktree with an editor, diff review with line comments, a Git pane and pull request review, so parallel agents do not edit the same checkout, and the usage, limits and Remote features sit in the same app.

**Cross-vendor handoff** is part of that: when one agent runs out of quota or context, Noyce compiles a bounded brief (open requests, decisions, changed files, failing tests, recent conversation) and starts the task on another agent, in any direction. A short chat goes over whole. It can suggest the switch or make it for you using a fallback order you set. Handoff is not particular to Noyce: among tools not in the matrix above, Paradev, T3 Code and Paseo each document a way to pass a task to another agent.

T3 Code, one of those, also runs on Windows, has mobile apps and can move a Claude Code task to Codex. Where Noyce differs is that switching is driven by limits: it watches each agent's usage limits, warns before one runs out and can switch for you when it does. It also sends no telemetry. Phone and browser Remote is free but needs a free Noyce account; everything else works without one.

Supporting differences: a trust level (`exact`, `estimated`, `api`, `unknown`) kept with every number, so an estimate reads as one and a missing reading is never zero; several agents in one place instead of one tool per vendor; project trust levels; and first-class Windows and Linux rather than macOS-first.

## Where it is weaker

Noyce is newer than the single-purpose tools, and its Remote and handoff paths have had less real-world use. Physical desktop verification on macOS and Linux is limited (see [PLATFORMS.md](PLATFORMS.md)). OpenCode has history and usage from its logs but no limits; any other CLI agent has no structured chat, usage or limits.
