---
name: cut-release
description: >-
  End-to-end automated release procedure for Noyce: lockstep version bumping across
  all crates, web app, npm shims, installers, and download portals, followed by binary
  compilation, packaging, and tagging.
---

# Cut a Noyce Release

Follow this runbook when cutting any release. Publishing steps (the GitHub release, npm, the website deploy) run only with the owner's go-ahead.

What ships: the Windows setup wizards (`Noyce-Setup.exe` and `Noyce-Setup-arm64.exe`, Inno Setup), macOS (`.dmg`, `.zip`), Linux (`.deb`, `.zip`) and the CLI archives come from CI, built from the merged release commit before it is tagged; the Android APK is built locally; npm packages and the website follow. The owner signs the update manifest locally: the private key never goes to CI. Sign the Android APK with the consistent release keystore (kept outside the repo, passed through `NOYCE_ANDROID_SIGNING`) so it updates in place instead of reinstalling.

## Release inputs on the release machine

Keys, signing files and tool paths live outside the repository. On the owner's machine they are listed in `localdocs/release-local.md` (gitignored): the update key files, the Android keystore and its properties file, `google-services.json`, the reference APK for signer continuity and the JDK. Read that file first. Use paths only: never print, paste or commit a key, password or properties file.

| Variable | What it points at |
| :--- | :--- |
| `NOYCE_UPDATE_PUBLIC_KEY` | the 64-hex Ed25519 update public key; the signer checks the private key against it. CI embeds the same value from the repository variable `GNOMCODE_UPDATE_PUBLIC_KEY` |
| `NOYCE_ANDROID_SIGNING` | the signing properties file (absolute `storeFile`) for the release keystore |
| `NOYCE_GOOGLE_SERVICES` | `google-services.json` for push |
| `JAVA_HOME`, `ANDROID_HOME` | JDK 21 and the Android SDK (platform 36) |

