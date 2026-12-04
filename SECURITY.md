# Security Policy

## Reporting a Vulnerability

If you discover a security or privacy issue in Noyce (such as local API authentication bypass, DNS-rebinding exposure, or unredacted sensitive data in local storage), please report it privately rather than opening a public issue:

- **GitHub Private Vulnerability Reporting:** Use the **Report a vulnerability** button under the Security tab of this repository.
- **Email:** security@noyce.dev. Describe the issue and the steps to reproduce it.

We aim to respond within 7 days.

## Security & Privacy Guarantees

Noyce enforces strict architectural security invariants (see `AGENTS.md`):

1. **Redacted, local-only history:** Chat history is redacted before it is written to the local SQLite store. Source files and raw tool output are not stored. Chat content leaves the machine only end-to-end encrypted over Remote (see the [privacy notice](https://noyce.dev/privacy)).
2. **Loopback-only API:** The local HTTP/WebSocket server binds strictly to `127.0.0.1` (never `0.0.0.0`), requires a per-install bearer token (`0600` / user-only ACL), and validates `Host` and `Origin` headers against DNS-rebinding attacks.
3. **Fail-open hooks:** Agent lifecycle hooks (`noyce hook`) enforce a strict 50 ms IPC timeout and fail open if the daemon is unreachable.
4. **No telemetry:** Outbound network calls are off by default, apart from the update manifest check at start-up and every six hours (turn it off in Settings or with `NOYCE_AUTO_UPDATE=0`). Run `noyce doctor --network` to inspect every configured endpoint.
