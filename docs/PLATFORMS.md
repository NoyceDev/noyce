# Platform support

What Noyce 2.0 verifies per operating system and architecture. Marketing pages, download links and release notes may only claim capabilities marked **Verified** here. "Verified" means a CI job in `.github/workflows` or a documented release check covers it; none of this is physical-device or provider acceptance.

## Summary

| Platform | CLI and daemon | Desktop package | Live runtime acceptance | Signing |
| :--- | :--- | :--- | :--- | :--- |
| Windows x64 | Verified (clippy, tests, console e2e) | Verified: Inno Setup wizard `Noyce-Setup.exe` plus zip; CI installs, reinstalls and uninstalls it | Partial: console e2e and local installer checks; clean VM runs pending | Not Authenticode-signed |
| Windows arm64 | Verified: release build, PE machine type and import checks | None | Not verified | Not signed |
| macOS arm64 | Verified: CI archive and packaged smoke | Verified: `.dmg` and `.zip` built in CI | Not verified on a live device | Not signed or notarized |
| macOS x64 | Verified: CI archive and packaged smoke | Verified: `.dmg` and `.zip` built in CI | Not verified on a live device | Not signed or notarized |
| Linux x64 (`ubuntu-22.04`) | Verified: CI archive and packaged smoke | Verified: `.deb` and `.zip` built in CI; the Forge config also defines an `.rpm` | Not verified on X11 or Wayland desktops | None |
| Linux arm64 | Verified: native archive on an arm64 runner | None | Not verified | None |
| Linux x64 musl | Verified: static binary, packaged smoke | None | Not verified | None |

Windows x64 is the only platform whose desktop app installs updates itself. The update manifest carries a Windows installer only; macOS, Linux and npm installs are told a new version exists and how to get it.

## Windows (x64)

### Verified
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` on `windows-latest`.
- Console e2e against a real daemon binary (`console e2e (windows-latest)`).
- Desktop packaging with Inno Setup 6 (`apps/desktop/installer/windows/noyce.iss`): a per-user install in `%LOCALAPPDATA%\Programs\Noyce` with no administrator prompt, optional desktop shortcut, start at sign-in and `noyce` on PATH, and an uninstaller in Settings > Apps. CI runs the legacy-install migration test and an install, reinstall and uninstall test on a clean runner.
- In-app updates download the installer, check its SHA-256 and Ed25519 signature, and run it silently (`scripts/check-windows-updater.ps1` covers the flow locally).
- Antigravity data under `GEMINI_HOME` (default `~/.gemini`), Claude Code under `CLAUDE_CONFIG_DIR` or `~/.claude`, and Codex under `CODEX_HOME` or `~/.codex`.
- Process termination through `taskkill /F /T`.

### Known gaps
- No Authenticode signature, so SmartScreen may warn.
- Clean install, upgrade, reboot persistence and uninstall have been exercised on CI runners, not on a disposable desktop VM.
- Win32 `SetThreadExecutionState` keep-awake is unit-tested through a mock backend; real hardware sleep prevention is unverified.
- Windows ARM64 is CLI only; the desktop installer targets x64.

## WSL on Windows

Implemented; interactive acceptance on real distros is limited.
- Distros come from `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss`. Only running distros are read, and discovery never boots one.
- Agent history under `\\wsl.localhost\<distro>\home\<user>\` (`.claude`, `.codex`, `.gemini/antigravity*`) is ingested, with a slow-poll fallback when the 9P share delivers no events.
- A workspace under `\\wsl.localhost\<distro>` launches as `wsl.exe -d <distro> --cd <linux path> --exec <agent>`. An explicit launch may start a stopped distro after saying so.
- Onboarding checks each agent inside the distro and names it, with the command to run there.
- Known gaps: WSL 1 distros and distros without a `\\wsl.localhost` share are unverified. The Claude hook inside a distro needs `noyce integrate claude` run there; without it, sessions still ingest (fail open).

## macOS (arm64 and x64)

### Verified
- Release daemon compilation, clippy, tests and tarball packaging on `macos-15` and `macos-15-intel`.
- Desktop `.dmg` and `.zip` packaging on both runners, and the packaged smoke test of the CLI archive (`scripts/smoke/run-packaged-smoke.mjs`).

### Known gaps
- No code signing or notarization; Gatekeeper blocks the download until the user approves it.
- Packaged app launch, tray menu, notifications, `osascript` window focus and `caffeinate` sleep inhibition are unverified on a live Mac.
- Antigravity data directories on macOS (`~/Library/Application Support/Antigravity` and `~/.gemini`) are unverified on a device.

## Linux (x64 and arm64)

### Verified
- Release daemon builds and tarballs for `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`, and `x86_64-unknown-linux-musl` through the npm release build.
- Clippy, tests, desktop tests under `xvfb-run` and console e2e on `ubuntu-latest`.
- Desktop `.deb` and `.zip` packaging, and the packaged smoke test of the CLI archive, on `ubuntu-22.04` (x64).

### Known gaps
- `.rpm` is configured in Electron Forge but not built in CI.
- `.deb` install and uninstall and packaged launch on live X11 and Wayland desktops are unverified.
- `systemd-inhibit` sleep inhibition, `wmctrl` window focus (not available on pure Wayland compositors), notifications and tray behavior across GNOME and KDE are unverified.
- Antigravity directories on Linux (`~/.config/Antigravity` and `~/.gemini`) are unverified on a device.
- Linux arm64 and musl have no desktop package.