The release scripts need Node.js 20.1 or later (CI uses 22; the owner's Windows machine has 24) and GitHub CLI 2.87 or later, which prints the run each `gh workflow run` starts.

After every APK build, compare `apksigner verify --print-certs` with the previous release APK. The certificate SHA-256 must match, or phones must uninstall to update. A keystore inside a checkout is not the release key.

## Automated version synchronization

Noyce keeps one version across the repository. Run the bumper instead of editing by hand:

```sh
# Explicit version:
node .agents/skills/cut-release/scripts/bump-version.mjs 2.0.1

# Or automatic semver increments:
node .agents/skills/cut-release/scripts/bump-version.mjs patch
node .agents/skills/cut-release/scripts/bump-version.mjs minor
node .agents/skills/cut-release/scripts/bump-version.mjs major
```

### Files synchronized automatically

| File | What gets updated |
| :--- | :--- |
| `Cargo.toml`, `Cargo.lock` | `[workspace.package] version` and the workspace crates' entries |
| `web/package.json`, `web/package-lock.json` | `"version"` |
| `apps/desktop/package.json`, `apps/desktop/package-lock.json` | `"version"` (the Windows setup and update manifest read it) |
| `npm/noyce/package.json` | `"version"` and every `optionalDependencies` pin |
| `npm/platform/*/package.json` | `"version"` for the seven platform packages |
| `mobile/package.json` | `"version"`; the Android app's `versionName` and `versionCode` (`major*10000+minor*100+patch`) derive from it |
| `scripts/install.ps1`, `scripts/install.sh` and their mirrors in `web/public/downloads/` | the download URLs and the completion banner |
| `web/app/page.tsx`, `web/app/downloads/page.tsx` | the version badge text and the Windows zip link |
| `web/platform-versions.json` | every platform's version, since every platform ships in each release |

`node scripts/check-release-versions.mjs` checks that they agree (add `--artifacts` to check built files too); the CI web job runs it on every change, after the site build.

---

## Windows release files (CI)

`release-build.yml` builds every installer and archive that ships, in a run of its own: its `native archive` and `desktop package` jobs run only first-party code and the tools whose output ships (cargo, cargo-about, the `apps/desktop` install Electron Forge needs, Inno Setup). Any code in a run can replace that run's artifacts, so no third-party test or tooling code (web dependencies, Playwright, linters) runs in it; `ci.yml` with `package=true` calls the same jobs and runs those tests on what they build. Like every `npm-release-build.yml` job, they restore and save no cache (Rust or npm), so every release file comes from a clean tree. `release-runs.test.mjs` fails if a job that uploads a release artifact uses a cache, or if `release-build.yml` installs or runs test tooling. Its Windows x64 job (`desktop package (windows-latest / x64)`) also makes the release's Windows files, in order:

1. Runs the checksum, packaging and tray icon regressions (`scripts/test-package-checksums.py`, `scripts/check-release-packaging.py`, `scripts/check-tray.ps1`).
2. Builds `noyce`, `noyce-hook` and the 1.x forwarder launchers with `cargo build --locked -p noyce --release`, with `NOYCE_UPDATE_PUBLIC_KEY` from the repository variable (the job stops unless it is 64 hex), and checks `noyce --version` against the release version.
3. Generates `THIRD_PARTY_NOTICES.html` (`scripts/release/third-party-notices.mjs`: cargo-about plus the bundled web licenses) and stages the desktop inputs.
4. Packages the Electron app and compiles the Inno Setup wizard, then runs the installer migration test and an install, reinstall and uninstall on the clean runner.
5. Runs `scripts/package-artifacts.py` for the zip, `noyce.exe` and `SHA256SUMS-vX.Y.Z.txt`, and uploads them with the setup and the notices as the `release-windows-x64` artifact.

The Windows on ARM job does the same packaging and installer checks natively on `windows-11-arm`. Each `native archive` job (Linux x64 and arm64) and each macOS `desktop package` job (which also makes that target's archive from the binary it built, so each macOS binary is built once; Intel is cross-built on an Apple silicon runner and run under Rosetta) unpacks the archive it uploads and runs `scripts/smoke/run-packaged-smoke.mjs` on it, so those tests run on the files that ship. Two tests need third-party code, so they run only in the `ci.yml` run, on the copies it builds from the same commit in the same way, not on the files that ship: `desktop smoke` installs and drives the macOS disk images (with `playwright-core`), and `console e2e (Windows release binary)` runs the console browser tests (`npm run test:e2e` in `web/`) against its Windows x64 `noyce.exe`.

Once, before the first version bump after #717 merges: `release-build.yml` cannot be started by itself until it is on `main`, so it has never run alone. Run `gh workflow run release-build.yml --ref main`, wait for it to pass, and check `gh run view <run-id>` lists every artifact in `ARTIFACTS` (`scripts/release/release-runs.mjs`: `windows` and `release`) before cutting a release.

`node scripts/release/prepare-windows-release.mjs`, run at the merged release commit (HEAD must be on `origin/main`, which may have moved on since the merge) with `NOYCE_UPDATE_PUBLIC_KEY` set, pushes the branch `release/vX.Y.Z` at HEAD (a dispatched run builds its branch's head, so starting them on `main` would build whatever merged last), starts three runs on it: `release-build.yml` (the files that ship), `ci.yml` with `package=true` (every test, and the smoke and e2e tests of the same packages built there) and `npm-release-build.yml`, checks each run builds HEAD, and deletes the branch when it stops (runs and their re-runs check out the commit, not the branch: a dispatched `ci.yml` run skips its changed-paths check, which would fetch the branch). It deletes the branch also when it reuses runs, so it removes one an earlier prepare left, and force-pushes over one at another commit. Stopped with Ctrl-C or SIGTERM, it cancels the runs it started (unless they all passed) and deletes the branch before it exits. A Ctrl-C during a `gh workflow run` itself can start a run before prepare learns its id, so a Ctrl-C while it starts the runs also prints a line saying to check `gh run list --branch release/vX.Y.Z` and cancel any run still going. It stops if HEAD is not on `origin/main`, the tree has uncommitted changes, or the version already has a GitHub release (its `latest.json` is signed and published; preparing again would replace it with an unsigned one). `--package-run <id> --ci-run <id> --npm-run <id>` instead reuses runs that built HEAD, also with `--dry-run`; each id must be a run of its own workflow (it compares the workflow's `name:`), so a `ci.yml` run can never stand in for the release build. The `ci.yml` dispatch has its own concurrency group and the other two workflows have none, so a later push cannot cancel them. It waits for the three runs together, asking every 30 seconds for up to 2 hours (counted again from each re-run it starts), until each has passed every job (in `ci.yml`, tests and device e2e included, except the report-only `handoff evals` and the iOS simulator job, which a release run skips; about an hour, set by the release build, the e2e of the Windows binary after it and the iOS simulator e2e), so a failed build stops before the tag. At the first failed job in any of them it stops and cancels every run that has not passed, so none builds on for an hour; once those have finished, `gh run rerun <id> --failed` re-runs their failed and cancelled jobs (prepare prints the commands) and the same flags reuse the runs. A job GitHub had no machine for ("The job was not acquired by Runner of type hosted even after multiple attempts") is not a failed job: it cancels nothing, and once its run has finished prepare re-runs that job and the ones that need it (`gh run rerun <id> --failed`), up to 10 times a run. After that prepare stops, leaves the other runs going and prints the same commands to go on later. It then stops unless the Windows x64 and arm64 `noyce.exe` (artifacts `release-windows-x64` and `release-windows-arm64` of the `release-build.yml` run, the binaries inside the two setups) embed that public key, downloads the Windows files from that run into `web/public/downloads` (it stops if the run is no longer on the attempt that passed) and writes the unsigned `latest.json` with the `win32-x64` and `win32-arm64` entries. `--dry-run` checks the preconditions only. It creates no tag. It prints `--package-run <id>@<attempt> --npm-run <id>@<attempt>` for `finish-cross-platform-release.mjs`: the attempt each run passed on, so finish refuses a run re-run after prepare (its files are not the ones checked and signed). If it stops after starting some of the runs but not all, it says to cancel those and run it again. Signing `latest.json` is a separate owner step (`docs/release-signing.md`).

---

## Release Checklist

1. **Preconditions**:
   - Clean working tree (`git status`).
   - Run the [`rust-quality-gate`](../rust-quality-gate/SKILL.md) skill (`cargo test --workspace`, `cargo fmt --check`).

2. **Bump**:
   ```sh
   node .agents/skills/cut-release/scripts/bump-version.mjs <new-version>
   ```

3. **Changelog**:
   - Update `CHANGELOG.md` with Conventional Commits. Third-party notices are generated in CI and committed with the checksums in step 8.

4. **Commit & merge** (never commit or push straight to `main`; branch, PR, merge, same as any other change; no tag yet):
   ```sh
   git checkout -b chore/vX.Y.Z-release
   git add -A
   git commit -m "chore(release): vX.Y.Z"
   git push origin chore/vX.Y.Z-release
   gh pr create --base main --title "chore(release): vX.Y.Z" --body "..."
   # once CI is green:
   gh pr merge --squash --delete-branch=false
   git checkout main && git pull --ff-only origin main
   ```

5. **Windows from CI, smoke test and sign**:
   ```sh
   node scripts/release/prepare-windows-release.mjs
   ```
   Run it with the merged release commit checked out (`main` may have moved on; prepare builds HEAD on a `release/vX.Y.Z` branch it deletes afterwards). It builds and tests that commit in CI (about an hour) and leaves `Noyce-Setup.exe`, `Noyce-Setup-arm64.exe`, `noyce.exe`, the Windows zip and an unsigned `latest.json` in `web/public/downloads`. Then, on a Windows machine:
   - Smoke-test the installer: `web/public/downloads/Noyce-Setup.exe`.
   - Verify Windows Settings -> "Installed apps" displays `Noyce` version `X.Y.Z`.
   - Uninstall from Settings > Apps and check the shortcuts, sign-in entry and PATH entry are gone and `~/.noyce` is untouched.

   Then the owner signs `web/public/downloads/latest.json` with `node scripts/release/sign-update-manifest.mjs` (`docs/release-signing.md`). If the build or the smoke test fails, fix it in a new PR and prepare again; no version tag has been used.

6. **Tag** the commit the runs built, only after the smoke test and signing:
   ```sh
   git tag -a vX.Y.Z <release-commit> -m "Noyce vX.Y.Z"
   git push origin vX.Y.Z
   ```

7. **Android app (ADR 0066)**: build the signed APK; step 8 attaches it to the GitHub release.
   ```sh
   cd mobile && npm ci
   # JAVA_HOME = JDK 21, ANDROID_HOME = Android SDK (platform 36),
   # NOYCE_ANDROID_SIGNING = signing properties file outside the repo,
   # NOYCE_GOOGLE_SERVICES = google-services.json outside the repo (optional until push ships)
   node scripts/build-apk.mjs   # writes mobile/dist/noyce-android-X.Y.Z.apk
   cd ..
   ```
   The APK loads the hosted `/remote` page, so web-only changes reach the app after the website deploy without a new APK; ship a new APK when anything under `mobile/` changes, and with every release so versions stay aligned. Before step 8, install it on a phone (`adb install -r`), open it, sign in, and add the Activity, Limits, Today and Waiting widgets to confirm they fill and show "Updated ... ago". Never commit the keystore, its properties file or `google-services.json`. Losing the keystore means users must uninstall to update, so back it up. Never upload it by hand: finish lists it in `SHA256SUMS`.

8. **Finish the cross-platform release** (macOS/Linux binaries, npm packages, GitHub release, website, npm publish: everything that needs no secret, only an authenticated `gh`/`npm`/`vercel`):
   ```sh
   cd web && npm ci && cd ..   # finish builds the site; it stops first if web/node_modules is missing or older than web/package-lock.json
   node scripts/release/finish-cross-platform-release.mjs --package-run <id>@<attempt> --npm-run <id>@<attempt> --android-apk mobile/dist/noyce-android-X.Y.Z.apk
   ```
   Run this only after step 6's tag, with the `--package-run` (`release-build.yml`) and `--npm-run` (`npm-release-build.yml`) `<id>@<attempt>` values `prepare-windows-release.mjs` printed and `NOYCE_UPDATE_PUBLIC_KEY` set. It refuses to run unless the tag is on `origin/main` and `web/public/downloads/` already holds a `latest.json` whose signatures verify with `NOYCE_UPDATE_PUBLIC_KEY`, and it stops if the manifest's Windows installers are not the ones from that `release-build.yml` run or their `signature` does not verify over those files; it never touches the private signing key itself. It reuses both runs (it starts none, and waits up to 3 hours for each to finish), checks each is a run of its own workflow that built the commit the tag points at, is still on the attempt prepare printed, checked before and again after the downloads (a re-run since then stops it: prepare the release again) and passed (the `native archive` and `desktop package` jobs in `release-build.yml` and every `npm-release-build.yml` job fail unless `scripts/release/check-embedded-key.mjs` finds the update public key in the `noyce` binary they built), downloads every platform's binaries, stops unless each of the 7 npm platform binaries embeds that key, assembles all 7 `npm/platform/*` packages, takes the two command-line archives `npm-release-build.yml` built (`Noyce-vX.Y.Z-windows-arm64-cli.zip`, `noyce-vX.Y.Z-linux-x86_64-musl.tar.gz`), regenerates `SHA256SUMS`/`SHA256SUMS-vX.Y.Z.txt` over the complete set, builds the site and runs the repo's own release gates (`check-release-versions.mjs --artifacts`, `npm/check-release.cjs`, `npm/smoke-release.cjs`) and aborts on any failure, opens and merges the checksums PR (checksums and third-party notices), creates the GitHub release with every asset, deploys the website (`vercel deploy --prod`, with the Vercel CLI pinned to an exact version) and stops unless production then serves this release's `latest.json` and `SHA256SUMS` (it asks for up to 2 minutes), checks every README download link, updates the Scoop bucket (`NoyceDev/scoop-noyce`) and Homebrew tap (`NoyceDev/homebrew-noyce`) from the new checksums with `scripts/release/package-managers.mjs`, and publishes all 8 npm packages (platform packages first, `noyce` shim last). The site build and Vercel run third-party code after the checksums are made, so before the checksums PR, the GitHub release (whose folder must hold exactly the listed files), the deploy, the Scoop and Homebrew step and each `npm publish` it checks the files that step takes against those checksums again and stops on any difference; before the checksums PR and the deploy it also checks the one file they take that `SHA256SUMS` does not list (`npm/noyce/THIRD_PARTY_NOTICES.html`, against the listed notices). Pass `--dry-run` to validate preconditions only, or `--no-publish` to stop before `npm publish` (e.g. to review the GitHub release and website first). It lists the APK from `--android-apk` in `SHA256SUMS` and uploads it with the other assets. It can be re-run after a failure, with the same flags and the same APK: once the GitHub release is published it stops, before any PR or upload, if the checksums would differ from the ones on `main` (for example the APK was not passed this time). Its temporary folders have fixed names under the system temp folder (`noyce-release-vX.Y.Z`, `noyce-npm-repack-vX.Y.Z`, `noyce-package-managers-vX.Y.Z`; prepare uses `noyce-windows-release-vX.Y.Z`). Each is cleared, then created empty and private; one that another user creates in between stops the run. `noyce-release-vX.Y.Z` and `noyce-package-managers-vX.Y.Z` are both made before the downloads start; the first is removed when the run ends, the second when the Scoop and Homebrew step ends (or when the run ends, if it stops before then). `noyce-npm-repack-vX.Y.Z` is made only when a run repacks the npm packages and removed when the repack ends; prepare's folder is made when its download starts and removed when the download ends. A run killed outright (Ctrl-C, a closed terminal) leaves them only until the next run reaches the same point. A run stopped during the checksums PR step can leave the checkout on its `chore/vX.Y.Z-checksums-*` branch; the next run checks out `main` again and pulls it by itself, so a run stopped after the merge picks up the merged checksums. The checksums PR step is skipped once its files are on `main`, reuses an open checksums PR for the version instead of opening another, deletes its branch locally and on `origin` once merged, and on failure checks out `main` again and closes its PR; the GitHub release step uploads only the assets the release lacks, holds unfinished or holds with another SHA-256 (it compares size for an asset GitHub recorded no digest for), so the live assets stay up, and publishes a draft that a killed `gh release create` left, and nothing is deployed until the release is published; the deploy is skipped when the site already serves this release's `latest.json` and `SHA256SUMS`; Scoop, Homebrew and npm skip what is already at this version. If a gate after the tag fails and the fix needs a new commit, see "Moving the tag" below.
   npm's own web/2FA publish approval (when the account requires it) cannot be clicked through by a script or an agent: it waits on each `npm publish`, same as it would for a person, and a human must approve it in their browser.

   **Moving the tag.** When a gate that runs after the tag fails (the site build, `check-release-versions.mjs --artifacts`, `npm/check-release.cjs`, `npm/smoke-release.cjs` or the checksums PR's CI) and the fix needs a new commit, `prepare-windows-release.mjs` refuses because the tag names the old commit. While there is no GitHub release and no npm version for it yet, delete the tag (`git push origin :refs/tags/vX.Y.Z && git tag -d vX.Y.Z`), merge the fix, and start again from step 5 (the new build needs a new smoke test and signature). prepare checks both and prints that command only when nothing is published; once anything is, release the fix as a new version.

## Pre-release (Windows setup and APK only)

For a test build that must not reach stable users (the v2.2.2 and v2.3.0 pattern):

1. Deploy the website first, from the commit before the version bump. The download redirects (`web/static-downloads.mjs`, fixed when the site is built) go to the release named by `web/package.json`'s version, so a site deployed after the bump would send every download link to the pre-release.
2. Bump with `bump-version.mjs X.Y.Z --pre-release` and commit on the working branch (never on `main`). `--pre-release` leaves `install.sh` and `web/platform-versions.json` (`unix`, `windowsArm64Cli`) at the last stable release, since a pre-release ships no macOS, Linux or Windows on ARM command-line packages.
3. Push the branch and build Windows in CI from it: `gh workflow run release-build.yml --ref <working-branch>` for the files and `gh workflow run ci.yml --ref <working-branch> -f package=true` for the tests, find each run (`gh run list --workflow <workflow> --event workflow_dispatch --limit 1`), check `gh run view <run-id> --json headSha` is the bump commit, and wait for both to pass (`gh run watch <run-id>`). Then download the files once, from the `release-build.yml` run only, into a new temporary folder outside the repository (`gh run download <release-build-run-id> -n release-windows-x64 --dir <temp-dir>`): check its `noyce.exe` contains the update public key (`node scripts/release/check-embedded-key.mjs <temp-dir>/noyce.exe`, with `NOYCE_UPDATE_PUBLIC_KEY` set) and take `Noyce-Setup.exe` from the same folder. Delete the folder when the pre-release is out. Build Android locally with `mobile/scripts/build-apk.mjs`; the local driver named in `localdocs/release-local.md` checks versions and the APK signer.
4. Smoke-test both. Only then tag the bump commit `vX.Y.Z` and push the tag, name the files `Noyce-Setup-X.Y.Z.exe` and `noyce-android-X.Y.Z.apk`, write `SHA256SUMS.txt` for both, and `gh release create vX.Y.Z --prerelease --target <bump commit> --title "Noyce vX.Y.Z pre-release"` with those three files.
5. Do not touch `latest.json`, npm or the download page. After upload, compare each GitHub asset digest with the local file.

The Android version code is `major*10000+minor*100+patch`, so a pre-release installs over the last stable APK. The stable release after it takes the next patch version.

## Other services

- Relay (relay.noyce.dev): Fly app in `workers/remote-relay/fly` (`fly deploy` there). Deploy only when `workers/remote-relay` changed since the live version; `curl https://relay.noyce.dev/health` names the service.
- Database: new files in `supabase/migrations/` are run by the owner in the Supabase SQL editor. The daemon must keep working without a new column (it drops unknown fields), so a release never blocks on a migration.

## Website deploys (manual)

Git pushes no longer deploy the website (`web/vercel.json` sets `git.deploymentEnabled: false`), so merges never use up the Vercel free plan's daily deploy limit. Deploy production by hand when a release or website change is ready, from the repository root (the Vercel project's root directory is `web/`; `.vercelignore` applies). Use the exact Vercel CLI version `finish-cross-platform-release.mjs` deploys with, and move both together:

```sh
npx vercel@69.5.0 login          # once, by the owner
npx vercel@69.5.0 link           # once, pick the existing project
npx vercel@69.5.0 deploy --prod
```

Nothing under `/downloads` runs a function. Installer and archive links (and `/download`) are redirects to the GitHub release, written into the site's routing table when it is built (`web/static-downloads.mjs`, from `web/package.json`, `web/platform-versions.json` and `web/branding.json`); the checksums, notices, install scripts and `latest.json` are files in `web/public/downloads`; any other name is the site's 404 page. `latest.json` is git-ignored, so only the checkout that prepared and signed the release holds it: a production build (`VERCEL_ENV=production`) stops unless `web/public/downloads/latest.json` is there and has a `version_signature`. To deploy from another checkout or worktree, copy the signed `latest.json` of the current release into its `web/public/downloads` first. A site built without it (a preview, CI, a local build) answers `/downloads/latest.json` with 404, which an install treats like any failed check: it keeps the version it has.

After any production deploy that changed pages, including the one Release Checklist step 6 runs and the pre-release deploy, run `node scripts/indexnow.mjs` so Bing and the other IndexNow search engines fetch the changed pages (`--dry-run` prints the request and sends nothing; Google ignores IndexNow).
