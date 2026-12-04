# Package-manager manifests

Pre-release stubs for Homebrew, Scoop, winget, and AUR. Replace `PLACEHOLDER` values with real release URLs and checksums from the first signed public release.

| File | Target registry | Future repo |
| :--- | :--- | :--- |
| `homebrew/noyce.rb` | Homebrew tap | `NoyceDev/homebrew-tap` |
| `scoop/noyce.json` | Scoop bucket | `NoyceDev/scoop-bucket` |
| `winget/noyce.yaml` | `microsoft/winget-pkgs` | PR to winget community repo |
| `aur/PKGBUILD` | Arch User Repository | AUR `noyce-bin` package |

**Do not submit any of these until:**
1. Releases are published on the public `NoyceDev/noyce` repository.
2. A signed v1.0 release exists with verified SHA-256 checksums.
3. Code-signing (Windows) and notarization (macOS) are complete.
4. Release inputs use the Apache-2.0 LICENSE.

## Verified name availability (2026-10-28)

- npm: `noyce@0.0.1` is published; `@noyce` org exists.
- Homebrew `formulae.brew.sh`: no existing `noyce` formula.
- Scoop (ScoopInstaller/Main, ScoopInstaller/Extras, ScoopInstaller/Versions): no existing `noyce` entry.
- winget (`microsoft/winget-pkgs`): no existing `NoyceDev.Noyce` or `noyce` identifier.
- AUR (`aur.archlinux.org`): no existing `noyce` or `noyce-bin` package.

All four package-manager names appear available as of the date above.
