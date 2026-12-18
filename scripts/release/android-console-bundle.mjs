// The Android console bundle (noyce-android-console-vX.Y.Z.json): the embedded console and its
// styles for one version. prepare-update-manifest.mjs writes it from the checkout; a finish re-run
// that lost the untracked file rebuilds the same bytes from the tag commit.
import { execFileSync } from 'node:child_process';

const JS = 'crates/daemon/src/app-ui.js';
const CSS = 'web/app-ui/app.css';

/** The bundle's bytes for `version` from the console script and styles. */
export function consoleBundle(version, js, css) {
  if (!js) throw new Error('Embedded console app-ui.js is empty.');
  return Buffer.from(JSON.stringify({ version, js, css }));
}

/** The bundle's bytes for `version` as committed at `commit` in the repository at `cwd`. */
export function consoleBundleAt(commit, version, cwd) {
  const show = (file) => execFileSync('git', ['show', `${commit}:${file}`], { cwd, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });
  return consoleBundle(version, show(JS), show(CSS));
}
