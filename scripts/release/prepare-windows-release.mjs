#!/usr/bin/env node
// Bring the Windows release files down from CI and prepare the unsigned update manifest.
//
// Run from a checkout of the release tag vX.Y.Z (the merged version bump) with an authenticated
// gh. It starts ci.yml (package=true) and npm-release-build.yml on the tag, or reuses the runs
// given with --package-run and --npm-run, waits for the packaging jobs, and copies the Windows
// files from that ci.yml run into web/public/downloads: Noyce-Setup.exe, Noyce-Setup-arm64.exe,
// noyce.exe, Noyce-vX.Y.Z-windows-x64.zip, THIRD_PARTY_NOTICES.html and SHA256SUMS-vX.Y.Z.txt.
// Then it writes an unsigned latest.json with the win32-x64 and win32-arm64 entries
// (prepare-update-manifest.mjs, add-arm64-to-manifest.mjs). It never reads a private key and
// publishes nothing.
//
// Next: smoke-test the setup, sign latest.json (docs/release-signing.md), then run
// finish-cross-platform-release.mjs with the two run ids this prints.
//
// Usage: node scripts/release/prepare-windows-release.mjs [--package-run <id> --npm-run <id>] [--dry-run]
import { execFileSync } from 'node:child_process';
import { cpSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { assertRunBuilt, startRun, waitForPackaging } from './release-runs.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const downloads = path.join(root, 'web/public/downloads');
const argValue = (name) => { const i = process.argv.indexOf(name); return i > 0 ? process.argv[i + 1] : undefined; };
const git = (args) => execFileSync('git', args, { cwd: root, encoding: 'utf8' }).trim();
const node = (script) => execFileSync(process.execPath, [path.join(root, 'scripts/release', script), downloads, path.join(downloads, 'latest.json')], { stdio: 'inherit' });
const log = (message) => console.log(`[prepare-windows] ${message}`);

try {
  const dryRun = process.argv.includes('--dry-run');
  let packageRun = argValue('--package-run');
  let npmRun = argValue('--npm-run');
  if (Boolean(packageRun) !== Boolean(npmRun)) throw new Error('Pass both --package-run and --npm-run, or neither.');
  const { version } = JSON.parse(readFileSync(path.join(root, 'web/package.json'), 'utf8'));
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`web/package.json has a non-stable version: ${version}`);
  const tag = `v${version}`;
  git(['fetch', '--tags', 'origin']);
  let tagCommit;
  try { tagCommit = git(['rev-parse', `${tag}^{commit}`]); } catch { throw new Error(`Tag ${tag} not found. Merge the version bump and tag it first.`); }
  if (git(['rev-parse', 'HEAD']) !== tagCommit) throw new Error(`Check out ${tag} first: the update manifest is built from this checkout.`);
  if (git(['status', '--porcelain', '--untracked-files=no', '--', '.', ':!web/public/downloads'])) throw new Error('Working tree has uncommitted tracked changes.');

  if (dryRun) {
    log(packageRun ? `would reuse ci.yml run ${packageRun} and npm-release-build.yml run ${npmRun}` : `would start ci.yml (package=true) and npm-release-build.yml on ${tag}`);
    log(`preconditions OK for ${tag} (${tagCommit})`);
  } else {
    if (packageRun) {
      assertRunBuilt(packageRun, tagCommit);
      assertRunBuilt(npmRun, tagCommit);
    } else {
      packageRun = startRun('ci.yml', tag, tagCommit, ['package=true']);
      npmRun = startRun('npm-release-build.yml', tag, tagCommit);
    }
    log(`ci.yml run ${packageRun}, npm-release-build.yml run ${npmRun}; waiting for packaging (about 30 minutes)`);
    waitForPackaging(packageRun);

    const work = mkdtempSync(path.join(os.tmpdir(), 'noyce-windows-release-'));
    try {
      execFileSync('gh', ['run', 'download', packageRun, '-n', 'release-windows-x64', '-n', 'desktop-windows-11-arm-arm64', '--dir', work], { stdio: 'inherit' });
      for (const name of ['Noyce-Setup.exe', 'noyce.exe', `Noyce-v${version}-windows-x64.zip`, 'THIRD_PARTY_NOTICES.html', `SHA256SUMS-v${version}.txt`]) {
        cpSync(path.join(work, 'release-windows-x64', name), path.join(downloads, name));
      }
      cpSync(path.join(work, 'desktop-windows-11-arm-arm64', 'inno', 'arm64', 'Noyce-Setup-arm64.exe'), path.join(downloads, 'Noyce-Setup-arm64.exe'));
    } finally {
      rmSync(work, { recursive: true, force: true });
    }
    node('prepare-update-manifest.mjs');
    node('add-arm64-to-manifest.mjs');
    log(`Windows files for ${tag} are in web/public/downloads with an unsigned latest.json.`);
    log('Next: smoke-test Noyce-Setup.exe, sign latest.json (docs/release-signing.md), then run');
    log(`  node scripts/release/finish-cross-platform-release.mjs --package-run ${packageRun} --npm-run ${npmRun}`);
  }
} catch (error) {
  console.error(error instanceof Error ? error.message : 'Preparing the Windows release failed.');
  process.exitCode = 1;
}
