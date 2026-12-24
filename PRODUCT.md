# Product

<!-- impeccable:product-schema 1 -->

Design-tool context for the impeccable skill. The authoritative product brief is [docs/PRODUCT.md](docs/PRODUCT.md); where they differ, that file wins. Facts marked *(inferred)* were inferred from the repository and the owner's redesign briefs; confirm or correct them.

## Platform

web

## Users

Developers who already run one or more AI coding agents (Claude Code, Codex, Antigravity, OpenCode or any CLI agent) and want one local place to run them side by side in separate worktrees, review what they changed, see usage and limits, switch agents with continuity, reach their desktop from a phone, and hand work to Jake, the sidekick they can text. They live in terminals, editors and agent chats for long stretches, often in dim rooms on large displays, and work in the console for long sessions as well as glancing at it between tasks. *(inferred)*

## Product Purpose

Noyce, the open-source Agentic Development Environment, is an Apache-2.0, local-first desktop app that runs the user's existing agent CLIs side by side. The Rust daemon owns product logic; the console is a workspace of chats, terminals, editor, diffs, Git and browser panes, with a conversation with Jake beside it, with usage and limits whose every number keeps its trust level, shown as plain words only when a number is not exact. Success is a developer who keeps their agents' work, review and limits in one place without leaving their flow.

## Positioning

One local workspace across agents, with a worktree per agent, diff and pull request review, redacted continuity for model handoffs, numeric provenance kept for every number (estimates read as "~" or "about", never as badges) and encrypted Remote, with no telemetry.

## Operating Context

Used alongside an editor and terminal on Windows, macOS and Linux, inside an Electron shell or a browser on loopback; Remote and the account console are used from phones, including an Android app. Sessions run for hours; the console is checked in short glances and occasionally driven for long conversations. *(inferred)*

## Capabilities and Constraints

See [docs/PRODUCT.md](docs/PRODUCT.md) and [AGENTS.md](AGENTS.md). Binding for design: business logic stays in Rust; every number keeps its trust level and an estimate never looks exact (no confidence badges); no emojis anywhere; no telemetry or remote font requests; loopback only; never escalate agent permissions; support is not uniform across agents and must not be overclaimed. Call the product Noyce, never with IDE or ADE appended.

## Brand Commitments

Lowercase wordmark `noyce` and the mark, a letter N cut from a rounded square (`web/public/noyce-mark.svg`). The visual world is true black (the default) and pale paper grounds, lime (moss on light) for the brand, controls and the main call to action, a darker moss as its second, amber for what needs the user, copper for Jake alone, Inter for the interface, Geist for display type and JetBrains Mono for code, all self-hosted (see [DESIGN.md](DESIGN.md)).

## Evidence on Hand

Anonymized fixtures in `fixtures/`, real console screens rendered by the e2e harness, Jake's drawings (`web/lib/jake-outfits.ts`, `web/lib/jake-motion.ts`; never redrawn), provider logos in `web/public`. No customer research, testimonials, user counts or press exist; do not fabricate them.

## Product Principles

1. Show what is true, label what is estimated, never invent a number.
2. The work comes first: conversations, sessions and limits before chrome.
3. Local and private by default; say plainly what leaves the machine.
4. Familiar patterns over novelty for anything people operate daily.
5. Fail open: Noyce never stands between a developer and their agent.

## Accessibility & Inclusion

WCAG 2.2 AA across console, Remote and marketing: keyboard operable, visible focus, 4.5:1 text contrast, 24px minimum targets (44px on touch), reduced motion and forced colors respected. *(inferred from owner brief)*
