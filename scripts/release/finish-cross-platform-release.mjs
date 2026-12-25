#!/usr/bin/env node
// End-to-end cross-platform release finisher for an agent to execute.
//
// Preconditions (see the cut-release skill and docs/release-signing.md): the
// version bump is merged on `main`, prepare-windows-release.mjs has built it in
// CI (release-build.yml, npm-release-build.yml, tested by ci.yml with package=true) and brought the Windows
// files down, the owner has smoke-tested the setup and signed
// web/public/downloads/latest.json, and only then tagged that commit vX.Y.Z.
// Pass the two runs prepare printed (<id>@<attempt>); this script reuses those runs, checks
// they built the commit the tag points at and were not re-run since, and checks the signed manifest names
// their installers (SHA-256). It never reads or asks for the private signing key.
//
// What this script DOES automate (everything that needs no secret, only a
// GitHub-authenticated `gh` and an npm/vercel login already present in the
// environment — see README below for the full contract):
//   1. Waits for the two GitHub Actions runs (release-build.yml,
//      npm-release-build.yml) and checks they built the commit the tag points at.
//   2. Downloads every artifact, extracts the raw binaries, and assembles
//      all 7 npm/platform/* packages (binary + LICENSE + THIRD_PARTY_NOTICES).
//   3. Takes the two command-line archives npm-release-build.yml built
//      (Noyce-vX.Y.Z-windows-arm64-cli.zip, noyce-vX.Y.Z-linux-x86_64-musl.tar.gz).
//   4. Stages every asset into web/public/downloads, regenerates SHA256SUMS
//      and SHA256SUMS-vX.Y.Z.txt over the complete set, and runs the repo's
//      own gates (a local site build, check-release-versions.mjs --artifacts, npm/check-release.cjs,
//      npm/smoke-release.cjs) — aborting on any failure, touching nothing further.
//   5. Commits the two checksum files, the third-party notices and the Android
//      console bundle on a fresh branch (never main directly), opens a PR,
//      waits for its CI, and merges it once green.
//   6. Creates the GitHub release (tag vX.Y.Z, the matching CHANGELOG.md
//      section as notes, all assets attached).
//   7. Deploys the website to production (`vercel deploy --prod`) and checks it then serves this
//      release's latest.json and SHA256SUMS.
//   7b. Points the Scoop bucket (NoyceDev/scoop-noyce) and the Homebrew tap (NoyceDev/homebrew-noyce) at
//      this release's assets and their SHA-256 (package-managers.mjs), and pushes each that changed.
//   8. Publishes every npm package (platform packages first, the `@noycedev/cli`
//      launcher last) unless --no-publish is passed, then deprecates the
//      pre-rename packages (`gnomcode`, `@gnomcode/cli-*`, hidden package names) with a pointer to it. npm's own web/2FA publish
//      approval, when the account requires it, is NOT something this script
//      can click through — it waits, same as a human running the command
//      would, and the person must approve it in their browser.
//
// Usage: node scripts/release/finish-cross-platform-release.mjs --package-run <id>@<attempt> --npm-run <id>@<attempt> [--android-apk <file>] [--no-publish] [--dry-run]
//
// Re-running after a failure: the temporary folders have fixed names per version, cleared when the step
// that uses them starts and removed when it ends (Ctrl-C skips that, so a killed run's folders last until the next
// run). A run stopped during step 5 leaves a checksums branch the next run leaves for main by itself.
// Steps 1-4 start again from scratch. Step 5 is skipped
// once its files are on main, pushes onto an open checksums PR for this version rather than opening
// a second one, and on failure returns to main and closes its PR. Step 6 uploads to the existing release only
// the assets it lacks, holds unfinished or holds with another SHA-256 (size, for assets without a digest), so the
// live ones stay up. Step 7 skips the deploy when the
// site already serves this release's latest.json and SHA256SUMS, and the Scoop, Homebrew and npm
// steps skip what is already at this version.
// Re-run with the same flags and APK: once the release is published, a run whose SHA256SUMS would differ
// from main's stops before step 5.

import { execFileSync, spawnSync } from 'node:child_process';
import { createHash, createPublicKey, verify } from 'node:crypto';
import { mkdirSync, cpSync, readFileSync, writeFileSync, existsSync, readdirSync, chmodSync, rmSync, statSync } from 'node:fs';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { consoleBundleAt } from './android-console-bundle.mjs';
import { androidFile, updateFiles } from './update-files.mjs';
import { ARTIFACTS, assertEmbedsKey, cmdArgs, downloadArgs, npmState, parseRunAttempt, releaseState, tempDir, assertRunsBuilt, uncommittedChanges, updatePublicKey, waitForBranchCi, waitForRun } from './release-runs.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const dryRun = process.argv.includes('--dry-run');
const skipPublish = process.argv.includes('--no-publish');
const argValue = (name) => { const i = process.argv.indexOf(name); return i > 0 ? process.argv[i + 1] : undefined; };
const androidApk = argValue('--android-apk');

function log(step, message) {
  console.log(`[release ${step}] ${message}`);
}

// GNU tar is needed (owner/mode options); on Windows that is Git's tar, which must be told that
// "C:\..." is a local path, not a remote host. Windows' own tar.exe lacks the GNU options.
const GIT_TAR = 'C:/Program Files/Git/usr/bin/tar.exe';
const TAR = process.platform === 'win32' && existsSync(GIT_TAR) ? GIT_TAR : 'tar';
const TAR_LOCAL = process.platform === 'win32' ? ['--force-local'] : [];

// What npm pack names a package's tarball: @noycedev/cli-linux-x64 -> noycedev-cli-linux-x64-<version>.tgz.
function npmTarballName(name) {
  return `${name.replace(/^@/, '').replace('/', '-')}-${version}.tgz`;
}

