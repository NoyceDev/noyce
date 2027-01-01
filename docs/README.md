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

Turn on **Computer use** in Settings to let an agent use another app on this computer. It is off until you do. The agent asks before it touches an app, and you answer once, for 10 minutes or always; a step that cannot be taken back is asked about again. While the agent works, the screen edges glow green, its window is outlined and a bar at the top says what it does. Your mouse and keyboard are held back for those seconds so that nothing collides; press Esc or Stop and the agent stops and loses its timed permissions. Password managers, banking apps and terminals can only be looked at, and passwords are never read or typed. What each system supports is in [PLATFORMS.md](PLATFORMS.md).

## Device pane and `noyce_device`

Open the **Device** row in Overview to view and drive an Android device (USB or Wi-Fi wireless debugging) or an iOS Simulator (macOS) beside your chat. Bind a target package name or bundle ID to scope `install`, `launch`, `stop`, and `clear_data` to your app. **Launch app** opens it on the device, and **Setup** lists what is missing and how to connect a device over USB or Wi-Fi (pair with a QR code, or with a pairing code where the network blocks mDNS), even before one is connected; a Wi-Fi device can be disconnected there. Agents access the bound device through the `noyce_device` MCP tool, governed by **Settings > Agents > Let agents control devices** (off leaves only the read-only actions: list, status, screenshot, UI tree, logs and crash check). The guide is [Test on devices](https://noyce.dev/docs/devices-and-targets), and the tool's actions are in [MCP-SERVER.md](MCP-SERVER.md).
