#!/usr/bin/env node
// Bring the Windows release files down from CI and prepare the unsigned update manifest.
//
// Run at the merged release commit (HEAD, which must be on origin/main; main may have moved on), with an
// authenticated gh and NOYCE_UPDATE_PUBLIC_KEY set. It pushes the branch release/vX.Y.Z at HEAD, starts
// release-build.yml (the files that ship), ci.yml (package=true: every test, and the smoke and e2e tests of the same
// packages) and npm-release-build.yml on it, checks each run builds HEAD, and deletes the branch when it stops; or it
// reuses the runs given with --package-run, --ci-run and --npm-run that built HEAD (and deletes a branch an earlier
// prepare left). Stopped by Ctrl-C or SIGTERM, it cancels the runs it started and deletes the branch. It waits for all three to pass
// (the first failed job stops it and cancels the runs that have not passed; a job GitHub had no machine for is re-run),
// checks the Windows x64 and arm64 noyce.exe embed the update public key, and copies the Windows
// files from the release-build.yml run into web/public/downloads: Noyce-Setup.exe, Noyce-Setup-arm64.exe,
// noyce.exe, Noyce-vX.Y.Z-windows-x64.zip, THIRD_PARTY_NOTICES.html and SHA256SUMS-vX.Y.Z.txt.
// Beside them it puts the macOS, Linux and command-line packages Noyce updates itself from (update-files.mjs)
// and the Android app given with --android-apk. Then it writes an unsigned latest.json that names them all
// (prepare-update-manifest.mjs, add-packages-to-manifest.mjs). It never reads a private key, creates
// no tag and publishes nothing.
//
// Next: smoke-test the setup, sign latest.json (docs/release-signing.md), tag HEAD, then run
// finish-cross-platform-release.mjs with the --package-run and --npm-run <id>@<attempt> values this prints.
//
// Usage: node scripts/release/prepare-windows-release.mjs [--package-run <id> --ci-run <id> --npm-run <id>] [--android-apk <file>] [--dry-run]
import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, readFileSync, rmSync } from 'node:fs';
import { constants } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { androidFile, updateFiles } from './update-files.mjs';
import { ARTIFACTS, assertEmbedsKey, downloadArgs, assertNotReleased, assertRunBuilt, assertRunsBuilt, prepareFailureHint, RUN_WORKFLOWS, staleTagMessage, startRun, stopSignal, tempDir, tagCommitFromLsRemote, uncommittedChanges, updatePublicKey, waitForReleaseRuns, npmState, releaseState } from './release-runs.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const downloads = path.join(root, 'web/public/downloads');
const argValue = (name) => { const i = process.argv.indexOf(name); return i > 0 ? process.argv[i + 1] : undefined; };
// git's stderr goes into the error message, so a push or check expected to fail prints nothing by itself.
const git = (args) => execFileSync('git', args, { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
const node = (script) => execFileSync(process.execPath, [path.join(root, 'scripts/release', script), downloads, path.join(downloads, 'latest.json')], { stdio: 'inherit' });
const log = (message) => console.log(`[prepare-windows] ${message}`);

// A gate after the tag failed and the fix is a new commit: the old tag can move only while nothing for it is published.
function staleTagError(version, tagCommit, commit) {
  const { name } = JSON.parse(readFileSync(path.join(root, 'npm/noyce/package.json'), 'utf8'));
  return new Error(staleTagMessage({ version, tagCommit, commit, name, release: releaseState(version), npm: npmState(name, version) }));
}

const androidApk = argValue('--android-apk');
// --package-run, --ci-run and --npm-run (RUN_WORKFLOWS), each given to reuse a run or filled in as prepare starts it.
const flags = Object.keys(RUN_WORKFLOWS);
const runs = Object.fromEntries(flags.filter(argValue).map((flag) => [flag, argValue(flag)]));
const reuse = Object.keys(runs).length > 0;
// Set once prepare started a run for this release or found the given runs build this commit, so the hint below never names another run.
let started = false;
// Set once every run passed: from then on they are not running, so reusing them cannot help by itself.
let passed = false;
// The branch the runs are started on, once the version is known; deleted when prepare stops, however it stops.
let branch;
const deleteBranch = () => {
  if (!branch) return;
  try { git(['push', 'origin', `:refs/heads/${branch}`]); } catch (error) {
    if (!/does not exist/.test(error.stderr)) console.error(`Could not delete ${branch}; run: git push origin :refs/heads/${branch}`);
  }
};
// Cancels the runs prepare started and has not seen pass, once; false when there are none to cancel.
const cancelStarted = () => {
  if (reuse || passed) return false;
  for (const [flag, id] of Object.entries(runs)) {
    delete runs[flag];
    try { execFileSync('gh', ['run', 'cancel', id], { cwd: root, encoding: 'utf8', stdio: ['ignore', 'ignore', 'pipe'] }); console.error(`Cancelled run ${id}.`); } catch (error) {
      console.error(/completed/.test(error.stderr) ? `Run ${id} had already finished.` : `Could not cancel run ${id}; run: gh run cancel ${id}`);
    }
  }
  return true;
};
// A signal skips finally. Handled between polls; Ctrl-C in a terminal also stops the gh or git prepare waits on, and the
// catch below handles that.
for (const signal of ['SIGINT', 'SIGTERM']) {
  process.on(signal, () => {
    cancelStarted();
    deleteBranch();
    process.exit(128 + constants.signals[signal]);
  });
}
try {
  const dryRun = process.argv.includes('--dry-run');
  if (reuse && Object.keys(runs).length !== flags.length) throw new Error(`Pass all of ${flags.join(', ')}, or none.`);
  const key = updatePublicKey();
  const { version } = JSON.parse(readFileSync(path.join(root, 'web/package.json'), 'utf8'));
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`web/package.json has a non-stable version: ${version}`);
  if (androidApk && (path.basename(androidApk) !== androidFile(version) || !existsSync(androidApk))) throw new Error(`Pass the signed ${androidFile(version)} to --android-apk.`);
  if (!dryRun) branch = `release/v${version}`;
  // latest.json and the Android console bundle are made from this checkout, so it must be the commit CI builds.
  const commit = git(['rev-parse', 'HEAD']);
  // finish rewrites the npm shim's tracked notices copy; a finish that stopped early leaves it changed.
  if (uncommittedChanges(root)) throw new Error('Working tree has uncommitted tracked changes.');
  // The tag comes after the smoke test and signing; one that already exists must name this commit.
  const tagCommit = tagCommitFromLsRemote(git(['ls-remote', 'origin', `refs/tags/v${version}`, `refs/tags/v${version}^{}`]));
  if (tagCommit && tagCommit !== commit) throw staleTagError(version, tagCommit, commit);
  // Even at this commit: once released, rewriting latest.json unsigned would break Windows updates on the next deploy.
  assertNotReleased(version, releaseState(version));
  git(['fetch', 'origin', 'main']);
  try { git(['merge-base', '--is-ancestor', commit, 'origin/main']); } catch { throw new Error(`HEAD (${commit}) is not on origin/main; only a commit on main can be released.`); }
  if (reuse) {
    // Each flag must name a run of its own workflow: a ci.yml run as --package-run would ship files built beside third-party test code.
    assertRunsBuilt(runs, commit);
    started = true;
  }
  const named = () => flags.map((flag) => `${RUN_WORKFLOWS[flag]} run ${runs[flag]}`).join(', ');

  if (dryRun) {
    log(reuse ? `would reuse ${named()}` : `would push release/v${version} at ${commit} and start release-build.yml, ci.yml (package=true) and npm-release-build.yml on it`);
    log(`preconditions OK for v${version} at ${commit}`);
  } else {
    if (!reuse) {
      // A dispatched run builds its branch's head, and main may have moved on since the merge: start them on a branch at HEAD.
      // Forced: a branch an earlier prepare left at another commit (a kill, a failed delete) must not stop this one.
      git(['push', 'origin', `+${commit}:refs/heads/${branch}`]);
      for (const flag of flags) {
        // A run started for this release is cancelled with the new one if the branch moves.
        let run;
        try { run = startRun(RUN_WORKFLOWS[flag], branch, commit, flag === '--ci-run' ? ['package=true'] : [], Object.values(runs)); } catch (error) {
          // A run that started but could not be read (a network error, Ctrl-C) is cancelled or named like the others.
          if (error.runId) [runs[flag], started] = [error.runId, true];
          throw error;
        }
        runs[flag] = run.id;
        started = true;
        log(`started ${RUN_WORKFLOWS[flag]} run ${run.id}: ${run.url}`);
      }
    }
    log(`${named()} build ${commit}; waiting for all three to pass (about an hour)`);
    // The files that ship, every test on the release commit, and the npm binaries: all must pass before the tag,
    // since finish runs after it. The first failed job cancels the runs still going.
    const attempts = await waitForReleaseRuns(runs);
    passed = true;

    // The Windows artifacts land here; a run killed before its finally left it, so clear it now.
    // Cleared only here, so a --dry-run never empties a download another prepare is making.
    const work = tempDir(`noyce-windows-release-v${version}`);
    try {
      for (const [run, wanted] of [['--package-run', ARTIFACTS.prepare], ['--npm-run', ARTIFACTS.cli]]) {
        execFileSync('gh', downloadArgs(runs[run], wanted, work), { cwd: root, stdio: 'inherit' });
        // Artifacts belong to a run, not an attempt: a re-run started since it passed may have replaced them.
        assertRunBuilt(runs[run], commit, RUN_WORKFLOWS[run], attempts[run]);
      }
      // Each setup is built in the same job as the noyce.exe beside it, which check-inputs.cjs ties to the staged copy.
      assertEmbedsKey(path.join(work, 'release-windows-x64', 'noyce.exe'), key);
      assertEmbedsKey(path.join(work, 'release-windows-arm64', 'noyce.exe'), key);
      // release-build.yml lists the Windows x64 files; take the whole artifact.
      cpSync(path.join(work, 'release-windows-x64'), downloads, { recursive: true });
      for (const { name, from } of Object.values(updateFiles(version))) cpSync(path.join(work, from), path.join(downloads, name));
      if (androidApk) cpSync(androidApk, path.join(downloads, androidFile(version)));
      else rmSync(path.join(downloads, androidFile(version)), { force: true });
    } finally {
      rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
    }
    node('prepare-update-manifest.mjs');
    node('add-packages-to-manifest.mjs');
    log(`The update files for v${version} are in web/public/downloads with an unsigned latest.json.`);
    log(`Next: smoke-test Noyce-Setup.exe, sign latest.json (docs/release-signing.md), tag ${commit} as v${version}, then run`);
    // finish refuses a run re-run since: its files would not be the ones checked here and signed.
    log(`  node scripts/release/finish-cross-platform-release.mjs --package-run ${runs['--package-run']}@${attempts['--package-run']} --npm-run ${runs['--npm-run']}@${attempts['--npm-run']}${androidApk ? ` --android-apk ${androidApk}` : ''}`);
  }
} catch (error) {
  console.error(error instanceof Error ? error.message : 'Preparing the Windows release failed.');
  // A gh or git that Ctrl-C stopped: the signal handler does not run (Node exits once this ends), so cancel the runs
  // here, and offer to reuse them only if they were not cancelled.
  const stopped = stopSignal(error);
  // Stopped while starting the runs: GitHub may have accepted a dispatch whose run id prepare never read.
  const starting = !reuse && branch && flags.some((flag) => !runs[flag]);
  if (!(stopped && cancelStarted())) for (const line of prepareFailureHint(error, { runs, started, passed })) console.error(line);
  if (stopped && starting) console.error(`A run started as prepare stopped may not be listed above; check gh run list --branch ${branch} and cancel any still going.`);
  process.exitCode = stopped ? 128 + constants.signals[stopped] : 1;
} finally {
  // Runs check out their commit, so they and their re-runs do not need the branch.
  deleteBranch();
}
