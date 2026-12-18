# Headless Remote Host Setup

Noyce can run on a headless server (Linux, macOS, or Windows) while keeping the daemon bound strictly to `127.0.0.1` (loopback only). Install the `noyce` CLI with `npm install -g @noycedev/cli`.

## 1. Start the daemon

```sh
noyce daemon --headless
```

- `--headless` (or `NOYCE_HEADLESS=1`) opens no windows or tray, turns Remote on by default and shows a paired phone every chat on the host; without it Remote starts off and a phone sees only chats shared from the computer. `noyce doctor --headless` checks the host first.

- Binds only to `127.0.0.1:<port>` (default `41738`; `--port` changes it) and writes the port and local bearer token to `daemon.json` in the Noyce data folder (`~/.noyce`, or `NOYCE_HOME`).
- Session processes (`noyce pty-host`) are owned by the host and continue running across client disconnects or laptop sleep.

## 2. Explicit headless enrollment

Enrollment is never implicit. It needs a Noyce account signed in on that machine (Settings > Account in the app) and an explicit confirmation on the host:

```sh
noyce host enroll --confirm
```

Check host identity, daemon version, capabilities, and paired devices:

```sh
noyce host status
```

## 3. Capabilities before actions

Paired clients query `host_capabilities` (`version`, `platform`, `arch`, `loopback_only`, `headless_ready`, `features`) after handshake and before invoking platform-specific actions.

## 4. Revocation

Revoke a single paired device or disable remote access and disconnect all rooms immediately:

```sh
noyce host revoke --device <device_hex_id>
noyce host revoke
```
