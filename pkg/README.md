# Package-manager manifests

Draft manifests for Homebrew, Scoop, winget and AUR. They are not published. Replace the `PLACEHOLDER` values with the real release URLs and the SHA-256 values from the release's `SHA256SUMS` before submitting any of them.

| File | Target registry | Future repo |
| :--- | :--- | :--- |
| `homebrew/noyce.rb` | Homebrew tap | `NoyceDev/homebrew-tap` |
| `scoop/noyce.json` | Scoop bucket | `NoyceDev/scoop-bucket` |
| `winget/noyce.yaml` | `microsoft/winget-pkgs` | PR to winget community repo |
| `aur/PKGBUILD` | Arch User Repository | AUR `noyce-bin` package |

Do not submit any of these until:
1. The release is published on `NoyceDev/noyce` with verified SHA-256 checksums.
2. Windows code signing and macOS notarization are done (see `docs/PLATFORMS.md`).
3. The manifests still carry the product description word for word; `web/test/product-description.test.mjs` checks it.

The npm package is separate: `@noycedev/cli` (see `docs/NPM_RELEASE.md`).
