# Platform support

Last verified: 2026-12-18 (main after v2.3.2)

What Noyce 2.x verifies per operating system and architecture. Marketing pages, download links and release notes may only claim capabilities marked **Verified** here. "Verified" means a CI job in `.github/workflows` or a documented release check covers it.

## Summary

Reasoning effort and explicit compaction share the Rust launch/host paths on Windows, macOS and Linux. New WSL and SSH chats keep their existing provider defaults because the local model catalog does not establish remote CLI capabilities. WSL-hosted native compact commands use the existing host input transport. SSH sessions and generic terminal agents without a known native control adapter keep controls hidden; use their agent terminal. OpenCode has a native compact command, but its generic terminal launch does not expose structured context controls. No real-agent or physical macOS/Linux verification is implied by unit or browser tests.

Agent habits use the shared Noyce MCP server on all three operating systems. Claude Code and Codex use their existing per-launch Noyce tools connection; Antigravity uses its existing Noyce MCP integration. OpenCode and other terminal agents need an existing user-configured Noyce MCP connection. Without one, habits stay saved but cannot reach that agent. Habits do not add integration entries or change agent configuration files. Clients must consume MCP server instructions; these requests are not enforced. Project matching follows the same folder aliases, subfolders and Git worktree resolution as project trust, with the most specific override winning.

| Platform | CLI and daemon | Desktop package | Signing |
| :--- | :--- | :--- | :--- |
| Windows x64 | Verified (clippy, tests, console e2e) | Verified: Inno Setup wizard `Noyce-Setup.exe` plus zip; CI installs, reinstalls and uninstalls it | Not Authenticode-signed yet (SignPath signing is rolling out) |
| Windows arm64 | Verified: release build, PE machine type and import checks | Verified: Inno Setup wizard `Noyce-Setup-arm64.exe` plus zip, built natively on `windows-11-arm`; CI checks every binary is ARM64 and installs, reinstalls and uninstalls it | Not Authenticode-signed yet (SignPath signing is rolling out) |
| macOS arm64 | Verified: CI archive and packaged smoke | Verified: `Noyce-<version>-arm64.dmg` and `.zip` built in CI | Not signed or notarized |
| macOS x64 | Verified: CI archive and packaged smoke | Verified: `Noyce-<version>-x64.dmg` and `.zip` built in CI | Not signed or notarized |
| Linux x64 (`ubuntu-22.04`) | Verified: CI archive and packaged smoke | Verified: `noyce-desktop_<version>_amd64.deb` and `.zip` built in CI; the Forge config also defines an `.rpm` | None |
| Linux arm64 | Verified: native archive on an arm64 runner | None | None |
| Linux x64 musl | Verified: static binary, packaged smoke | None | None |

Windows (x64 and ARM64) is the only platform whose desktop app installs updates itself. The update manifest carries the two Windows installers only; macOS, Linux, npm, Homebrew and AUR installs are told a new version exists and how to get it (the downloads page, `npm install -g @noycedev/cli@latest`, `brew upgrade noyce` or `yay -S noyce-bin`). A Scoop install runs the Windows setup, so it updates in the app. A standalone CLI (release archive or `noyce.exe`) is pointed at the downloads page.

## Windows (x64 and ARM64)

