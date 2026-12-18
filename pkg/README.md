# Package-manager manifests

The Homebrew formula and the Scoop manifest are live. `scripts/release/package-managers.mjs` generates them for each release (see the `cut-release` skill) and they are published to their own repositories:

| Package | Repository | Install |
| :--- | :--- | :--- |
| Homebrew formula (the CLI, from the release archives) | `NoyceDev/homebrew-noyce` (`Formula/noyce.rb`) | `brew install noycedev/noyce/noyce` |
| Scoop manifest (runs `Noyce-Setup.exe` silently) | `NoyceDev/scoop-noyce` (`bucket/noyce.json`) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`, then `scoop install noyce` |

The winget and AUR files here are unpublished drafts:

| File | Target registry |
| :--- | :--- |
| `winget/noyce.yaml` | `microsoft/winget-pkgs` (PR to the winget community repo) |
| `aur/PKGBUILD` | Arch User Repository (`noyce-bin` package) |

Replace the `PLACEHOLDER` values with the real release URLs and the SHA-256 values from the release's `SHA256SUMS`. Do not submit either draft until:
1. The release is published on `NoyceDev/noyce` with verified SHA-256 checksums.
2. Windows code signing and macOS notarization are done (see `docs/PLATFORMS.md`).
3. The manifests still carry the product description word for word; `web/test/product-description.test.mjs` checks it.

How each install updates, as Settings > About shows it (`update_method_for` in `crates/daemon/src/update.rs`):

| Install | Update |
| :--- | :--- |
| Homebrew (`Cellar/noyce/` in the binary's real path) | `brew upgrade noyce` |
| Scoop | It runs `Noyce-Setup.exe`, so the desktop app updates itself |
| AUR (`/usr/lib/noyce-bin/noyce`) | `yay -S noyce-bin` |
| npm | `npm install -g @noycedev/cli@latest` |

The npm package is separate: `@noycedev/cli` (see `docs/NPM_RELEASE.md`).
