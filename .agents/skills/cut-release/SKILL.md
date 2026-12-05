---
name: cut-release
description: >-
  End-to-end automated release procedure for Noyce: lockstep version bumping across
  all crates, web app, npm shims, installers, and download portals, followed by binary
  compilation, packaging, and tagging.
---

# Cut a Noyce Release

Follow this runbook when cutting any release (`docs/SPEC.md` §6).

> **Deferred launch mode (current default):** Until Wahaj says otherwise, only build the **Windows desktop setup** and **Android APK** (skip macOS/Linux/other platform packages to save time), incrementing the `1.x.x` patch version. Always sign the Android APK with the consistent release keystore (`mobile/android/app/gnomcode-release.jks`, referenced by `mobile/android/gnomcode-release.properties`) so it updates in-place instead of reinstalling. After building, copy the APK to Google Drive, install the updated Windows desktop setup, and deploy `web/` to Vercel.

## Automated Version Synchronization

Noyce maintains synchronized versions across 8 files in the repository. Instead of manual editing, run the automated version bumper:

```sh
# Explicit version:
node .agents/skills/cut-release/scripts/bump-version.mjs 1.1.2

# Or automatic semver increments:
node .agents/skills/cut-release/scripts/bump-version.mjs patch
node .agents/skills/cut-release/scripts/bump-version.mjs minor
node .agents/skills/cut-release/scripts/bump-version.mjs major
```

### Files Synchronized Automatically:
| File | What Gets Updated |
| :--- | :--- |
| `Cargo.toml` | `[workspace.package] version = "X.Y.Z"` |
| `web/package.json` | `"version": "X.Y.Z"` |
| `npm/package.json` | `"version": "X.Y.Z"` |
| `npm/noyce/package.json` | `"version": "X.Y.Z"` |
| `scripts/install.ps1` | `Noyce-vX.Y.Z-windows-$Arch.zip` download URL and installation completion banner |
| `web/public/downloads/install.ps1` | Direct mirror of `scripts/install.ps1` |
| `web/app/downloads/page.tsx` | UI badge `Production Release • vX.Y.Z` and zip download href |
| `mobile/package.json` | `"version": "X.Y.Z"`; the Android app's `versionName` and `versionCode` (`major*10000+minor*100+patch`) derive from it |
| `apps/tray/src-tauri/tauri.conf.json` | `"version": "X.Y.Z"` (when present) |

---

## Automated Packaging Pipeline (Windows)

To compile release binaries, build the standalone installer with uninstaller, package the release zip, and verify the web build:

The script refuses to build unless `NOYCE_UPDATE_PUBLIC_KEY` is set to the 64-hex release public key (see `docs/release-signing.md`).

Requires Python 3 for the existing cross-platform archive/checksum packager. `CARGO_TARGET_DIR` is honored when locating and embedding the Rust executable.

```powershell
powershell -ExecutionPolicy Bypass -File .agents/skills/cut-release/scripts/package-release.ps1
```

Or via npm:
```sh
npm run --prefix web release-pack
```

This runs:
1. `cargo.exe build -p noyce --release` (native 64-bit binary).
2. Copies `target/release/noyce.exe` -> `web/public/downloads/noyce.exe`.
3. `npm run make:windows` in `apps/desktop` packages the Electron app and compiles the Inno Setup 6 wizard (`apps/desktop/installer/windows/noyce.iss`, version from `apps/desktop/package.json`) -> `web/public/downloads/Noyce-Setup.exe`, then runs the migration test and a sandboxed install, reinstall and uninstall (`installer/windows/test-*.ps1`). Needs Inno Setup 6: install it, or set `INNO_SETUP_COMPILER` to `ISCC.exe`.
4. `Compress-Archive` generates `web/public/downloads/Noyce-vX.Y.Z-windows-x64.zip`.
5. `npm run build --prefix web` rebuilds Next.js static assets with the updated download routes.

---

## Release Checklist

1. **Preconditions**:
   - Clean working tree (`git status`).
   - Run the [`rust-quality-gate`](../rust-quality-gate/SKILL.md) skill (`cargo test --workspace`, `cargo fmt --check`).

2. **Bump & Package**:
   ```sh
   node .agents/skills/cut-release/scripts/bump-version.mjs <new-version>
   powershell -ExecutionPolicy Bypass -File .agents/skills/cut-release/scripts/package-release.ps1
   ```

