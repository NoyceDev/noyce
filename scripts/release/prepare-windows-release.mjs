#!/usr/bin/env node
// Bring the Windows release files down from CI and prepare the unsigned update manifest.
//
// Run on main right after the release PR merges, with an authenticated gh and
// NOYCE_UPDATE_PUBLIC_KEY set. It starts ci.yml (package=true) and npm-release-build.yml on main
// and checks each run builds HEAD, so origin/main must still be at HEAD; or it reuses the runs
// given with --package-run and --npm-run, after the same check. It waits for both runs to pass,
// checks the Windows x64 and arm64 noyce.exe embed the update public key, and copies the Windows
// files from the ci.yml run into web/public/downloads: Noyce-Setup.exe, Noyce-Setup-arm64.exe,
// noyce.exe, Noyce-vX.Y.Z-windows-x64.zip, THIRD_PARTY_NOTICES.html and SHA256SUMS-vX.Y.Z.txt.
// Then it writes an unsigned latest.json with the win32-x64 and win32-arm64 entries
// (prepare-update-manifest.mjs, add-arm64-to-manifest.mjs). It never reads a private key, creates
// no tag and publishes nothing.
//
// Next: smoke-test the setup, sign latest.json (docs/release-signing.md), tag HEAD, then run
// finish-cross-platform-release.mjs with the two run ids this prints.
//
// Usage: node scripts/release/prepare-windows-release.mjs [--package-run <id> --npm-run <id>] [--dry-run]
import { execFileSync, spawnSync } from 'node:child_process';
import { cpSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { assertEmbedsKey, assertRunBuilt, RunFailedError, startRun, tagCommitFromLsRemote, updatePublicKey, waitForReleaseRun, waitForRun } from './release-runs.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const downloads = path.join(root, 'web/public/downloads');
const argValue = (name) => { const i = process.argv.indexOf(name); return i > 0 ? process.argv[i + 1] : undefined; };
const git = (args) => execFileSync('git', args, { cwd: root, encoding: 'utf8' }).trim();
const node = (script) => execFileSync(process.execPath, [path.join(root, 'scripts/release', script), downloads, path.join(downloads, 'latest.json')], { stdio: 'inherit' });
const log = (message) => console.log(`[prepare-windows] ${message}`);

// 'yes', 'no' or 'unknown': whether `command args` finds something published, `notFound` matching its not-found error.
function published(command, args, notFound) {
  const result = spawnSync(command, args, { encoding: 'utf8', shell: process.platform === 'win32' && command === 'npm' });
  if (result.status === 0) return result.stdout.trim() ? 'yes' : 'no';
  return notFound.test(result.stderr ?? '') ? 'no' : 'unknown';
}

// A gate after the tag failed and the fix is a new commit: the old tag can move only while nothing for it is published.
function staleTagError(version, tagCommit, commit) {
  const { name } = JSON.parse(readFileSync(path.join(root, 'npm/noyce/package.json'), 'utf8'));
  const release = published('gh', ['release', 'view', `v${version}`, '--json', 'tagName'], /release not found/i);
  const npm = published('npm', ['view', `${name}@${version}`, 'version'], /E404/);
  const message = `Tag v${version} already points at ${tagCommit}, not ${commit}.`;
  if (release === 'no' && npm === 'no') {
    return new Error(`${message} Nothing is published for v${version} (no GitHub release, no ${name}@${version}), so move the tag: git push origin :refs/tags/v${version} && git tag -d v${version}, then run prepare again.`);
  }
  if (release === 'yes' || npm === 'yes') return new Error(`${message} v${version} is already published; release the fix as a new version.`);
  return new Error(`${message} Could not check whether v${version} is published. Only if there is no GitHub release and no ${name}@${version}: git push origin :refs/tags/v${version} && git tag -d v${version}, then run prepare again.`);
}

let packageRun = argValue('--package-run');
let npmRun = argValue('--npm-run');
// Set once a run is known to build this commit, so the hint below never names a run that does not.
let started = false;
try {
  const dryRun = process.argv.includes('--dry-run');
  if (Boolean(packageRun) !== Boolean(npmRun)) throw new Error('Pass both --package-run and --npm-run, or neither.');
  const key = updatePublicKey();
  const { version } = JSON.parse(readFileSync(path.join(root, 'web/package.json'), 'utf8'));
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`web/package.json has a non-stable version: ${version}`);
  // latest.json and the Android console bundle are made from this checkout, so it must be the commit CI builds.
  const commit = git(['rev-parse', 'HEAD']);
  // finish rewrites the npm shim's tracked notices copy; a finish that stopped early leaves it changed.
  if (git(['status', '--porcelain', '--untracked-files=no', '--', '.', ':!web/public/downloads', ':!npm/noyce/THIRD_PARTY_NOTICES.html'])) throw new Error('Working tree has uncommitted tracked changes.');
  // The tag comes after the smoke test and signing; one that already exists must name this commit.
  const tagCommit = tagCommitFromLsRemote(git(['ls-remote', 'origin', `refs/tags/v${version}`, `refs/tags/v${version}^{}`]));
  if (tagCommit && tagCommit !== commit) throw staleTagError(version, tagCommit, commit);
  if (packageRun) {
    git(['fetch', 'origin', 'main']);
    try { git(['merge-base', '--is-ancestor', commit, 'origin/main']); } catch { throw new Error(`HEAD (${commit}) is not on origin/main; only a commit on main can be released.`); }
    assertRunBuilt(packageRun, commit);
    assertRunBuilt(npmRun, commit);
    started = true;
  } else {
    const remote = git(['ls-remote', 'origin', 'refs/heads/main']).split('\t')[0];
    if (remote !== commit) throw new Error(`origin/main is at ${remote || 'nothing'}, not HEAD (${commit}). Check out main at the release commit, or pass --package-run and --npm-run to reuse runs that built it.`);
  }

  if (dryRun) {
    log(packageRun ? `would reuse ci.yml run ${packageRun} and npm-release-build.yml run ${npmRun}` : 'would start ci.yml (package=true) and npm-release-build.yml on main');
    log(`preconditions OK for v${version} at ${commit}`);
  } else {
    if (!packageRun) {
      const ci = startRun('ci.yml', 'main', commit, ['package=true']);
      packageRun = ci.id;
      started = true;
      log(`started ci.yml run ${packageRun}: ${ci.url}`);
      const npm = startRun('npm-release-build.yml', 'main', commit);
      npmRun = npm.id;
      log(`started npm-release-build.yml run ${npmRun}: ${npm.url}`);
    }
    log(`ci.yml run ${packageRun}, npm-release-build.yml run ${npmRun} build ${commit}; waiting for both to pass (about 45 minutes)`);
    waitForReleaseRun(packageRun);
    // Its key checks and builds must pass before the tag too: finish runs after the tag is pushed.
    waitForRun(npmRun);

    const work = mkdtempSync(path.join(os.tmpdir(), 'noyce-windows-release-'));
    try {
      execFileSync('gh', ['run', 'download', packageRun, '-n', 'release-windows-x64', '-n', 'release-windows-arm64', '-n', 'desktop-windows-11-arm-arm64', '--dir', work], { stdio: 'inherit' });
      // Each setup is built in the same job as the noyce.exe beside it, which check-inputs.cjs ties to the staged copy.
      assertEmbedsKey(path.join(work, 'release-windows-x64', 'noyce.exe'), key);
      assertEmbedsKey(path.join(work, 'release-windows-arm64', 'noyce.exe'), key);
      // ci.yml lists the Windows x64 files; take the whole artifact.
      cpSync(path.join(work, 'release-windows-x64'), downloads, { recursive: true });
      cpSync(path.join(work, 'desktop-windows-11-arm-arm64', 'inno', 'arm64', 'Noyce-Setup-arm64.exe'), path.join(downloads, 'Noyce-Setup-arm64.exe'));
    } finally {
      rmSync(work, { recursive: true, force: true });
    }
    node('prepare-update-manifest.mjs');
    node('add-arm64-to-manifest.mjs');
    log(`Windows files for v${version} are in web/public/downloads with an unsigned latest.json.`);
    log(`Next: smoke-test Noyce-Setup.exe, sign latest.json (docs/release-signing.md), tag ${commit} as v${version}, then run`);
    log(`  node scripts/release/finish-cross-platform-release.mjs --package-run ${packageRun} --npm-run ${npmRun}`);
  }
} catch (error) {
  console.error(error instanceof Error ? error.message : 'Preparing the Windows release failed.');
  if (error instanceof RunFailedError) {
    console.error(`Re-run its failed jobs with: gh run rerun ${error.runId} --failed`);
    console.error(`Once gh run view ${error.runId} shows it in progress again, reuse both runs with --package-run ${packageRun} --npm-run ${npmRun}.`);
  } else if (started) {
    console.error(`ci.yml run ${packageRun}${npmRun ? ` and npm-release-build.yml run ${npmRun}` : ''} may still be running; reuse them with --package-run ${packageRun} --npm-run ${npmRun || '<id>'}.`);
  }
  process.exitCode = 1;
}
