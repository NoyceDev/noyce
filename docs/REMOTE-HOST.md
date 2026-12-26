# Headless Remote Host Setup

Noyce can run on a headless server (Linux, macOS, or Windows) while keeping the daemon bound strictly to `127.0.0.1` (loopback only). No network port is opened; phones connect through the end-to-end encrypted relay.

## One-button setup from Settings > Machines

If the server is already added as an SSH machine in Settings > Machines, select **Always on from your phone** on its card. Noyce inspects the machine and shows a single confirmation listing every step before making any change:

1. **Install the matching Noyce version** (matching this desktop) from the release archive, verified against `SHA256SUMS-v<version>.txt` (falling back to `npm install -g @noycedev/cli@<version>` only when `curl` or a SHA-256 tool is unavailable), or keep the existing binary when the exact version is already installed.
2. **Configure a background service** for `noyce daemon --headless` bound to `127.0.0.1` only:
   - Linux: `~/.config/systemd/user/noyce.service` plus `loginctl enable-linger` so it survives logouts and reboots.
   - macOS: `~/Library/LaunchAgents/dev.noyce.headless.plist` loaded with `launchctl`.
   - Windows: Scheduled Task `NoyceHeadlessDaemon` (`schtasks`).
   - Fallback when no native service manager is available: detached `tmux` session `noyce-headless` (survives SSH disconnects and logouts, not reboots).
3. **Sign the machine in without a browser**: the remote daemon starts its own out-of-band PKCE OAuth flow (`noyce.dev/auth/cli`, same mechanism as `noyce account login`). Open the link in your browser and paste the one-time code back into the card within 5 minutes; the code is sent over SSH stdin and the desktop's own session token is never copied.
4. **Enroll for Remote** (`noyce host enroll --confirm`) so your phone reaches the machine directly while your computer is off.
5. **Optional agent sign-in sync**: opt in during the same confirmation to enable sign-in sync for that SSH machine (backups are kept as `.noyce-backup` before replacing any sign-in file).

The card reports the live **Always on** status (running, version, service type, and last seen), offers **Refresh status**, and provides **Turn off** to revoke Remote, sign out the remote daemon, stop and remove the service, and remove the Noyce binary if Noyce installed it (leaving repositories and chats untouched).

## Manual setup from the server terminal

You can also install and enroll a headless host directly in a terminal on that machine. Install the `noyce` CLI with `npm install -g @noycedev/cli` or the verified release installer (`install.sh`).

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

## 5. After a lost device

When you used **Remove a device everywhere** for a lost phone or computer, the host signs out and disconnects every device. Sign in again with `noyce account login`. From then on being signed in is not enough: each phone or browser waits until you let it in on this host.

`noyce host status` lists the devices that wait, each with a code. Compare it with the code on the screen of the device in your hand, then let that one in:

```sh
noyce host let-in <code>
```

A phone or computer that reads Jake can also say yes, in Settings under **Lost a device?**, so you do not have to log in to the host for that. It counts when the host reads Jake too and knew that device before the loss; otherwise let the device in at the host.

A host that cannot reach your account closes Remote after 60 minutes, and after 15 minutes once a device was removed as lost, because it cannot know whether another one was. It opens again by itself when the account answers.

## 6. Revocation

Revoke a single paired device or disable remote access and disconnect all rooms immediately:

```sh
noyce host revoke --device <device_hex_id>
noyce host revoke
```
