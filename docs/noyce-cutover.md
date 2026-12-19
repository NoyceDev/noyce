# Legacy identifiers and upgrading from 1.x

For maintainers. Noyce 2.0.0 is the first release under its current name. Desktop history, settings, projects, worktrees and agent integrations carry over from 1.x when Noyce is installed over it. Phone and browser pairings do not: the web app and the Android app moved to noyce.dev and the relay to relay.noyce.dev, so every phone signs in and pairs again once, and the app says so on the first launch after the update. A 1.x install does not update itself to 2.0.0; users install it from noyce.dev.

The steps that need the owner's accounts are run by hand, in this order. No script or agent runs them.

## Before the 2.0.0 release

1. **Vercel.** Add `noyce.dev` to the web project and make it the primary domain. Keep the old `*.vercel.app` hostname attached: `web/next.config.mjs` sends every path on it, downloads included, to noyce.dev with a 308.
2. **Supabase Auth.** Set the site URL to `https://noyce.dev` and add `https://noyce.dev/**` to the redirect URLs. The old hostname entries can go once 2.0.0 is out.
3. **Relay hostname.** `wss://relay.noyce.dev/relay` is live and `https://relay.noyce.dev/health` answers. Builds read it from `web/branding.json` (`remoteRelayUrl`), and the web app's CSP allows only that host. A signed update manifest can also carry `remote_relay_url` to move it later without a new release.

## Release

4. Cut 2.0.0 with the `cut-release` skill. Step 8 of `scripts/release/finish-cross-platform-release.mjs` publishes `@noycedev/cli-<platform>` and then the `@noycedev/cli` launcher, and deprecates the 1.x npm packages with a pointer to `npm install -g @noycedev/cli`. Approve each npm prompt in your browser. The unscoped `noyce` name is not available.
5. Publish the Android build. It loads `https://noyce.dev/console`, and on its first launch after the update it shows a notice asking the user to sign in and pair again.

## What happens to existing installs

- **Desktop data.** On first start Noyce moves `~/.gnomcode` to `~/.noyce` and leaves a note in the old folder. The old `worktrees` folder stays where it is, because git and the agents record absolute paths into it; Noyce keeps using it from there (`noyce_platform::worktrees_root`). While a 1.x daemon still holds the lock, the move waits and the CLI says to quit it first. `GNOMCODE_<NAME>` environment variables are read when `NOYCE_<NAME>` is unset (`crates/core/src/env.rs`) and log a deprecation warning; the worktree port variables are set under both prefixes.
- **Desktop app settings.** The Electron data folder `gnomcode-desktop` keeps its name, so window state, sign-in and local storage carry over. Local storage keys renamed from `gnomcode*` to `noyce*` are copied across on first load.
- **Agent hooks.** Noyce never rewrites agent settings when it starts. Hook entries written by 1.x, or by an install that has since moved, show in `noyce doctor` and Settings as needing setup again; `noyce integrate claude` (or Set up in Settings) replaces them with the current program and carries Gnomcode-era MCP permission rules over (`crates/core/src/integration.rs`). The `gnomcode` and `gnomcode-hook` binaries remain as forwarders that print a one-line notice at most once a day; the release build in CI (`release-build.yml`) stages them with the Windows installer.
- **Worktree recipes.** A `.gnomcode/worktree.yaml` is still read when `.noyce/worktree.yaml` is absent.
- **Pairings.** A desktop forgets a pairing saved against the old relay hostname and pairs again through relay.noyce.dev. Nothing in 2.0.0 connects to the old hostname.

## Deliberately unchanged

- The Android application ID `dev.gnomcode.app` (changing it would make the update a separate app).
- The `Gnomcode` Run value in the Windows registry and the `gnomcode.desktop` autostart entry, so the start-at-sign-in choice carries over.
- The Supabase tables `gnomcode_*`, the Electron partitions `persist:gnomcode-*`, the desktop AppUserModelId `app.gnomcode.desktop` and the Fly app name for the relay.
- The CI repository variable `GNOMCODE_UPDATE_PUBLIC_KEY`, which the `package` and `package-desktop` jobs map to `NOYCE_UPDATE_PUBLIC_KEY`. The daemon build also falls back to the old build-time variable name.

The Windows install location did change: the 2.0 setup wizard installs in `%LOCALAPPDATA%\Programs\Noyce`. It removes the 1.x install in `%LOCALAPPDATA%\Gnomcode` (and any Squirrel install under `%LOCALAPPDATA%\gnomcode` or `%LOCALAPPDATA%\noyce`) with its uninstall key, shortcuts, PATH entry and Explorer menu, and never touches `~/.gnomcode` or `~/.noyce`.

## Repository

The repository is `NoyceDev/noyce`. GitHub redirects the old address, git remotes and release download links, so 1.x builds that still point there keep working. Do not create a new repository at the old address: that would break the redirect.

## Naming

Write **Noyce**, and never add "IDE" or "ADE" to it. Describe the product with one sentence, word for word: "Noyce, the open-source Agentic Development Environment". It lives in `web/branding.json` (`description`); the site and the README also state the former name, and `web/test/product-description.test.mjs` fails when a package, store manifest or page drifts from either.