// npm pack on Windows records every file as 644, and the @noycedev/cli shim spawns bin/noyce
// directly, so a Unix binary without its execute bit fails with EACCES on every Mac and Linux
// machine. Rebuild the tarball with explicit modes, then check the result.
function restoreExecBit(tgzPath) {
  const work = tempDir(`noyce-npm-repack-v${version}`);
  const binary = 'package/bin/noyce';
  try {
    run(TAR, [...TAR_LOCAL, '-xzf', tgzPath], { cwd: work });
    const files = readdirSync(path.join(work, 'package'), { recursive: true })
      .map((rel) => `package/${String(rel).replaceAll('\\', '/')}`)
      .filter((rel) => !statSync(path.join(work, rel)).isDirectory());
    if (!files.includes(binary)) throw new Error(`${path.basename(tgzPath)} has no ${binary}`);
    const common = [...TAR_LOCAL, '--owner=0', '--group=0', '--numeric-owner'];
    run(TAR, [...common, '--mode=755', '-cf', 'package.tar', binary], { cwd: work });
    run(TAR, [...common, '--mode=644', '-rf', 'package.tar', ...files.filter((rel) => rel !== binary)], { cwd: work });
    run('gzip', ['-f', '-n', 'package.tar'], { cwd: work });
    cpSync(path.join(work, 'package.tar.gz'), tgzPath);
  } finally {
    rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
  }
  const listing = run(TAR, [...TAR_LOCAL, '-tvzf', path.basename(tgzPath)], { cwd: path.dirname(tgzPath) });
  if (!/^-rwxr-xr-x\s.*package\/bin\/noyce\s*$/m.test(listing)) {
    throw new Error(`${path.basename(tgzPath)} still lacks the execute bit on ${binary}:\n${listing}`);
  }
}
// Git's tar runs gzip from its own folder for .tar.gz files.
if (TAR === GIT_TAR) process.env.PATH = `C:/Program Files/Git/usr/bin;${process.env.PATH}`;

// npm with its output returned or shown (stdio: 'inherit'); on Windows through cmd, quoted.
function npm(args, options = {}) {
  return execFileSync('npm', process.platform === 'win32' ? cmdArgs(args) : args, { encoding: 'utf8', shell: process.platform === 'win32', ...options });
}

function run(command, args, options = {}) {
  const label = `${command} ${args.join(' ')}`;
  // On Windows npm and npx are .cmd scripts, which only start through a shell.
  const shell = process.platform === 'win32' && /^(npm|npx)$/.test(command);
  const result = spawnSync(command, shell ? cmdArgs(args) : args, { cwd: root, encoding: 'utf8', shell, ...options });
  if (result.status !== 0) {
    throw new Error(`${label} failed (exit ${result.status}):\n${result.stderr || result.stdout}`);
  }
  return result.stdout;
}

let version = '';

/**
 * Creates the GitHub release for `version` with `files`, or on a re-run uploads the ones it lacks or holds
 * different and publishes it, and returns whether it existed. Throws unless it ends up published: latest.json,
 * Scoop and Homebrew point at its assets, which a draft does not serve.
 */
export function publishRelease(version, files, notesPath, tagCommit) {
  const tag = `v${version}`;
  let assets;
  try { assets = JSON.parse(run('gh', ['release', 'view', tag, '--json', 'assets'])).assets; } catch { /* no release yet */ }
  const exists = Boolean(assets);
  if (exists) {
    // A re-run after a partial failure, or over the draft a killed `gh release create` leaves while it uploads.
    // --clobber deletes an asset before uploading it again, so a live release keeps every asset that already matches.
    const live = new Map(assets.map((asset) => [asset.name, asset]));
    const missing = [];
    const replace = [];
    for (const file of files) {
      const asset = live.get(path.basename(file));
      if (!asset) missing.push(file);
      else if (asset.state !== 'uploaded') replace.push(file);
      // Assets uploaded before GitHub recorded digests (mid-2025), or read by an older gh, have none: size is all there is.
      else if (asset.digest ? asset.digest !== `sha256:${createHash('sha256').update(readFileSync(file)).digest('hex')}` : asset.size !== statSync(file).size) replace.push(file);
    }
    if (missing.length) run('gh', ['release', 'upload', tag, ...missing]);
    if (replace.length) run('gh', ['release', 'upload', tag, '--clobber', ...replace]);
    run('gh', ['release', 'edit', tag, '--notes-file', notesPath, '--draft=false']);
  } else {
    run('gh', ['release', 'create', tag, '--title', `Noyce ${tag}`, '--notes-file', notesPath, '--target', tagCommit, ...files]);
  }
  if (JSON.parse(run('gh', ['release', 'view', tag, '--json', 'isDraft'])).isDraft) {
    throw new Error(`GitHub release ${tag} is still a draft. Publish it (gh release edit ${tag} --draft=false), then run this again.`);
  }
  return exists;
}

/**
 * Closes a checksums PR the step gave up on, unless GitHub merged it after all (gh pr merge can fail after
 * the merge): then the next run finds the checksums on main.
 */
export function closeUnlessMerged(prNumber) {
  let state = '';
  try { state = JSON.parse(run('gh', ['pr', 'view', prNumber, '--json', 'state'])).state; } catch { /* unknown: try to close it */ }
  if (state === 'MERGED') { log('release', `checksums PR #${prNumber} was merged; run this again to continue`); return; }
  try { run('gh', ['pr', 'close', prNumber, '--delete-branch']); } catch { log('release', `could not close checksums PR #${prNumber}; close it by hand`); }
}

/**
 * Writes the Android console bundle from the tag commit when `file` is missing, and returns whether it did. It is
 * untracked until the checksums PR merges, so leaving a failed checksums branch for main deletes it; the signed
 * manifest's sha256 still has to match the rebuilt bytes.
 */
export function ensureConsoleBundle(file, tagCommit, version, cwd = root) {
  if (existsSync(file)) return false;
  writeFileSync(file, consoleBundleAt(tagCommit, version, cwd));
  return true;
}

/** Leaves the checksums branch a run stopped during step 5 left checked out. */
export function leaveChecksumsBranch(version, cwd = root) {
  // Back on main, this run reaches step 5 again and pushes onto that PR instead of stopping at the main check.
  // Stopped after the merge, the setup's fast-forward brings in the merged checksums, and step 5 finds them on main.
  if (run('git', ['rev-parse', '--abbrev-ref', 'HEAD'], { cwd }).trim().startsWith(`chore/v${version}-checksums-`)) {
    // checkout -f would throw away any other edit; the release files it skips are written again by this run.
    const changes = uncommittedChanges(cwd);
    if (changes) throw new Error(`Working tree has uncommitted tracked changes on a checksums branch; commit or stash them before running this:\n${changes}`);
    run('git', ['checkout', '-f', 'main'], { cwd });
    log('setup', 'was on a checksums branch from a stopped run; checked out main');
  }
}

