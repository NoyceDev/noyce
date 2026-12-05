---
name: cross-platform-review
description: >-
  Checklist to review any code touching filesystems, paths, processes, IPC,
  window focus, system tray, notifications, or autostart across Windows, macOS,
  and Linux (X11 + Wayland + WSL). Run before merging changes in crates/platform,
  crates/ingest, crates/daemon, or apps/desktop.
---

# Cross-Platform Review Checklist

Run through every item below before finishing any change that touches OS behavior (`crates/platform`, `crates/ingest`, `crates/daemon`, or `apps/desktop`).

## 1. Paths & Filesystem (`crates/platform`, `crates/ingest`)
- [ ] Zero hardcoded `/` or `\` separators; uses `Path`/`PathBuf` and `platform::paths`.
- [ ] Respects env overrides: `NOYCE_HOME`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`.
- [ ] **Windows shared reads:** log files opened with `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`; file handles closed immediately after reading to EOF.
- [ ] **File identity:** `(dev, inode)` on Unix; volume serial + 64-bit file index on Windows.
- [ ] **Line endings:** parsers accept both `\n` and `\r\n`.
- [ ] **Linux inotify:** handles `IN_Q_OVERFLOW` and `max_user_watches` exhaustion by falling back to the reconciler/poller and surfacing a warning in `noyce doctor`.
- [ ] **WSL:** Windows daemon discovers running distros and reads `\\wsl.localhost\<distro>\home\*` roots, polling them (since `ReadDirectoryChangesW` does not cross 9P reliably). Discovery never boots a distro.

## 2. Processes, IPC & Security (`crates/platform`, `crates/daemon`)
- [ ] Hooks reach the daemon over the loopback HTTP API, using the port and bearer token in `daemon.json` (50 ms connect budget); no other IPC channel is added without a design note.
- [ ] `daemon.json` bearer token file sets `0600` on Unix and user-only ACL on Windows.
- [ ] HTTP/WS binds strictly to `127.0.0.1` and validates `Host` and `Origin`.
- [ ] Process signals: uses `SIGINT` on Unix; on Windows never calls `TerminateProcess` without explicit user confirmation, and never kills IDE host processes (`Code.exe`, `Cursor.exe`, `Antigravity.exe`).

## 3. Tray, Notifications & Window Focus (`crates/platform`, `apps/desktop`)
- [ ] **Linux tray (SNI/AppIndicator):** does not rely on left-click popover events (unsupported on AppIndicator); provides a context menu item ("Open Noyce").
- [ ] **Wayland window focus:** uses `wmctrl` where available and degrades gracefully, with a clear message rather than a silent failure, on compositors where it cannot focus a window (pure Wayland).
- [ ] **`unsafe` blocks:** confined to `crates/platform` with `#![allow(unsafe_code)]` at module scope and a `// SAFETY:` comment on every block.
