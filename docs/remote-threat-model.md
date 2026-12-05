# Remote pairing threat model

Status: design analysis of the implemented Remote. An independent security review of the full protocol and implementation has not been done and remains required before Remote is described as hardened.

## Assets and trust boundaries

Conversation content, approvals, device credentials, and session controls are sensitive. The local daemon and paired phone are endpoints. The relay and network are untrusted and may observe room identifiers, timing, frame sizes, and connection metadata. The relay must never receive plaintext, private keys, or bearer credentials.

## Threats and required controls

- **Active interception:** The relay can swap public keys. Every connection uses fresh ephemeral X25519 keys, and the channel keys are derived from the room, both public keys and the shared secret. Account-linked devices are admitted only if they are listed under the desktop's own account, the user gave native consent on that desktop, and the device has not been revoked. A device that reconnects must also present an HMAC proof computed from a secret saved on both ends, so a substituted key cannot resume a trusted session. No sensitive data is sent and no command is accepted before the desktop admits the device.
- **Impersonation and replay:** Generate fresh ephemeral keys and room identifiers using a cryptographic random source. Bind roles, protocol version, room, and both public keys into key derivation and confirmation. Use separate directional keys and authenticated sequence numbers; reject duplicates, reordering, and exhausted counters.
- **Nonce reuse:** Each direction needs an independent key and a unique nonce for every encrypted frame. Restarting or reconnecting must create fresh keys or persist counters safely.
- **Relay abuse:** Limit room membership and frame sizes, expire unused rooms, and bound memory. A relay must forward opaque frames only; it must not authorize commands or expose credentials.
- **Revocation and expiry:** Removing a device, turning off account access or removing the desktop must close active connections, erase ephemeral key material, invalidate room state, and prevent old frames or reconnects from restoring access. A device that has not connected for 90 days loses its trust. Anyone who can sign in to the account can reach an enabled host, so account security is part of this model; disabling account access on the host cuts off every device at once.
- **Unauthorized actions:** Remote capabilities must be explicitly allowlisted. Arbitrary shell input, unrestricted file access, destructive actions, and permission escalation are excluded. Approval requests require a genuine pending request and the user's explicit decision.
- **Approval answers:** A paired phone can answer a pending request from a supported provider. A decision names one random request id and expires if the request stops waiting. One-shot approval is the fallback. A provider can explicitly offer a session approval for a fully displayable command and working directory. Noyce sends the native answer to that request and the provider owns repeat matching. Ending the hosted agent process revokes its native cache. Network approvals and additional permissions are excluded from this choice. Scope and summary stay in memory, inside the authenticated loopback or encrypted channel. A compromised paired device can answer a request actually raised by the provider.
- **Local compromise:** Pairing secrets and tokens must not appear in logs, URLs, process arguments, or unprotected files. Local access controls remain necessary; E2EE does not protect a compromised endpoint.

## Verification required before enabling

Tests must cover both peers, transcript mismatch, wrong proof, replay and reordering, tampering, nonce uniqueness, expired pairing, disconnect and reconnect, revocation, oversized frames, and forbidden actions. An independent security review must assess the complete protocol and implementation. The app must show the real connection state rather than assume a link is up.
