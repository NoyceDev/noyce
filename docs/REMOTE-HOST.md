# Headless Remote Host Setup

Noyce can run on a headless server (Linux, macOS, or Windows) while keeping the daemon bound strictly to `127.0.0.1` (loopback only). Install the `noyce` CLI with `npm install -g @noycedev/cli`.

## 1. Start the daemon

```sh
noyce daemon --headless
```

- `--headless` (or `NOYCE_HEADLESS=1`) opens no windows or tray, turns Remote on by default and shows a paired phone every chat on the host; without it Remote starts off and a phone sees only chats shared from the computer. `noyce doctor --headless` checks the host first.

- Binds only to `127.0.0.1:<port>` (default `41738`; `--port` changes it) and writes the port and local bearer token to `daemon.json` in the Noyce data folder (`~/.noyce`, or `NOYCE_HOME`).
- Session processes (`noyce pty-host`) are owned by the host and continue running across client disconnects or laptop sleep.

## 2. Sign in

Enrollment needs a Noyce account signed in on that machine. Without the app, sign in from the terminal while the daemon runs:

```sh
noyce account login
```

It prints a GitHub sign-in link. Open it on any device (the server needs no browser), sign in, and paste the code the page shows back into the terminal. The code works once, only for that sign-in; paste it within 5 minutes of opening the link. A newer sign-in on the same computer, from the app or the CLI, replaces a waiting one. An account made with an email address signs in with `noyce account login --email you@example.com`, which asks for the password without showing it in a terminal. Git Bash on Windows is not a terminal to programs, so the password would show: run `winpty noyce account login --email ...` there, or use the GitHub sign-in. The session is saved exactly as the app saves it. `noyce account logout` signs out and turns phone access off.

## 3. Explicit headless enrollment

Enrollment is never implicit. Signing in turns nothing on; turn on Remote with an explicit confirmation on the host:

```sh
noyce host enroll --confirm
```

Check host identity, daemon version, capabilities, and paired devices:

```sh
noyce host status
```

## 4. Capabilities before actions

Paired clients query `host_capabilities` (`version`, `platform`, `arch`, `loopback_only`, `headless_ready`, `features`) after handshake and before invoking platform-specific actions.

## 5. Revocation

Revoke a single paired device or disable remote access and disconnect all rooms immediately:

```sh
noyce host revoke --device <device_hex_id>
noyce host revoke
```
