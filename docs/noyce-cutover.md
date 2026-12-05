# Gnomcode to Noyce: cutover runbook

Noyce 2.0.0 is the first release under the new name. Desktop history, settings, projects, worktrees
and agent integrations carry over from Gnomcode 1.x when Noyce is installed over it. Phone and browser
pairings do not: the web app and the Android app move to noyce.dev and the relay moves to
relay.noyce.dev, so every phone signs in and pairs again once. The app explains this on the first
launch after the update. Gnomcode 1.x does not update itself to Noyce: install 2.0.0 from noyce.dev.

The steps below need the owner's accounts, so no script or agent runs them. Do them in this order.

## Before the 2.0.0 release

1. **Vercel.** Add `noyce.dev` to the existing web project and make it the primary domain. Keep
   `gnomcode.vercel.app` attached: `web/next.config.mjs` sends every path on it, downloads included,
   to noyce.dev with a 308. Gnomcode 1.x desktops therefore stop finding updates (there are no
   outside users, so this is accepted).
2. **Supabase Auth.** Set the site URL to `https://noyce.dev` and add `https://noyce.dev/**` to the
   redirect URLs. The `gnomcode.vercel.app` entries can go once 2.0.0 is out.
3. **Relay hostname.** Done on 2026-12-04: `wss://relay.noyce.dev/relay` is live on the existing
   Fly app `gnomcode-remote-relay`, and `https://relay.noyce.dev/health` answers. 2.0.0 builds use it
   from `web/branding.json`, and the web app's CSP allows only that host.

## Release

4. Cut 2.0.0 with the usual release skill. Step 8 of
   `scripts/release/finish-cross-platform-release.mjs` publishes `@noycedev/cli-<platform>` and then
   the `@noycedev/cli` launcher. It then deprecates `gnomcode` and `@gnomcode/cli-*` with a pointer to
   `npm install -g @noycedev/cli`. Approve each npm prompt in your browser. The unscoped `noyce` name
   is not available.
5. Publish the Android build. It loads `https://noyce.dev/console`; on its first launch after the
   update it shows a notice asking the user to sign in and pair again.

## What happens to existing installs

- **Desktop data.** On first start, Noyce moves `~/.gnomcode` to `~/.noyce` and leaves a note in the
  old folder. `~/.gnomcode/worktrees` stays where it is, because git and the agents record absolute
  paths into it; Noyce keeps using it from there. If Gnomcode 1.x is still running, the move waits
  and the CLI says to quit it first. `GNOMCODE_HOME` and other `GNOMCODE_*` variables keep working
  for two releases.
- **Desktop app settings.** The Electron data folder `gnomcode-desktop` keeps its name, so window
  state, sign-in and local storage carry over. Local storage keys renamed from `gnomcode*` to
  `noyce*` are copied across on first load.
- **Agent hooks.** The daemon rewrites hooks that `gnomcode integrate` installed so they call
  `noyce-hook`. The `gnomcode` and `gnomcode-hook` commands stay as forwarders for two releases.
- **Pairings.** A desktop forgets a pairing saved against `gnomcode-remote-relay.fly.dev` and pairs
  again through relay.noyce.dev. Retire the old hostname whenever you like after 2.0.0; nothing in
  2.0.0 connects to it.

## Deliberately unchanged

- The Android application ID `dev.gnomcode.app` (changing it would make the update a separate app).
- The `Gnomcode` Run value, so the start-at-sign-in choice carries over.
- The Windows install location did change: the 2.0 setup wizard installs in `%LOCALAPPDATA%\Programs\Noyce`.
  It removes the 1.x install in `%LOCALAPPDATA%\Gnomcode` (and any Squirrel install under
  `%LOCALAPPDATA%\gnomcode` or `%LOCALAPPDATA%\noyce`) with its `Uninstall\Gnomcode` key, shortcuts, PATH
  entry and Explorer menu, and never touches `~/.gnomcode` or `~/.noyce`.
- The Supabase tables `gnomcode_*`, the Electron partitions `persist:gnomcode-*`, the desktop
  AppUserModelId `app.gnomcode.desktop` and the Fly app name `gnomcode-remote-relay`.

## GitHub repository

Done on 2026-12-04: `mwahaj36/gnomcode` was transferred to the NoyceDev organization and renamed
`NoyceDev/noyce`. GitHub redirects the old address, git remotes and release download links, so 1.x
builds that still point there keep working. Do not create a new repository named
`mwahaj36/gnomcode`: that would break the redirect.

## Naming

Write **Noyce**. Never write "Noyce IDE" (another product uses that name) or "Noyce ADE". Describe the
product with one sentence, word for word: "Noyce, the open-source Agentic Development Environment". It
lives in `web/branding.json` (`description`), and the site and the README add "formerly Gnomcode".
`web/test/product-description.test.mjs` fails when a package, store manifest or page drifts from it.