### Verified
- The Windows on ARM desktop app (Noyce-Setup-arm64.exe) is built natively for ARM64, so it runs without x64 emulation. CI builds it on `windows-11-arm`, checks that every executable in the app is ARM64, and installs, reinstalls and uninstalls it. Its portable zip is `Noyce-win32-arm64-<version>.zip`; `Noyce-v<version>-windows-arm64-cli.zip` holds the command line only.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` on `windows-latest`.
- Console e2e against a real daemon binary (`console e2e (windows-latest)`).
- Desktop packaging with Inno Setup 6 (`apps/desktop/installer/windows/noyce.iss`): a per-user install in `%LOCALAPPDATA%\Programs\Noyce` with no administrator prompt, optional desktop shortcut, start at sign-in and `noyce` on PATH, and an uninstaller in Settings > Apps. CI runs the legacy-install migration test and an install, reinstall and uninstall test on a clean runner.
- In-app updates download the installer, check its SHA-256 and Ed25519 signature, and run it silently (`scripts/check-windows-updater.ps1` covers the flow locally).
- Antigravity data under `GEMINI_HOME` (default `~/.gemini`), Claude Code under `CLAUDE_CONFIG_DIR` or `~/.claude`, and Codex under `CODEX_HOME` or `~/.codex`.
- Process termination through `taskkill /F /T`.

### Known gaps
- Windows installers are not Authenticode-signed yet, so SmartScreen may warn; SignPath signing is rolling out for upcoming releases.
- Media controls in the status bar use the system media sessions through one PowerShell helper that stays open while the player is shown. System media sessions do not offer volume, so OS fallback has no volume slider; connecting Spotify in Settings > Integrations > Spotify enables Spotify Connect playback, volume, devices, queue, and library browsing. With nothing playing, Play starts the Spotify app on this computer and plays there; its window comes to the front.

## WSL on Windows

- Distros come from `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss`. Only running distros are read, and discovery never boots one.
- Agent history under `\\wsl.localhost\<distro>\home\<user>\` (`.claude`, `.codex`, `.gemini/antigravity*`) is ingested, with a slow-poll fallback when the 9P share delivers no events.
- A workspace under `\\wsl.localhost\<distro>` launches as `wsl.exe -d <distro> --cd <linux path> --exec <agent>`. An explicit launch may start a stopped distro after saying so.
- A new chat runs where its folder lives. When the most recent project is in a distro, the new chat screen picks that distro under Runs on, and the folder list shows only that distro's folders. A stopped distro stays picked and starts when you send. A distro that is no longer registered falls back to This computer with no folder chosen.
- Agent CLIs inside a distro are found once per distro (cached for 10 seconds) and every WSL caller uses that result: the distro user's login shell (`-lc`) runs `command -v` for `claude`, `codex`, `agy` and `opencode`, then looks in the folders installers use (`~/.local/bin`, `~/.claude/local`, `~/.bun/bin`, `~/.npm-global/bin`, `~/.gemini/bin`, `~/.opencode/bin`, `~/bin`, `/usr/local/bin`, Homebrew on Linux) and the default nvm Node folder. A Windows program reached through interop (`/mnt/<letter>/...`) does not count. The agent starts by its absolute path. A login PATH that already has its folder, anywhere, is kept as it is, so your own order (pyenv, nvm or asdf shims first) still wins; a folder it lacks is put first, so an npm CLI finds the Node beside it.
- Onboarding, the model list and New chat check each agent inside the distro and name it, with the command to run there. The same scan looks for the terminal agents (OpenCode, Aider, Goose, Cline, Gemini CLI); one installed in the distro is offered for its folders and starts there the same way. A saved CLI profile in a WSL folder runs inside the distro too: its program, by name or Linux path, is found there the same way and starts with the profile's arguments and environment in its folder as a Linux path. A profile that points at a Windows program (`C:\...` or `/mnt/<letter>/...`) is refused for a WSL folder, because that program cannot run inside the distro.
- Known gaps: WSL 1 distros and distros without a `\\wsl.localhost` share are unverified. The Claude hook inside a distro needs `noyce integrate claude` run there; without it, sessions still ingest (fail open).

## SSH machines

- Only POSIX login shells are supported (sh, bash, zsh, dash, ksh). Noyce runs every command on the machine as `sh -lc` through the account's login shell, so the machine needs a POSIX `sh`; without it, Test says so. Sign-in sync to a machine has the same limit.
- A chat runs inside tmux when the machine has it, so the agent keeps running when the connection drops. Without tmux, Noyce asks before it starts the chat, and the agent stops when the connection closes.
- Scheduled tasks need tmux on the machine. Nobody watches a scheduled run, so without tmux the run is refused and shows Failed with the reason.
- A new chat runs where its folder lives. When the most recent project is on a machine, the new chat screen picks that machine and folder under Runs on, and the folder list shows the folders on that machine where you already had a chat. A machine that was removed, or whose last Test did not pass or found no agent, falls back to This computer with no folder chosen.

## Finding agent CLIs

One table in `crates/core/src/agent_cli.rs` names each agent's program, its install folders on each OS and its official install command for each target; every check and message reads it.

- This computer: PATH first, then the install folders for the OS (Windows: `~\.local\bin`, `%APPDATA%\npm`, `%LOCALAPPDATA%\agy\bin`, `~\.gemini\bin`, `~\.opencode\bin`, `~\.bun\bin`, WinGet links, Scoop shims and others; macOS and Linux as for WSL, plus Homebrew), then the default nvm Node folder. A desktop app started from the Dock or a menu, with a short PATH, finds the same CLIs as a terminal. The Antigravity IDE alone does not count as the `agy` CLI.
- The agent starts by its absolute path. PATH keeps your own order when it already has the agent's folder; a folder it lacks is put first. A CLI that is missing is refused before any session host starts, with its name and install command; a host that fails to start reports its own error at once instead of a timeout, and leaves no empty log or trust file behind.
- SSH machines: the machine check runs the same folder and nvm scan in a login shell, and starts the agent by its absolute path, adding its folder first only when the machine's PATH lacks it.
- Setup opens by itself while it was never finished and no agent can start a chat (installed and not signed out) on this computer, in a WSL distro that holds a project, or on an SSH machine; a stopped distro counts as nothing found. A sign-in Noyce cannot read (OpenCode) counts as unknown, never as missing.

## New chat from a repository

New chat can start from a GitHub, GitLab or Bitbucket repository (listed with the profile's sign-in, a saved token, or `gh` for GitHub) or from any clone URL. Noyce clones into `~/noyce/repos/<host>/<owner>/<repo>` (or `$NOYCE_HOME/repos/...`), reuses a clone whose `origin` matches, fetches the chosen branch and gives the chat its own worktree. A token reaches Git only through the child environment, read by a one-command credential helper; it is never in a URL, an argument or `.git/config`. Nothing is reset or pulled, and setup scripts in the repository are not run.

- Windows, macOS and Linux: clones on this computer.
- WSL: clones into the distro's `~/noyce/repos` with the distro's Git; the token crosses through `WSLENV`. The distro must be running.
- SSH machines: clones into `~/noyce/repos/<host>/<owner>/<repo>` on the machine with the machine's Git, or fetches the copy already there, and starts the chat in it. The token from this computer goes to that one clone or fetch over the SSH connection's stdin, read by a one-command credential helper; it is never in an argument, the remote URL or a file on the machine. Pushing from the machine later uses the machine's own Git credentials.

## Workspace terminal shells

The new-terminal menu lists only shells found on the computer, and each project keeps its own default (stored in Noyce's local database). Changing the default leaves open terminals running. Every shell starts interactive so the user's profile loads (nvm, pyenv, PATH changes); Noyce does not activate tool environments itself.

| Platform | Shells offered | How each starts |
| :--- | :--- | :--- |
| Windows | PowerShell (`pwsh`), Windows PowerShell, Command Prompt, Git Bash (found next to `git.exe` or in Program Files, never `System32\bash.exe`), every registered WSL distro | `-NoLogo` for both PowerShells; Git Bash with `--login -i`; a distro with `wsl.exe -d <distro>`, which opens the same folder and runs the distro's default login shell. The default is PowerShell, else Windows PowerShell. |
| Windows, folder in a WSL distro | That distro only | `wsl.exe -d <distro> --cd <linux path>`: the distro's default login shell in the folder. Windows shells cannot open a `\\wsl.localhost` folder reliably (cmd refuses UNC folders), so they are not offered. |
| macOS | Shells in `/etc/shells` that exist, plus `$SHELL` (zsh, bash, fish and others) | `-l`, a login shell, as Terminal.app does. The default is `$SHELL`. |
| Linux | Shells in `/etc/shells` that exist, plus `$SHELL` | Interactive (the terminal is a TTY), so `.bashrc`, `.zshrc` and `config.fish` load. The default is `$SHELL`. |
| Any, chat on an SSH computer | The remote login shell | Runs in the chat's folder on that computer through tmux; the default cannot be changed from Noyce. |

A saved default that is no longer installed falls back to the platform default. Choosing a shell that is missing shows which one and asks for another.

## macOS (arm64 and x64)

### Verified
- Release daemon compilation, clippy, tests and tarball packaging on `macos-15` and `macos-15-intel`.
- Desktop `.dmg` and `.zip` packaging on both runners, and the packaged smoke test of the CLI archive (`scripts/smoke/run-packaged-smoke.mjs`).
- Desktop smoke on both runners (`scripts/smoke/desktop-mac-smoke.mjs`): installs the `.dmg`, launches the app, and checks the menu bar icon, the title bar windowed and in full screen, Report a problem, and adding the `noyce` command to PATH.

### Known gaps
- No code signing or notarization; Gatekeeper blocks the download until the user approves it.
- Media controls in the status bar support Spotify and Apple Music through AppleScript (including `sound volume`); macOS asks once for permission to control each app. Other players and cover art are not shown in OS fallback. Connecting Spotify in Settings > Integrations > Spotify enables Spotify Connect art, devices, queue, and library browsing. With nothing playing, Play starts the Spotify app in the background and plays there. Not yet tested on a Mac.

## Linux (x64 and arm64)

### Verified
- Release daemon builds and tarballs for `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`, and `x86_64-unknown-linux-musl` through the npm release build.
- Clippy, tests, desktop tests under `xvfb-run` and console e2e on `ubuntu-latest`.
- Desktop `.deb` and `.zip` packaging, and the packaged smoke test of the CLI archive, on `ubuntu-22.04` (x64).

### Known gaps
- `.rpm` is configured in Electron Forge but not built in CI.
- Linux arm64 and musl have no desktop package.
- Media controls in the status bar need `playerctl` (MPRIS). Without it the player stays hidden. Cover art is shown only when the player gives a local file, never fetched from the web.


## Running monitor

The Running page (sidebar, or Running in the command palette) shows the whole computer: each chat's background jobs, processes and ports, then Docker containers and Kubernetes pods, then the containers and pods of each saved SSH machine or VM that has had a chat. Each chat's live activity pill shows that chat's jobs. Desktop and encrypted Remote phones get the same page. Snapshots refresh every 10 seconds while the page is open and visible; a failed read says so above the last snapshot, which stays until a read works again. Container ages read as created (or, for pods, started) so many minutes, hours or days ago, next to Docker's own status. There are no process controls, and no command lines, environments or process output are collected or persisted.

Native Windows, macOS and Linux process ancestry uses the existing OS process scan. TCP listeners use `netstat.exe` (IPv4 and IPv6), `lsof`, and `ss`, respectively. PID and socket observations are exact; attribution to a chat is estimated. Only a live Noyce host with a recorded child PID and a matching OS process start time can supply an ancestry root. Detached/reparented children, inaccessible processes, external editor/CLI chats and SSH targets remain unattributed. A reused PID with a conflicting start time is rejected. A process snapshot cannot prove useful work or diagnose a hang. Missing listener tools leave processes visible with an unavailable notice.

A Windows daemon cannot join WSL Linux PIDs to Windows process ancestry. WSL chats report unknown ownership; use `ps` and `ss -ltnp` inside the distribution. A daemon running natively inside Linux uses Linux ancestry normally. No distribution is started by inspection.

Background jobs use explicit agent-log evidence, independently of processes. Claude Code supports `toolUseResult.isAsync` with `backgroundTaskId`, and harness `task-notification` records with task-id/status. Only redacted descriptions and lifecycle timestamps leave the reader; task results are discarded. Codex `task_started`/`task_complete` are turn lifecycle events, not jobs. Inspected Antigravity fixtures expose background model generations but no verified job lifecycle; Antigravity, Codex, OpenCode and generic CLI job status stays unknown. Their Noyce-owned native processes and listeners use the same ancestry path.

Inspection reads at most the trailing 2 MiB of each of two ingested source files for a chat, and at most 200 recent native sessions plus live hosts on Home. Each chat is bounded to 256 jobs and 256 processes. Missing or future timestamps cannot establish a current job. A partial/unreadable source reports incomplete coverage. It never edits agent settings. Running durations are estimated wall-clock time since explicit launch evidence, not CPU time; completed durations from two log timestamps are exact. Jobs silent for 24 hours become unknown, terminal observations clear after one hour, and observations older than seven days clear. Truncation/rotation is reread into a new projection, so removed jobs cannot linger in a cache.

Fresh explicit job completion/failure uses the existing desktop and opt-in phone notification queue, with task output and descriptions excluded. Completion follows the Turn finished toggle; failure follows Needs attention. Existing account, device and push opt-ins still apply. Notifications are deduplicated by conversation, job and terminal observation; stale startup records do not notify.

Hosted turn controls use authenticated loopback requests on every desktop platform. Claude Code backgrounding is available only while its terminal advertises Ctrl+B; native queue presence is read-only. Codex app-server uses turn/steer with the active turn identity. Antigravity ACP initialize currently advertises no steering or background capability, so Send now uses interrupt-and-send; PTY backgrounding requires an explicit native Ctrl+B screen hint. Unknown terminal state remains unknown rather than reporting idle.

Docker and Kubernetes run only while the Running page is open and visible, on Windows, macOS and Linux: `docker ps --no-trunc --format json` and `kubectl get pods -A -o json`, with a 3-second timeout and capped output. Per-chat polls never run them. Docker Desktop, plain `dockerd` and Podman's Docker-compatible `docker` command are read the same way, and `podman ps` is read when there is no `docker` at all, as on SSH machines. On Windows, Docker Desktop's WSL integration is seen through the Windows `docker`, and every running distro is asked as well (a distro is never started for this, and Docker Desktop's own distros are skipped), at the same time as the Windows `docker`: in the user's login shell through `wsl.exe`, so a rootless engine's `DOCKER_HOST` set in their profile applies, with `docker`, or `podman` when the distro has no `docker`. A container the WSL integration shows in a distro too is listed once, as this computer's. Kubernetes reads `kubectl config current-context` first, so the page names the cluster it shows and says so in plain words when none is set, then lists pods with that context pinned as one `--context=<name>` argument. To show another cluster, switch with `kubectl config use-context <name>` or start Noyce with `KUBECONFIG` pointing elsewhere; Noyce never changes `~/.kube/config` or the environment. Container names, images and failure notices pass through `core::redact`; container command lines, pod environment variables, secrets and logs are never read. A reading is `exact` when the CLI answers and `unknown` with a plain-words notice when `docker` or `kubectl` is missing, not running, not allowed, unreachable or slow; it is never shown as zero.

On SSH machines and VMs, every saved machine that has had a chat is read while the page is open, with one `ssh` command over the shared connection: `docker ps --no-trunc --format json` (or `podman ps` when the machine has no `docker`) and `kubectl get pods -A -o json` in that machine's own current context, each bounded by `timeout 3` where the machine has it and 12 seconds in all. Machines are read in the background, so this computer's snapshot never waits for one: a reply carries each machine's last read and when it was taken, a machine whose first read has not answered yet says it is still being checked, and a reachable machine is read again with the next poll. Each machine fails open on its own: one that is off, unreachable, slow or missing a tool says so in plain words under its name and is never shown as empty. One that cannot be reached is tried again after 30 seconds, doubling up to 5 minutes, instead of on every poll. The output is parsed in `core::containers` like this computer's. Agent processes and ports on a machine are not attributed to chats (the gap stays): check them there with `ps` and `ss -ltnp`.

Stop is offered for a container only while it runs and only when its Compose, Dev Containers or Supabase CLI label names a folder inside one of the user's projects (a project root or a chat folder, never a home or drive root). A WSL share and the same folder seen through `/mnt/<drive>` count as one folder. Kubernetes nodes and pods (Docker Desktop, kind, minikube, k3d) and Docker Desktop's own containers are never stoppable, nor is anything started by hand or by another tool, because Noyce cannot tell whether something else depends on it. On an SSH machine the projects are the folders its chats ran in, and Stop runs `docker stop --time 10` (or `podman stop`) there. The daemon checks the rule again against a fresh snapshot before it runs `docker stop --time 10` (or `podman stop`, with the same tool and login shell the snapshot used), after a confirmation; phones and browsers over Remote get the same rule and confirmation, as they get the same snapshot. Pods are read only: deleting one either has its controller start a replacement or loses it for good, and the cluster may be shared.

## Notifications, logs and background processes

- **Desktop notifications (Windows, macOS, Linux):** The desktop app collects pending notifications from the daemon on its 5-second poll (`POST /api/v1/notifications/claim`) and shows them with Electron's own notifications, the same way on all three systems. Which events notify is unchanged and still follows the notification settings. When no desktop app has asked for 15 seconds (CLI-only or headless use), macOS shows them through `osascript` and Linux through `notify-send`, with the text passed as separate arguments and never as script; the helper is waited for and gets no input or output. Windows has no such helper: there notifications need the desktop app, and pending ones expire after two minutes.
- **Daemon log:** The daemon writes its own lines to `logs/daemon.log` in the data folder (Noyce's crates at info level, other libraries only when they warn), and moves it to `daemon.previous.log` at 2 MB. It never logs chat content or tokens. The desktop app starts the daemon with no output attached, so nothing else writes into that file. The desktop app writes its own lines to `logs/desktop.log` in the same folder. Report a problem sends the daemon's logs first, then the desktop log and the rest, leaves out Chromium cache messages from older logs and says how much it left out.
- **Working folders:** The daemon and every session host move into the data folder when they start, after making their path arguments absolute, so neither holds the folder they were started from (a terminal's folder, or the install folder that shortcuts use). Agents still start in their project folder. `adb` and the server it starts run from adb's own folder. On Windows, Noyce makes every handle it inherited non-inheritable at start, so a long-lived program it starts (such as the adb server) never keeps its caller's pipes open.
- **Git:** Every git command Noyce runs in a project passes `core.fsmonitor=false`, `gc.autoDetach=false` and `maintenance.autoDetach=false`, so no git background process keeps a project or worktree folder in use.
- **`noyce doctor` device check:** Runs `adb version` and counts devices only when an adb server is already listening (asked over adb's loopback port, `ANDROID_ADB_SERVER_PORT` or 5037). It never starts one; otherwise it says "adb server not running; open the Device pane to start it".

## Device pane (Android and iOS Simulator)

- **Android (Windows, macOS, Linux):** Uses `adb` from PATH, or else from `platform-tools` in `ANDROID_HOME`, `ANDROID_SDK_ROOT` or the Android Studio default SDK folder (`%LOCALAPPDATA%\Android\Sdk`, `~/Library/Android/sdk`, `~/Android/Sdk`), for device discovery (USB, emulator, `host:port` Wi-Fi, and mDNS wireless debugging serials), screenshot fallback, `uiautomator` compact UI tree, input, APK install/launch, and logcat crash detection. Local desktop/console sessions stream H.264 video via the bundled `scrcpy-server` v3.1 (WebCodecs) and fall back automatically to screenshot polling if the encoder is unavailable, the stream stalls (> 3s), or the viewer is on Remote.
- **iOS Simulator (macOS only):** Uses `xcrun simctl` for simulator discovery, boot/shutdown, screenshots, `.app` install, launch/terminate, and logs. Touch input and UI tree inspection require `idb` (`brew install facebook/fb/idb-companion && pip install fb-idb`); without `idb`, iOS is view, launch, and logs only. On Windows and Linux, Noyce reports iOS Simulator as unsupported and points to a paired Mac host over Remote.
- **Remote (phone or browser):** The Device pane shows the screen and takes screenshots only; the daemon refuses every other device command from a paired Remote client, so touch, logs, UI tree, app launch and setup are hidden there with a plain-words note.
- **Known limits:** `FLAG_SECURE` screens capture black on Android; Flutter (without semantics), games, WebGL, and custom canvas views expose minimal UI trees so agents fall back to screenshots; Wi-Fi adb reconnects automatically up to 3 attempts; real iPhones are out of scope for v1.

## Browser pane and headless Playwright fallback

- **Desktop & headless parity (Windows, macOS, Linux):** Noyce Desktop isolates browser cookies and site storage per unified profile via Electron `persist:noyce-profile-<id>` partitions. When no Desktop chat pane claims an agent `browser_agent` action within 1.5 seconds (for example on Remote/Phone, CLI `noyce browser`, or background bots), the daemon runs the request via Node + Playwright headless Chromium (`<NOYCE_HOME>/profiles/<id>/browser-data/`), supporting all 12 actions plus console error and failed fetch/XHR logging. Sets `NOYCE_HEADLESS_BROWSER=0` to require a visible Desktop pane, or `NOYCE_HEADLESS=1` to skip waiting for Desktop. Requires Node plus Playwright/Chromium (falls back to system Chrome or Edge when `playwright-core` is present).

## Headless Linux / BYOVM

- **Sign-in sync (Settings > Machines):** keeps Claude Code (`.credentials.json` in `CLAUDE_CONFIG_DIR` or `~/.claude`), Codex (`auth.json` in `CODEX_HOME` or `~/.codex`), and OpenCode (`opencode/auth.json` in `XDG_DATA_HOME` or `~/.local/share`) sign-ins the same across Noyce hosts on one account (end-to-end encrypted, see `remote-threat-model.md`), on SSH machines (over SSH, POSIX shells only) and, on Windows, in WSL distros (the same scripts through `wsl.exe -d <distro> --exec sh -lc`, offered for each running distro that holds a project or has an agent CLI; a stopped distro is never started for this and syncs when it next runs). An SSH machine whose address (host, user or port) is changed after sync was turned on for it is turned off, with a note to turn it on again on this computer, so its sign-in never replaces this computer's and this computer's never goes to a machine nobody picked. Fallbacks: on macOS, Claude Code keeps its sign-in in the Keychain, which Noyce does not read or write, so Claude Code is not synced to or from a Mac (use the long-lived `claude setup-token` token there); Antigravity keeps its sign-in in the system keyring on every platform, so it is not synced (sign in on each machine with `agy login`, or `agy login --no-browser` over SSH); Codex set to `cli_auth_credentials_store = "keyring"` or `"auto"` keeps no `auth.json` and is not synced on that machine. Settings says so for each agent.
- **Headless daemon (`noyce daemon --headless`):** Binds strictly to `127.0.0.1` without opening X11/Wayland/tray windows (`NOYCE_HEADLESS=1` supported) and exits cleanly on `SIGINT` or `SIGTERM`. Paired Remote clients communicate over outbound TLS WebSockets (`wss://`) with 30s heartbeat pings and bounded exponential backoff reconnect (`1s` to `30s`).
- **Linux headless secret fallback (`0600`):** When no D-Bus Secret Service (`DBUS_SESSION_BUS_ADDRESS` unset) or keyring is reachable on Linux, secrets fall back cleanly to owner-only `0600` private files under `<NOYCE_HOME>/secrets/` (`0700` parent directory; group/world-readable files and symlinks are refused).
- **macOS secret fallback (`0600`):** `security -i` takes at most 4095 bytes a line, so a secret over about 2,000 bytes (a service-account JSON file, for example) cannot go into the Keychain on stdin. Noyce keeps it in the same owner-only `0600` file store under `<NOYCE_HOME>/secrets/` instead, and does the same for a secret the Keychain reads back as hex (one with unprintable bytes). Every Keychain save is read back, so a failed add is reported even when `security` exits 0.
- **Onboarding, bundles, and packaging:** `noyce doctor --headless` checks `>= 2 GiB` free disk, `git`, `ssh`, available RAM, and the active secret backend; `noyce remote pair` prints the pairing URL and a terminal QR code; `noyce profile export` / `import` transfer PBKDF2-HMAC-SHA256 + AES-256-GCM passphrase-encrypted profiles and secrets. See `deploy/noyce.service` (systemd), `deploy/Dockerfile.headless`, and `linux-aarch64` CI verification on ARM64 Linux.
- **Autonomy & safety guards:** Worktree creation and opt-in repository auto-cloning enforce `>= 2 GiB` free disk; crashed/rebooted `pty-host` sessions in headless mode transition to `interrupted` with a push-eligible Resume notice rather than blindly re-running commands.
