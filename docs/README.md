# Documentation

Public documentation for Noyce. The project's engineering rules are in [AGENTS.md](../AGENTS.md). User guides live on the site at [noyce.dev/docs](https://noyce.dev/docs).

- [Product brief](PRODUCT.md): what Noyce is, what exists, and its boundaries.
- [How Noyce compares](comparison.md): feature comparison with similar tools.
- [Contributing](CONTRIBUTING.md): workflow, local gates and DCO sign-off.
- [Platform support](PLATFORMS.md): what CI verifies and what is not verified per OS.
- [Release update signing](release-signing.md): how the daemon verifies updates (Ed25519), and key custody.
- [Publishing the npm release](NPM_RELEASE.md): the npm packages and their publish order.
- [Remote pairing threat model](remote-threat-model.md): assets, trust boundaries and the encrypted-relay model.
- [Headless Remote host](REMOTE-HOST.md): running the daemon on a server and enrolling it.
- [Noyce MCP server](MCP-SERVER.md): the stdio tools agents can use.
- [Console files, trust and attachments](console-files-and-trust.md): previews, project trust, attachments and device removal.
- [Legacy identifiers](noyce-cutover.md): names and folders kept for upgrades from 1.x, for maintainers.
- ADRs: [worktree setup recipe](adr-worktree-setup-recipe.md) and [worktree preview ports](ADR-worktree-preview-ports.md).

Detailed design notes, the full specification, the remaining ADRs and dated session records are kept in the maintainers' untracked `localdocs/` tree.
