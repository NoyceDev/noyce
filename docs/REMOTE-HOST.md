# Headless Remote Host Setup

Gnomcode can run on a headless server (Linux, macOS, or Windows) while keeping the daemon bound strictly to `127.0.0.1` (loopback only).

## 1. Start the daemon

```sh
gnomcode daemon
```

- Binds only to `127.0.0.1:<port>` (default `41738`) and writes the local bearer token to `$GNOMCODE_HOME/daemon.json`.
- Session processes (`gnomcode pty-host`) are owned by the host and continue running across client disconnects or laptop sleep.

## 2. Explicit headless enrollment

Enrollment is never implicit. Confirm remote access explicitly on the host:

```sh
gnomcode host enroll --confirm
```

Check host identity, daemon version, capabilities, and paired devices:

```sh
gnomcode host status
```

## 3. Capabilities before actions

Paired clients query `host_capabilities` (`version`, `platform`, `arch`, `loopback_only`, `headless_ready`, `features`) after handshake and before invoking platform-specific actions.

## 4. Revocation

Revoke a single paired device or disable remote access and disconnect all rooms immediately:

```sh
gnomcode host revoke --device <device_hex_id>
gnomcode host revoke
```