3. **Changelog & Notices**:
   - Update `CHANGELOG.md` with Conventional Commits.
   - Bundle third-party notices (`cargo about generate about.hbs > dist/THIRD_PARTY_NOTICES.html`).

4. **Commit & Tag** (never commit or push straight to `main` — branch, PR, merge, same as any other change):
   ```sh
   git checkout -b chore/vX.Y.Z-release
   git add -A
   git commit -m "chore(release): vX.Y.Z"
   git push origin chore/vX.Y.Z-release
   gh pr create --base main --title "chore(release): vX.Y.Z" --body "..."
   # once CI is green:
   gh pr merge --squash --delete-branch=false
   git checkout main && git pull --ff-only origin main
   git tag -a vX.Y.Z -m "Noyce vX.Y.Z"
   git push origin vX.Y.Z
   ```

5. **Post-Release Verification (Windows)**:
   - Smoke-test installer: `web/public/downloads/Noyce-Setup.exe`.
   - Verify Windows Settings -> "Installed apps" displays `Noyce` version `X.Y.Z`.
   - Uninstall from Settings > Apps and check the shortcuts, sign-in entry and PATH entry are gone and `~/.noyce` is untouched.

6. **Finish the cross-platform release** (macOS/Linux binaries, npm packages, GitHub release, website, npm publish — everything that needs no secret, only an authenticated `gh`/`npm`/`vercel`):
   ```sh
   node scripts/release/finish-cross-platform-release.mjs
   ```
   Run this only after step 4's merge and tag are on `main` and step 5's Windows smoke test passes. It refuses to run unless `web/public/downloads/` already holds a *signed* `latest.json` and the matching Windows installer set — it never touches the private signing key itself. It triggers `ci.yml` (`package=true`) and `npm-release-build.yml` on GitHub Actions, waits for both (15-30 min), downloads every platform's binaries, assembles all 7 `npm/platform/*` packages plus the two supplementary assets those workflows don't produce (`Noyce-vX.Y.Z-windows-arm64-cli.zip`, `noyce-vX.Y.Z-linux-x86_64-musl.tar.gz`), regenerates `SHA256SUMS`/`SHA256SUMS-vX.Y.Z.txt` over the complete set, runs the repo's own release gates (`check-release-versions.mjs --artifacts`, `npm/check-release.cjs`, `npm/smoke-release.cjs`) and aborts on any failure, opens and merges the checksums PR, creates the GitHub release with every asset, deploys the website (`vercel deploy --prod`), and publishes all 8 npm packages (platform packages first, `noyce` shim last). Pass `--dry-run` to validate preconditions only, or `--no-publish` to stop before `npm publish` (e.g. to review the GitHub release and website first). It is safe to re-run after a partial failure: every step checks what already exists before acting.
   npm's own web/2FA publish approval (when the account requires it) cannot be clicked through by a script or an agent — it waits on each `npm publish`, same as it would for a person, and a human must approve it in their browser.

7. **Android app (ADR 0066)**: build the signed APK and attach it to the GitHub release.
   ```sh
   cd mobile && npm ci
   # JAVA_HOME = JDK 21, ANDROID_HOME = Android SDK (platform 36),
   # NOYCE_ANDROID_SIGNING = signing properties file outside the repo,
   # NOYCE_GOOGLE_SERVICES = google-services.json outside the repo (optional until push ships)
   node scripts/build-apk.mjs
   gh release upload vX.Y.Z dist/noyce-android-X.Y.Z.apk
   ```
   The APK loads the hosted `/remote` page, so web-only changes reach the app after the website deploy without a new APK; ship a new APK when anything under `mobile/` changes, and with every release so versions stay aligned. Before uploading, install it on a phone (`adb install -r`), open it, sign in, and add the Activity, Limits and Agents widgets to confirm they fill and show "Updated ... ago". Never commit the keystore, its properties file or `google-services.json`. Losing the keystore means users must uninstall to update, so back it up.

## Website deploys (manual)

Git pushes no longer deploy the website (`web/vercel.json` sets `git.deploymentEnabled: false`), so merges never use up the Vercel free plan's daily deploy limit. Deploy production by hand when a release or website change is ready, from the repository root (the Vercel project's root directory is `web/`; `.vercelignore` applies):

```sh
npx vercel@latest login          # once, by the owner
npx vercel@latest link           # once, pick the existing project
npx vercel@latest deploy --prod
```
