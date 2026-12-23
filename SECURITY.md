# Security Policy

## Reporting a Vulnerability

If you discover a security or privacy issue in Noyce (such as local API authentication bypass, DNS-rebinding exposure, or unredacted sensitive data in local storage), please report it privately rather than opening a public issue:

- **GitHub Private Vulnerability Reporting:** Use the **Report a vulnerability** button under the Security tab of this repository.
- **Email:** security@noyce.dev. Describe the issue and the steps to reproduce it.

We aim to respond within 7 days. Do not use the in-app Report a problem for vulnerabilities: it goes to the general support inbox, not the private channels above.

## Security & Privacy Guarantees

Noyce enforces strict architectural security invariants (see `AGENTS.md`):

1. **Redacted, local-only history:** Chat history is redacted before it is written to the local SQLite store. Source files and raw tool output are not stored. Chat text leaves the machine only through the agent you run, end-to-end encrypted Remote, or a reply from a bot you set up (see the [privacy notice](https://noyce.dev/privacy)). Account sync never includes chat events.
2. **Loopback-only API:** The local HTTP/WebSocket server binds strictly to `127.0.0.1` (never `0.0.0.0`), requires a per-install bearer token (`0600` / user-only ACL), and validates `Host` and `Origin` headers against DNS-rebinding attacks.
3. **Fail-open hooks:** Agent lifecycle hooks (`noyce hook`) allow 50 ms to reach the daemon and 500 ms for an approval answer, and fail open (the agent shows its own prompt) if the daemon is unreachable or slow.
4. **No telemetry:** There is no analytics or phone-home. The only automatic connections are the update manifest check at start-up and every six hours, and a daily download of the public model price list. Turn each off in Settings, or both with `NOYCE_AUTO_UPDATE=0`. Everything else is something you turn on: sign-in, Remote, notifications, exact limits, integrations, or a problem report you send from Settings (logs and device details only if you tick them, redacted first). Run `noyce doctor --network` to inspect every endpoint and whether this install uses it.
5. **Signed updates:** The Windows desktop app installs an update only if its SHA-256 and Ed25519 signature match the key embedded in the build (see [release signing](docs/release-signing.md)).