/**
 * Step 5: commits the files the release records on a checksums branch, opens (or reuses) its PR and merges it
 * once its CI passes, then deletes the branch. Skipped when they are already on main.
 */
export function checksumsPr(version, cwd = root) {
  const git = (args) => run('git', args, { cwd });
  // The notices and the Android console bundle come from the Windows preparation (prepare-windows-release.mjs);
  // the npm shim's tracked notices copy is written in step 2. Leaving any of them out would stop the next run's clean-tree check.
  const recorded = ['web/public/downloads/SHA256SUMS', `web/public/downloads/SHA256SUMS-v${version}.txt`,
    'web/public/downloads/THIRD_PARTY_NOTICES.html', `web/public/downloads/noyce-android-console-v${version}.json`,
    'npm/noyce/THIRD_PARTY_NOTICES.html'];
  // Merged checksums branches, locally and on origin; a re-run finds none left.
  const deleteChecksumsBranches = () => {
    const pattern = `chore/v${version}-checksums-*`;
    for (const branch of git(['branch', '--list', '--format=%(refname:short)', pattern]).split('\n').filter(Boolean)) git(['branch', '-D', branch]);
    for (const line of git(['ls-remote', '--heads', 'origin', `refs/heads/${pattern}`]).split('\n').filter(Boolean)) {
      // GitHub deletes a merged PR's branch itself, so it can be gone by now.
      try { git(['push', 'origin', '--delete', line.split('\t')[1].replace('refs/heads/', '')]); } catch {}
    }
  };
  if (!git(['status', '--porcelain', '--', ...recorded]).trim()) {
    log('release', 'checksums, notices and console bundle already on main (re-run)');
    deleteChecksumsBranches();
  } else {
    const title = `chore(release): v${version} checksums`;
    // A run that was stopped mid-way can leave its PR open: push onto that branch instead of opening a second one.
    const open = JSON.parse(run('gh', ['pr', 'list', '--state', 'open', '--base', 'main', '--search', `"${title}" in:title`, '--limit', '100', '--json', 'number,title,headRefName,url'], { cwd }))
      .find((pr) => pr.title === title);
    // A fresh branch otherwise, named uniquely so it never collides with a closed PR's branch.
    const branch = open?.headRefName ?? `chore/v${version}-checksums-${Date.now().toString(36)}`;
    let prNumber = open ? String(open.number) : '';
    try {
      git(['checkout', '-B', branch]);
      git(['add', ...recorded]);
      git(['commit', '-s', '-m', `${title}\n\nRecord SHA-256 checksums for all release assets, the third-party notices and the Android console bundle.`]);
      git(['push', '--force', 'origin', branch]);
      if (open) {
        log('release', `checksums PR (reused): ${open.url}`);
      } else {
        const prUrl = run('gh', ['pr', 'create', '--base', 'main', '--head', branch, '--title', title,
          '--body', 'Record SHA-256 checksums for all release assets.'], { cwd }).trim();
        log('release', `checksums PR: ${prUrl}`);
        prNumber = prUrl.split('/').pop();
      }
      // Never merge without a watched, green CI run of this exact commit, and merge only that commit.
      const checkedHead = git(['rev-parse', 'HEAD']).trim();
      waitForBranchCi(branch, checkedHead);
      run('gh', ['pr', 'merge', prNumber, '--squash', '--delete-branch=false', '--match-head-commit', checkedHead], { cwd });
    } catch (error) {
      // Back to main, with the PR closed, so a re-run starts from the same place instead of stopping on this branch.
      git(['checkout', '-f', 'main']);
      try { git(['pull', '--ff-only', 'origin', 'main']); } catch { /* the next run fast-forwards */ }
      if (prNumber) closeUnlessMerged(prNumber);
      throw error;
    }
    git(['checkout', 'main']);
    git(['pull', '--ff-only', 'origin', 'main']);
    deleteChecksumsBranches();
    log('release', 'checksums PR merged and its branch deleted');
  }
}

/**
 * Whether the site at `baseUrl` serves `dir`'s copy of every file in `names` under /downloads, asked up to `attempts`
 * times, `waitMs` apart: production can take a moment to serve a new deployment.
 */
export async function siteServes(baseUrl, dir, names, attempts = 1, waitMs = 10_000) {
  const serves = async (name) => {
    try {
      const response = await fetch(new URL(`/downloads/${name}`, baseUrl), { cache: 'no-store' });
      return response.ok && Buffer.from(await response.arrayBuffer()).equals(readFileSync(path.join(dir, name)));
    } catch {
      return false;
    }
  };
  for (let attempt = 1; ; attempt++) {
    if ((await Promise.all(names.map(serves))).every(Boolean)) return true;
    if (attempt >= attempts) return false;
    await delay(waitMs);
  }
}

/** The body of CHANGELOG.md's `## <version>` section, its `###` subsections included; '' when there is none. */
export function releaseNotes(changelog, version) {
  const lines = changelog.split(/\r?\n/);
  const start = lines.findIndex((line) => line === `## ${version}` || line.startsWith(`## ${version} `));
  if (start < 0) return '';
  const end = lines.findIndex((line, i) => i > start && line.startsWith('## '));
  return lines.slice(start + 1, end < 0 ? undefined : end).join('\n').trim();
}

/**
 * What is wrong with web/node_modules for building the site, or '' when it matches web/package-lock.json
 * (npm ci records what it installed in node_modules/.package-lock.json).
 */
