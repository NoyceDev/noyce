# Documentation

Public documentation for Noyce. The project's engineering rules are in [AGENTS.md](../AGENTS.md). User guides live on the site at [noyce.dev/docs](https://noyce.dev/docs).

- [Product brief](PRODUCT.md): what Noyce is, what exists, and its boundaries.
- [Everything Noyce does](FEATURES.md): the full feature list, with clips.
- [Contributing](CONTRIBUTING.md): workflow, local gates and DCO sign-off.
- [Platform support](PLATFORMS.md): what CI verifies and what is not verified per OS.
- [Release update signing](release-signing.md): how the daemon verifies updates (Ed25519), and key custody.
- [Publishing the npm release](NPM_RELEASE.md): the npm packages and their publish order.
- [Release checklist](release-checklist.md): keeping download and platform facts in step with a release.
- [Remote pairing threat model](remote-threat-model.md): assets, trust boundaries and the encrypted-relay model.
- [Headless Remote host](REMOTE-HOST.md): running the daemon on a server and enrolling it.
- [Noyce MCP server](MCP-SERVER.md): the stdio tools agents can use.
- [Sign-in service](oauth-broker.md): the noyce.dev OAuth endpoints, env vars and callback URLs.
- [Console files, trust and attachments](console-files-and-trust.md): previews, project trust, attachments and device removal.
- [Legacy identifiers](noyce-cutover.md): names and folders kept for upgrades from 1.x, for maintainers.
- ADRs: [worktree setup recipe](adr-worktree-setup-recipe.md) and [worktree preview ports](ADR-worktree-preview-ports.md).

Detailed design notes, the full specification, the remaining ADRs and dated session records are kept in the maintainers' untracked `localdocs/` tree.

## Computer use and `noyce_desktop`

Turn on **Computer use** in Settings to let an agent use another app on this computer. It is off until you do. The agent asks before it touches an app, and you answer once, for 10 minutes or always; a step that cannot be taken back is asked about again. The question shows in the chat, on your phone and, with the desktop app, as a small card on top of whatever is on the screen, so you can answer without going back to Noyce. From the moment you let an agent open or use an app, the screen edges glow green, its window is outlined and a bar at the top says what it does. They stay while the agent thinks between steps, until it says it is done, its app is closed, you stop it, or five minutes pass without a step. Your mouse and keyboard are held back only for the seconds in which steps run, so that nothing collides; press Esc or Stop and the agent stops and loses its timed permissions. Between steps, when Esc belongs to the app in front, Ctrl+Alt+Esc (Control+Option+Esc on a Mac) stops it from anywhere while the Noyce desktop app is running. The agent graph shows each use of the computer as a card under the agent that did it: the apps, how many times it looked, acted, opened an app or took a picture, and each call with its steps and how it ended (stopped by you, failed, not allowed, no answer). Calls less than five minutes apart count as one use. Noyce keeps this record on your computer for every agent alike; it holds the names of apps and controls, never what was typed, a pressed key, a window's title or contents, or a picture. Password managers, banking apps and terminals can only be looked at, and passwords are never read or typed. Two switches in Settings > Computer use ask less, each off until you turn it on and confirm a warning: **Use every app without asking** lets the agents in your chats use and open any app, terminals included, where an agent can run any command (password managers, banking apps and the apps you marked stay look-only); **Do not ask before steps that cannot be undone** drops the second question. A phone can turn either off, never on, and neither covers Jake. What each system supports is in [PLATFORMS.md](PLATFORMS.md).

## Device pane and `noyce_device`

Open the **Device** row in Overview to view and drive an Android device (USB or Wi-Fi wireless debugging) or an iOS Simulator (macOS) beside your chat. Bind a target package name or bundle ID to scope `install`, `launch`, `stop`, and `clear_data` to your app. **Launch app** opens it on the device, and **Setup** lists what is missing and how to connect a device over USB or Wi-Fi (pair with a QR code, or with a pairing code where the network blocks mDNS), even before one is connected; a Wi-Fi device can be disconnected there. Agents access the bound device through the `noyce_device` MCP tool, governed by **Settings > Agents > Let agents control devices** (off leaves only the read-only actions: list, status, screenshot, UI tree, logs and crash check). The guide is [Test on devices](https://noyce.dev/docs/devices-and-targets), and the tool's actions are in [MCP-SERVER.md](MCP-SERVER.md).