export function staleWebInstall(webDir) {
  const installedLock = path.join(webDir, 'node_modules', '.package-lock.json');
  if (!existsSync(installedLock)) return 'web/node_modules is missing';
  const installed = JSON.parse(readFileSync(installedLock, 'utf8')).packages ?? {};
  const stale = Object.entries(JSON.parse(readFileSync(path.join(webDir, 'package-lock.json'), 'utf8')).packages ?? {})
    .filter(([name, wanted]) => name && !wanted.optional && installed[name]?.version !== wanted.version)
    .map(([name]) => name.replace(/^node_modules\//, ''));
  return stale.length ? `web/node_modules does not match web/package-lock.json (${stale.slice(0, 3).join(', ')}${stale.length > 3 ? ', ...' : ''})` : '';
}

/** `sha256sum` output for every file in `dir` but those named in `skip`, sorted by name. */
export function sha256Lines(dir, skip) {
  return readdirSync(dir)
    .filter((name) => !skip.includes(name))
    .sort()
    .map((name) => `${createHash('sha256').update(readFileSync(path.join(dir, name))).digest('hex')}  ${name}`)
    .join('\n') + '\n';
}

/**
 * Throws unless `file` has the SHA-256 that SHA256SUMS `lines` lists for its name. Third-party code (the site build's
 * npm dependencies, vercel) runs after the checksums are made, so each upload checks its files again first.
 */
export function assertListedSha256(file, lines) {
  const name = path.basename(file);
  const listed = lines.split('\n').find((line) => line.slice(66) === name)?.slice(0, 64);
  if (!listed || !existsSync(file) || createHash('sha256').update(readFileSync(file)).digest('hex') !== listed) {
    throw new Error(`${file}: ${name} is not the file SHA256SUMS lists. Something that ran after the checksums were made changed it; nothing more was uploaded.`);
  }
}

/**
 * Throws unless both SHA256SUMS files in `dir` are `lines` and every file they list, but those in `skip`, is in `dir`
 * unchanged (assertListedSha256); with `only`, also unless `dir` holds nothing else, as for a folder uploaded whole.
 */
export function assertChecksums(dir, lines, version, { skip = [], only = false } = {}) {
  const sums = ['SHA256SUMS', `SHA256SUMS-v${version}.txt`];
  for (const name of sums) {
    if (!existsSync(path.join(dir, name)) || readFileSync(path.join(dir, name), 'utf8') !== lines) throw new Error(`${path.join(dir, name)}: ${name} changed after finish wrote it; nothing more was uploaded.`);
  }
  const listed = lines.split('\n').filter(Boolean).map((line) => line.slice(66));
  for (const name of listed.filter((name) => !skip.includes(name))) assertListedSha256(path.join(dir, name), lines);
  const extra = only ? readdirSync(dir).filter((name) => !listed.includes(name) && !sums.includes(name)) : [];
  if (extra.length) throw new Error(`${dir} holds ${extra.join(', ')}, which SHA256SUMS does not list; nothing more was uploaded.`);
}

/**
 * Throws when this run's SHA256SUMS lines (`fresh`) differ from the ones main records for `version` and its GitHub
 * release is published: a re-run would then open a second checksums PR and replace the live SHA256SUMS. Passing
 * --android-apk on one run and not the other is the usual cause.
 */
export function assertPublishedChecksumsKept(version, fresh, cwd = root) {
  const recorded = spawnSync('git', ['show', `HEAD:web/public/downloads/SHA256SUMS-v${version}.txt`], { cwd, encoding: 'utf8' });
  if (recorded.status !== 0 || recorded.stdout === fresh) return; // not recorded yet (the first run), or unchanged
  const view = spawnSync('gh', ['release', 'view', `v${version}`, '--json', 'isDraft'], { cwd, encoding: 'utf8' });
  if (view.status !== 0 && !/release not found/i.test(view.stderr)) throw new Error(`Could not check whether GitHub release v${version} is published (gh release view), and this run's checksums differ from main's; try again.`);
  if (view.status !== 0 || JSON.parse(view.stdout).isDraft) return;
  const sums = (text) => new Map(text.split('\n').filter(Boolean).map((line) => line.split('  ').reverse()));
  const [was, now] = [sums(recorded.stdout), sums(fresh)];
  const list = (names, what) => (names.length ? [`${names.join(', ')} ${what}`] : []);
  const diff = [
    ...list([...was.keys()].filter((name) => !now.has(name)), 'missing this time'),
    ...list([...now.keys()].filter((name) => !was.has(name)), 'not in the published set'),
    ...list([...now.keys()].filter((name) => was.has(name) && was.get(name) !== now.get(name)), 'with another SHA-256'),
  ];
  throw new Error(`GitHub release v${version} is published, so its checksums cannot change, but this run's differ from SHA256SUMS-v${version}.txt on main: ${diff.join('; ')}. Run this again with the flags the run that published it used (pass the same APK to --android-apk if it had one).`);
}

/**
 * Throws unless the two files the checksums PR commits that SHA256SUMS does not list are unchanged: the Android console
 * bundle is the one the signed manifest names, and the npm shim's notices copy is `downloads`' THIRD_PARTY_NOTICES.html
 * (which assertChecksums checks). Third-party code runs after finish checked them, as for assertChecksums.
 */
export function assertUnlistedUnchanged(downloads, manifest, version, npmNotices) {
  const bundle = path.join(downloads, `noyce-android-console-v${version}.json`);
  const changed = [];
  try { assertManifestInstallers(manifest, { 'android-console': readFileSync(bundle) }); } catch { changed.push(bundle); }
  if (!existsSync(npmNotices) || !readFileSync(npmNotices).equals(readFileSync(path.join(downloads, 'THIRD_PARTY_NOTICES.html')))) changed.push(npmNotices);
  if (changed.length) throw new Error(`${changed.join(', ')} changed after finish checked it; nothing more was uploaded.`);
}

// The signed manifest must name the exact installers and console bundle this release ships.
export function assertManifestInstallers(manifest, bytesByPlatform) {
  for (const [platform, bytes] of Object.entries(bytesByPlatform)) {
    if (manifest?.platforms?.[platform]?.sha256?.trim().toLowerCase() !== createHash('sha256').update(bytes).digest('hex')) {
      throw new Error(`latest.json's ${platform} entry is not the file this release ships. Sign the manifest prepare-windows-release.mjs wrote for this run.`);
    }
  }
}

// Throws when npm/ in the checkout at `cwd` differs from `tagCommit`. The shim's notices copy is left out:
// the checksums PR commits it after the tag, and a re-run must still pass. `published` ('yes', 'no' or
// 'unknown', asked only then) says whether the tag can still move.
export function assertNpmUnchanged(tagCommit, cwd, published = () => 'unknown') {
  const diff = spawnSync('git', ['diff', '--quiet', tagCommit, 'HEAD', '--', 'npm', ':!npm/noyce/THIRD_PARTY_NOTICES.html'], { cwd });
  if (diff.status === 1) {
    const move = 'move the tag to the new commit and prepare again (cut-release, "Moving the tag")';
    const revert = 'revert the npm/ change on main through a PR, finish this release, then land the change again for the next version';
    const state = published();
    const fix = state === 'no' ? `Nothing is published yet, so ${move}.` : state === 'yes' ? `This version is already published, so the tag cannot move: ${revert}.` : `If nothing is published for this version yet, ${move}; otherwise ${revert}.`;
    throw new Error(`npm/ changed after the tag, so these packages would not match the tagged commit. ${fix}`);
  }
  if (diff.status !== 0) throw new Error(`git diff ${tagCommit} HEAD -- npm failed: ${diff.stderr}`);
}

/**
 * Throws unless `version_signature` and every `asset_signature` in the manifest verify with the update
 * public key (64 hex), and each `signature` verifies over the raw bytes given for its platform, the
 * bytes the desktop checks before it installs (crates/daemon/src/update.rs, verify_downloaded_bytes).
 */
export function assertManifestSignatures(manifest, keyHex, bytesByPlatform = {}) {
  const publicKey = createPublicKey({ key: { kty: 'OKP', crv: 'Ed25519', x: Buffer.from(keyHex, 'hex').toString('base64url') }, format: 'jwk' });
  const valid = (message, signature) => /^[0-9a-f]{128}$/i.test(signature?.trim() ?? '') && verify(null, Buffer.from(message), publicKey, Buffer.from(signature.trim(), 'hex'));
  const unsigned = [
    ...(valid(`noyce-update-version:${manifest?.version}`, manifest?.version_signature) ? [] : ['version_signature']),
    ...Object.entries(manifest?.platforms ?? {})
      .filter(([platform, asset]) => !valid(`noyce-update-asset:v1\n${manifest.version}\n${platform}\n${asset?.sha256?.trim().toLowerCase()}`, asset?.asset_signature))
      .map(([platform]) => platform),
    ...Object.entries(bytesByPlatform)
      .filter(([platform, bytes]) => !valid(bytes, manifest?.platforms?.[platform]?.signature))
      .map(([platform]) => `${platform} signature`),
  ];
  if (unsigned.length) throw new Error(`latest.json does not verify with NOYCE_UPDATE_PUBLIC_KEY (${unsigned.join(', ')}); sign it again before releasing.`);
}

// The manifest is for this version and names at least one asset; assertManifestSignatures checks its signatures.
export function assertSignedManifest(manifest, expectedVersion) {
  if (manifest?.version !== expectedVersion || !Object.keys(manifest?.platforms ?? {}).length) {
    throw new Error('web/public/downloads/latest.json is not a signed manifest for this version.');
  }
}

/**
 * Downloads the release and npm artifacts of `releaseRuns` (RUN_WORKFLOWS flag to run id) into `dir`, then checks again that
 * each run built `tagCommit` on its attempt in `attempts`: a re-run started since the first check replaces its files as its
 * jobs upload them, mid-download too.
 */
export function downloadRunFiles(releaseRuns, tagCommit, attempts, dir) {
  run('gh', downloadArgs(releaseRuns['--package-run'], ARTIFACTS.release, dir));
  run('gh', downloadArgs(releaseRuns['--npm-run'], ARTIFACTS.npm, dir));
  assertRunsBuilt(releaseRuns, tagCommit, attempts);
}

async function main() {
// --package-run <id>@<attempt> --npm-run <id>@<attempt>: the release-build.yml and npm-release-build.yml runs, and the
// attempt each passed on, as prepare-windows-release.mjs printed them. It also required a ci.yml run of that commit to
// pass; finish needs no more of it.
const packageRun = parseRunAttempt(argValue('--package-run'), '--package-run');
const npmRun = parseRunAttempt(argValue('--npm-run'), '--npm-run');
const [packageRunId, npmRunId] = [packageRun.id, npmRun.id];
const key = updatePublicKey();
version = JSON.parse(readFileSync(path.join(root, 'web/package.json'), 'utf8')).version;
if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`web/package.json has a non-stable version: ${version}`);
log('setup', `targeting v${version}`);
const androidName = androidFile(version);
if (process.argv.includes('--android-apk') && (!androidApk || path.basename(androidApk) !== androidName || !statSync(androidApk, { throwIfNoEntry: false })?.isFile())) {
  throw new Error(`Pass the signed ${androidName} to --android-apk.`);
}

// --- Precondition: the signed update manifest must already exist ---
const downloads = path.join(root, 'web/public/downloads');
if (!existsSync(path.join(downloads, 'latest.json'))) {
  throw new Error(
    'latest.json is missing from web/public/downloads. Run prepare-windows-release.mjs, then sign the ' +
    'manifest with sign-update-manifest.mjs and the maintainer-held private key. ' +
    'This script never touches that key and will not proceed without its output.',
  );
}
const manifest = JSON.parse(readFileSync(path.join(downloads, 'latest.json'), 'utf8'));
assertSignedManifest(manifest, version);
assertManifestSignatures(manifest, key);
if (!dryRun) leaveChecksumsBranch(version);
// The release files prepare-windows-release.mjs brought down are ignored or skipped by uncommittedChanges; the checksums PR commits them.
// Step 2 rewrites the npm shim's tracked notices copy, so a re-run after a later gate failed finds it changed.
if (uncommittedChanges(root)) {
  throw new Error('Working tree has uncommitted tracked changes. Commit or stash before running this.');
}
if (run('git', ['rev-parse', '--abbrev-ref', 'HEAD']).trim() !== 'main') {
  throw new Error('Must run from main (the version bump must already be merged).');
}
run('git', ['fetch', 'origin', 'main']);
if (run('git', ['rev-parse', 'HEAD']).trim() !== run('git', ['rev-parse', 'origin/main']).trim()) {
  // Behind only (a run stopped after its checksums PR merged, or main moved on): catch up.
  if (dryRun || spawnSync('git', ['merge-base', '--is-ancestor', 'HEAD', 'origin/main'], { cwd: root }).status !== 0) {
    throw new Error('Local main is not up to date with origin/main. Run: git pull --ff-only origin main');
  }
  run('git', ['merge', '--ff-only', 'origin/main']);
  log('setup', 'fast-forwarded main to origin/main');
}
// Step 4 builds the site, after the tag; a missing or old install would stop the release there.
// Checked after the fast-forward, so it reads the lockfile the site is built from.
const install = staleWebInstall(path.join(root, 'web'));
if (install) throw new Error(`${install}. Run: cd web && npm ci`);
run('git', ['fetch', '--tags', 'origin']);
let tagExists = true;
try { run('git', ['rev-parse', `v${version}`]); } catch { tagExists = false; }
if (!tagExists) throw new Error(`Tag v${version} not found. Tag the release commit after the smoke test and signing.`);
const tagCommit = run('git', ['rev-parse', `v${version}^{commit}`]).trim();
// Only a commit on main ships (main was fetched above).
try { run('git', ['merge-base', '--is-ancestor', tagCommit, 'origin/main']); } catch { throw new Error(`Tag v${version} (${tagCommit}) is not on origin/main.`); }
// npm packages are assembled from this checkout, so it must match the tag there.
assertNpmUnchanged(tagCommit, root, () => {
  const states = [releaseState(version), npmState(JSON.parse(readFileSync(path.join(root, 'npm/noyce/package.json'), 'utf8')).name, version)];
  return states.includes('yes') ? 'yes' : states.every((state) => state === 'no') ? 'no' : 'unknown';
});
log('setup', 'preconditions OK: signed manifest present, main up to date, tag exists');

// --- Step 1: wait for the two build runs; they must have built the tagged commit ---
// A ci.yml run passed as --package-run is refused: its artifacts share a run with third-party test code. So is a run
// re-run after prepare, whose files are not the ones it checked and the owner signed.
const releaseRuns = { '--package-run': packageRunId, '--npm-run': npmRunId };
const attempts = { '--package-run': packageRun.attempt, '--npm-run': npmRun.attempt };
assertRunsBuilt(releaseRuns, tagCommit, attempts);
if (!dryRun) {
  log('build', `waiting on release-build.yml run ${packageRunId} and npm-release-build.yml run ${npmRunId}`);
  waitForRun(packageRunId);
  waitForRun(npmRunId);
} else {
  log('dry-run', `would reuse release-build.yml run ${packageRunId} and npm-release-build.yml run ${npmRunId}`);
  log('done', `dry run finished for v${version}: preconditions OK, nothing changed`);
  return;
}

// Several gigabytes of artifacts. Fixed names, cleared now and removed in finally: a run killed
// outright (Ctrl-C skips finally) leaves its folders only until the next run reaches this point.
const stage = tempDir(`noyce-release-v${version}`);
const managers = tempDir(`noyce-package-managers-v${version}`);
const artifacts = path.join(stage, 'artifacts');
const final = path.join(stage, 'final');
mkdirSync(artifacts);
mkdirSync(final);

// --- Step 2: download and assemble npm platform packages ---
try {
  downloadRunFiles(releaseRuns, tagCommit, attempts, artifacts);

  // The Windows x64 files come from this run too (release-build.yml lists them), and must be the installers the owner signed.
  const windowsX64 = path.join(artifacts, 'release-windows-x64');
  cpSync(windowsX64, downloads, { recursive: true });
  const consoleBundle = path.join(downloads, `noyce-android-console-v${version}.json`);
  if (ensureConsoleBundle(consoleBundle, tagCommit, version)) log('assemble', `rebuilt ${path.basename(consoleBundle)} from ${tagCommit}`);
  const shipped = {
    'win32-x64': readFileSync(path.join(downloads, 'Noyce-Setup.exe')),
    ...Object.fromEntries(Object.entries(updateFiles(version)).map(([key, { from }]) => [key, readFileSync(path.join(artifacts, from))])),
    ...(androidApk ? { android: readFileSync(androidApk) } : {}),
    'android-console': readFileSync(consoleBundle),
  };
  if (manifest.platforms.android && !androidApk) throw new Error(`latest.json offers ${androidName}: pass it to --android-apk.`);
  assertManifestInstallers(manifest, shipped);
  assertManifestSignatures(manifest, key, shipped);

  const extracted = path.join(stage, 'extract');
  mkdirSync(extracted, { recursive: true });
  const nativeTargets = {
    'native-aarch64-apple-darwin': ['darwin-arm64', `noyce-v${version}-darwin-aarch64.tar.gz`],
    'native-x86_64-apple-darwin': ['darwin-x64', `noyce-v${version}-darwin-x86_64.tar.gz`],
    'native-aarch64-unknown-linux-gnu': ['linux-arm64', `noyce-v${version}-linux-aarch64.tar.gz`],
    'native-x86_64-unknown-linux-gnu': ['linux-x64', `noyce-v${version}-linux-x86_64.tar.gz`],
  };
  const platformBins = {}; // platform -> local binary path
  for (const [artifactDir, [platform, tarName]] of Object.entries(nativeTargets)) {
    const dest = path.join(extracted, platform);
    mkdirSync(dest, { recursive: true });
    // Extract from inside dest: Git's tar mangles a Windows path given to -C, and --force-local covers only -f.
    run(TAR, [...TAR_LOCAL, '-xzf', path.join(artifacts, artifactDir, tarName)], { cwd: dest });
    platformBins[platform] = path.join(dest, 'noyce');
  }
  platformBins['win32-arm64'] = path.join(artifacts, 'npm-extra-win32-arm64', 'noyce.exe');
  platformBins['linux-x64-musl'] = path.join(artifacts, 'npm-extra-linux-x64-musl', 'noyce');
  platformBins['win32-x64'] = path.join(downloads, 'noyce.exe'); // from the release-windows-x64 artifact above
  for (const binary of Object.values(platformBins)) assertEmbedsKey(binary, key);

  for (const [platform, binaryPath] of Object.entries(platformBins)) {
    const pkgDir = path.join(root, 'npm/platform', platform);
    const binName = platform.startsWith('win32-') ? 'noyce.exe' : 'noyce';
    mkdirSync(path.join(pkgDir, 'bin'), { recursive: true });
    cpSync(binaryPath, path.join(pkgDir, 'bin', binName));
    if (!platform.startsWith('win32-')) chmodSync(path.join(pkgDir, 'bin', binName), 0o755);
    cpSync(path.join(root, 'LICENSE'), path.join(pkgDir, 'LICENSE'));
    cpSync(path.join(downloads, 'THIRD_PARTY_NOTICES.html'), path.join(pkgDir, 'THIRD_PARTY_NOTICES.html'));
  }
  cpSync(path.join(root, 'LICENSE'), path.join(root, 'npm/noyce/LICENSE'));
  cpSync(path.join(downloads, 'THIRD_PARTY_NOTICES.html'), path.join(root, 'npm/noyce/THIRD_PARTY_NOTICES.html'));
  log('assemble', 'all 7 npm/platform/* packages populated');

  // --- Step 4: stage everything, checksums, gates ---
  const desktopArtifactDirs = {
    'desktop-ubuntu-22.04-x64': [
      ['deb/x64', `noyce-desktop_${version}_amd64.deb`],
      ['zip/linux/x64', `Noyce-linux-x64-${version}.zip`],
    ],
    'desktop-macos-15-intel-x64': [
      ['dmg/x64', `Noyce-${version}-x64.dmg`],
      ['zip/darwin/x64', `Noyce-darwin-x64-${version}.zip`],
    ],
    'desktop-macos-15-arm64': [
      ['dmg/arm64', `Noyce-${version}-arm64.dmg`],
      ['zip/darwin/arm64', `Noyce-darwin-arm64-${version}.zip`],
    ],
    // Windows on ARM: built natively in CI. Its installer is in latest.json as win32-arm64 (checked above).
    'desktop-windows-11-arm-arm64': [
      ['inno/arm64', 'Noyce-Setup-arm64.exe'],
      ['zip/win32/arm64', `Noyce-win32-arm64-${version}.zip`],
    ],
  };
  for (const [artifactName, entries] of Object.entries(desktopArtifactDirs)) {
    for (const [subpath, fileName] of entries) {
      cpSync(path.join(artifacts, artifactName, subpath, fileName), path.join(final, fileName));
    }
  }
  for (const [artifactDir, [, tarName]] of Object.entries(nativeTargets)) {
    cpSync(path.join(artifacts, artifactDir, tarName), path.join(final, tarName));
  }
  // --- Step 3: the command-line archives npm-release-build.yml built ---
  for (const [artifact, fileName] of [['cli-archive-win32-arm64', `Noyce-v${version}-windows-arm64-cli.zip`], ['cli-archive-linux-x64-musl', `noyce-v${version}-linux-x86_64-musl.tar.gz`]]) {
    cpSync(path.join(artifacts, artifact, fileName), path.join(final, fileName));
  }
  cpSync(windowsX64, final, { recursive: true }); // its Windows-only SHA256SUMS-vX.Y.Z.txt is rewritten below
  for (const name of ['latest.json', 'LICENSE']) cpSync(path.join(downloads, name), path.join(final, name));
  if (androidApk) cpSync(androidApk, path.join(final, androidName));
  mkdirSync(path.join(stage, 'npm-tarballs'), { recursive: true });
  for (const dir of ['noyce', ...readdirSync(path.join(root, 'npm/platform')).map((p) => `platform/${p}`)]) {
    run('npm', ['pack', '--silent', '--pack-destination', path.join(stage, 'npm-tarballs'), `./${dir}`], { cwd: path.join(root, 'npm') });
  }
  for (const platform of readdirSync(path.join(root, 'npm/platform')).filter((p) => !p.startsWith('win32-'))) {
    restoreExecBit(path.join(stage, 'npm-tarballs', npmTarballName(`@noycedev/cli-${platform}`)));
  }
  for (const name of readdirSync(path.join(stage, 'npm-tarballs'))) cpSync(path.join(stage, 'npm-tarballs', name), path.join(final, name));

  for (const name of readdirSync(final)) {
    if (name !== androidName) cpSync(path.join(final, name), path.join(downloads, name));
  }

  const checksumLines = sha256Lines(final, ['SHA256SUMS', `SHA256SUMS-v${version}.txt`]);
  assertPublishedChecksumsKept(version, checksumLines);
  writeFileSync(path.join(downloads, 'SHA256SUMS'), checksumLines);
  writeFileSync(path.join(downloads, `SHA256SUMS-v${version}.txt`), checksumLines);
  writeFileSync(path.join(final, 'SHA256SUMS'), checksumLines);
  writeFileSync(path.join(final, `SHA256SUMS-v${version}.txt`), checksumLines);
  log('assemble', 'regenerated SHA256SUMS over the complete asset set');

  // Gates: never proceed past this point on failure. check-release-versions reads the built site.
  // The default dist folder: another one would rewrite the tracked web/next-env.d.ts and fail the next run's clean-tree check.
  const { NOYCE_NEXT_DIST_DIR: _distDir, ...buildEnv } = process.env;
  run('npm', ['run', 'build'], { cwd: path.join(root, 'web'), env: buildEnv });
  run('node', ['scripts/check-release-versions.mjs', '--artifacts']);
  run('node', ['check-release.cjs'], { cwd: path.join(root, 'npm') });
  run('node', ['smoke-release.cjs'], { cwd: path.join(root, 'npm') });
  log('verify', 'all release gates passed');
  // The site build ran web's npm dependencies: check what the checksums PR, the release and the deploy take from here.
  assertChecksums(downloads, checksumLines, version, { skip: [androidName] });
  const npmNotices = path.join(root, 'npm/noyce/THIRD_PARTY_NOTICES.html');
  assertUnlistedUnchanged(downloads, manifest, version, npmNotices);

  // --- Step 5: checksums PR ---
  checksumsPr(version);

  // --- Step 6: GitHub release ---
  // --target is the commit the tag points to (tagCommit, above): an annotated tag's own object id makes the
  // GitHub releases API fail with HTTP 500 (seen on 1.3.4, 1.3.5 and 1.3.6).
  const notesPath = path.join(stage, 'notes.md');
  writeFileSync(notesPath, releaseNotes(readFileSync(path.join(root, 'CHANGELOG.md'), 'utf8'), version) || `Noyce v${version}`);
  // Every file the release uploads, and nothing else, as SHA256SUMS lists it.
  assertChecksums(final, checksumLines, version, { only: true });
  const updated = publishRelease(version, readdirSync(final).map((name) => path.join(final, name)), notesPath, tagCommit);
  log('release', `GitHub release v${version} ${updated ? 'updated' : 'created'} with ${readdirSync(final).length} assets`);

  // --- Step 7: website ---
  // A re-run skips the deploy when production already serves this release's signed manifest and checksums.
  const { baseUrl } = JSON.parse(readFileSync(path.join(root, 'web/branding.json'), 'utf8'));
  const served = ['latest.json', 'SHA256SUMS'];
  if (await siteServes(baseUrl, downloads, served)) {
    log('release', 'website already serves this release; skipping the deploy');
  } else {
    assertChecksums(downloads, checksumLines, version, { skip: [androidName] });
    assertUnlistedUnchanged(downloads, manifest, version, npmNotices);
    // An exact version, the one the cut-release skill's manual deploy uses: npx runs whatever a range resolves to on the day.
    run('npx', ['vercel@69.5.0', 'deploy', '--prod', '--yes'], { cwd: root });
    // vercel can exit 0 without production serving this deploy (another linked project, a failed alias).
    if (!await siteServes(baseUrl, downloads, served, 12)) {
      throw new Error(`vercel deploy finished, but ${baseUrl} still does not serve this release's ${served.join(' and ')} after 2 minutes. Check the deployment, then run this again.`);
    }
    log('release', 'website deployed to production');
  }
  // Every README download link must resolve now that the assets and the site are live.
  run('node', ['scripts/check-download-links.mjs']);
  log('verify', 'README download links resolve');

  // --- Step 7b: Scoop bucket and Homebrew tap ---
  // Both point at this release's assets by URL and SHA-256, so they follow the upload. vercel ran last: check again.
  assertChecksums(downloads, checksumLines, version, { skip: [androidName] });
  try {
    const scoopDir = path.join(managers, 'scoop-noyce');
    const brewDir = path.join(managers, 'homebrew-noyce');
    run('gh', ['repo', 'clone', 'NoyceDev/scoop-noyce', scoopDir, '--', '--depth', '1']);
    run('gh', ['repo', 'clone', 'NoyceDev/homebrew-noyce', brewDir, '--', '--depth', '1']);
    run('node', ['scripts/release/package-managers.mjs', path.join(downloads, `SHA256SUMS-v${version}.txt`), scoopDir, brewDir]);
    for (const dir of [scoopDir, brewDir]) {
      if (!run('git', ['status', '--porcelain'], { cwd: dir }).trim()) { log('release', `${path.basename(dir)} already at v${version}`); continue; }
      run('git', ['commit', '-am', `Noyce ${version}`, '-s'], { cwd: dir });
      run('git', ['push', 'origin', 'HEAD'], { cwd: dir });
      log('release', `${path.basename(dir)} updated to v${version}`);
    }
  } finally {
    rmSync(managers, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
  }

  // --- Step 8: npm publish ---
  if (!skipPublish) {
    const npmDir = path.join(root, 'npm');
    for (const dir of readdirSync(path.join(npmDir, 'platform')).map((p) => `platform/${p}`).concat(['noyce'])) {
      const name = JSON.parse(readFileSync(path.join(npmDir, dir, 'package.json'), 'utf8')).name;
      let current = '0.0.0';
      try { current = npm(['view', name, 'version']).trim(); } catch { /* unpublished */ }
      if (current === version) { log('publish', `${name}@${version} already published, skipping`); continue; }
      log('publish', `publishing ${name}@${version} (approve in your browser if npm asks)`);
      // The checked tarball, not the folder: npm publish on Windows would drop the binary's execute bit again.
      assertListedSha256(path.join(downloads, npmTarballName(name)), checksumLines);
      npm(['publish', path.join(downloads, npmTarballName(name)), '--access', 'public'], { cwd: npmDir, stdio: 'inherit' });
    }
    log('publish', 'all npm packages published');
    // Point the pre-rename packages at the new one. Only after the new
    // launcher is live at this version, so the pointer never names a package that is not there yet.
    const launcher = JSON.parse(readFileSync(path.join(npmDir, 'noyce', 'package.json'), 'utf8')).name;
    let live = '';
    try { live = npm(['view', launcher, 'version']).trim(); } catch { /* not visible yet */ }
    if (live !== version) {
      log('deprecate', `${launcher}@${version} is not visible on npm yet; re-run later to deprecate the pre-rename packages`);
    } else {
      const notice = `This package has moved. Install ${launcher} instead: npm install -g ${launcher}`;
      const legacy = ['gnomcode', ...readdirSync(path.join(npmDir, 'platform')).map((target) => `@gnomcode/cli-${target}`)];
      for (const name of legacy) {
        let current = '';
        try { current = npm(['view', name, 'deprecated']).trim(); } catch { log('deprecate', `${name} not found on npm, skipping`); continue; }
        if (current) { log('deprecate', `${name} already deprecated, skipping`); continue; }
        log('deprecate', `deprecating ${name} (approve in your browser if npm asks)`);
        npm(['deprecate', name, notice], { stdio: 'inherit' });
      }
    }
  } else {
    log('publish', 'skipped (--no-publish)');
  }
}
 finally {
  for (const dir of [stage, managers]) rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
}
log('done', `v${version} release finished`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => { console.error(error instanceof Error ? error.message : error); process.exitCode = 1; });
}
