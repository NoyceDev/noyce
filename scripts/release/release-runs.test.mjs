import assert from 'node:assert/strict';
import test from 'node:test';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { clearTimeout, setTimeout } from 'node:timers';
import fs, { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { syncBuiltinESMExports } from 'node:module';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { updateFiles } from './update-files.mjs';
import { ARTIFACTS, assertBuiltCommit, assertRunBuilt, assertRunsBuilt, RUN_WORKFLOWS, cmdArgs, gotNoRunner, parseRunAttempt, assertNotReleased, assertEmbedsKey, newRun, pollForRun, prepareFailureHint, publishedState, releaseRunState, RunFailedError, runIdFromDispatch, staleTagMessage, startRun, stopSignal, tagCommitFromLsRemote, tempDir, uncommittedChanges, updatePublicKey, waitForReleaseRuns, waitForRun, releaseState } from './release-runs.mjs';

const job = (name, status = 'completed', conclusion = 'success') => ({ name, status, conclusion });
// GitHub names a job of a called workflow "<calling job> / <job>".
const packaged = [
  job('release build / desktop package (windows-latest / x64)'),
  job('release build / native archive (x86_64-unknown-linux-gnu)'),
  job('clippy + test (ubuntu-latest)'),
  job('device e2e (android emulator)'),
  job('desktop smoke (macOS arm64)'),
  job('console e2e (Windows release binary, 1/4)'),
];

test('releaseRunState waits for the whole run and every package job', () => {
  assert.equal(releaseRunState({ status: 'completed', jobs: packaged }), 'done');
  // A report-only job (continue-on-error) cannot hold up or fail a release.
  assert.equal(releaseRunState({ status: 'completed', jobs: [...packaged, job('handoff evals (report)', 'completed', 'failure')] }), 'done');
  assert.equal(releaseRunState({ status: 'in_progress', jobs: [...packaged, job('device e2e (ios simulator)', 'in_progress', '')] }), 'pending');
  // The smoke jobs are not listed until the packages they need are built.
  assert.equal(releaseRunState({ status: 'in_progress', jobs: packaged.slice(0, 4) }), 'pending');
  assert.equal(releaseRunState({ status: 'queued', jobs: [job('detect changed paths')] }), 'pending');
});

test('releaseRunState fails on any failed gating job or a run without the package jobs', () => {
  assert.equal(releaseRunState({ status: 'in_progress', jobs: [job('release build / native archive (aarch64-apple-darwin)', 'completed', 'failure'), job('release build / desktop package (macos-15 / arm64)', 'in_progress', '')] }), 'failed');
  // Test jobs on the release commit gate too, not only packaging.
  assert.equal(releaseRunState({ status: 'in_progress', jobs: [...packaged.slice(0, 2), job('clippy + test (windows-latest)', 'completed', 'failure')] }), 'failed');
  assert.equal(releaseRunState({ status: 'in_progress', jobs: [...packaged.slice(0, 2), job('device e2e (android emulator)', 'completed', 'failure')] }), 'failed');
  assert.equal(releaseRunState({ status: 'in_progress', jobs: [...packaged.slice(0, 2), job('release build / desktop package (windows-11-arm / arm64)', 'completed', 'cancelled')] }), 'failed');
  // package=false: the release build call is skipped.
  assert.equal(releaseRunState({ status: 'completed', jobs: [job('rustfmt'), job('release build', 'completed', 'skipped')] }), 'failed');
  // Every package job present but the release binary's e2e.
  assert.equal(releaseRunState({ status: 'completed', jobs: packaged.slice(0, -1) }), 'failed');
  assert.equal(releaseRunState({ status: 'completed', jobs: [job('rustfmt')] }), 'failed');
  // A gating job that was skipped did not run, so it did not pass.
  assert.equal(releaseRunState({ status: 'completed', jobs: [...packaged, job('rustfmt', 'completed', 'skipped')] }), 'failed');});

test('every ci.yml job a release run skips by design is one releaseRunState accepts as skipped', () => {
  const ci = readFileSync(new URL('../../.github/workflows/ci.yml', import.meta.url), 'utf8');
  // Each job block, from its two-space key to the next; its name and if: lines are its own.
  const skipped = ci.split(/\n(?=  [a-z][\w-]*:\n)/).flatMap((block) => {
    const name = /^    name: (.+)$/m.exec(block)?.[1];
    return name && /^    if: .*!inputs\.package/m.test(block) ? [name.trim()] : [];
  });
  assert.ok(skipped.length > 0, 'ci.yml has a job a release run skips');
  for (const name of skipped) {
    assert.equal(releaseRunState({ status: 'completed', jobs: [...packaged, job(name, 'completed', 'skipped')] }), 'done', name);
  }
});

test('releaseRunState passes a release run that leaves out the iOS simulator job, which it skips by design', () => {
  const ios = 'device e2e (ios simulator)';
  assert.equal(releaseRunState({ status: 'completed', jobs: [...packaged, job(ios, 'completed', 'skipped')] }), 'done');
  // It still gates when it runs and fails.
  assert.equal(releaseRunState({ status: 'completed', jobs: [...packaged, job(ios, 'completed', 'failure')] }), 'failed');
});

const runs = { '--package-run': '11', '--ci-run': '33', '--npm-run': '22' };
const built = {
  11: { status: 'completed', attempt: 1, jobs: [job('native archive (x86_64-unknown-linux-gnu)'), job('desktop package (windows-latest / x64)')] },
  33: { status: 'completed', attempt: 2, jobs: packaged },
  22: { status: 'completed', attempt: 1, jobs: [job('npm binary (win32-arm64)')] },
};
// Runs 11, 33 and 22 as `views` says, each list of views read one per poll; the last view repeats.
const viewer = (views) => (id) => (views[id].length > 1 ? views[id].shift() : views[id][0]);

test('waitForReleaseRuns says a package=false run built no packages instead of suggesting a rerun', async () => {
  // GitHub lists a skipped reusable workflow call as the calling job alone.
  const ci = { status: 'completed', conclusion: 'success', jobs: [job('rustfmt'), job('release build', 'completed', 'skipped'), job('desktop smoke (macOS ${{ matrix.arch }})', 'completed', 'skipped')] };
  const cancelled = [];
  await assert.rejects(waitForReleaseRuns(runs, 1, () => {}, viewer({ ...Object.fromEntries(Object.entries(built).map(([id, run]) => [id, [run]])), 33: [ci] }), (id) => cancelled.push(id)),
    (error) => !(error instanceof RunFailedError) && /Run 33 is not a package=true run/.test(error.message));
  assert.deepEqual(cancelled, []);
});

test('waitForReleaseRuns polls the three runs together until all pass, and returns the attempt each passed on', async () => {
  let waits = 0;
  const passed = await waitForReleaseRuns(runs, 5, () => waits++, viewer({
    11: [{ status: 'in_progress', jobs: [job('native archive (x86_64-unknown-linux-gnu)', 'in_progress', '')] }, built[11]],
    33: [{ status: 'in_progress', jobs: packaged.slice(0, 4) }, { status: 'in_progress', jobs: packaged.slice(0, 4) }, built[33]],
    22: [built[22]],
  }), () => assert.fail('nothing to cancel'));
  assert.equal(waits, 2);
  // finish refuses a run on any other attempt; the ci.yml run passed on its re-run.
  assert.deepEqual(passed, { '--package-run': '1', '--ci-run': '2', '--npm-run': '1' });
  await assert.rejects(waitForReleaseRuns(runs, 2, () => {}, viewer({ 11: [built[11]], 33: [{ status: 'in_progress', jobs: packaged.slice(0, 4) }], 22: [built[22]] })),
    /had not finished after 2 hours; check them with: gh run view 11, gh run view 33, gh run view 22/);
});

test('waitForReleaseRuns stops at the first failed job and cancels every run not yet passed', async () => {
  // A ci.yml test fails within minutes while the release build has most of an hour to go.
  const cancelled = [];
  let waits = 0;
  await assert.rejects(waitForReleaseRuns(runs, 5, () => waits++, viewer({
    11: [{ status: 'in_progress', jobs: [job('desktop package (macos-15 / arm64)', 'in_progress', '')] }],
    33: [{ status: 'in_progress', jobs: [job('web lint, typecheck and tests', 'completed', 'failure'), job('release build / native archive (x86_64-apple-darwin)', 'in_progress', '')] }],
    22: [built[22]],
  }), (id) => cancelled.push(id)), (error) => error instanceof RunFailedError && error.runIds.join() === '11,33'
    && error.message === 'Did not pass: ci.yml run 33: web lint, typecheck and tests (failure). Cancelled run 11. Cancelled run 33.');
  assert.equal(waits, 0);
  assert.deepEqual(cancelled, ['11', '33']);
  // A finished failed run needs no cancel, and one that cannot be cancelled says how.
  await assert.rejects(waitForReleaseRuns(runs, 5, () => {}, viewer({
    11: [{ status: 'completed', jobs: [job('native archive (aarch64-apple-darwin)', 'completed', 'failure')] }],
    33: [{ status: 'in_progress', jobs: packaged.slice(0, 4) }],
    22: [{ status: 'in_progress', jobs: [] }],
  }), () => { throw new Error('gh failed'); }), (error) => error.runIds.join() === '11,33,22'
    && /^Did not pass: release-build\.yml run 11: native archive \(aarch64-apple-darwin\) \(failure\)\. Could not cancel run 33; run: gh run cancel 33 Could not cancel run 22/.test(error.message));
  // A run that finished without the jobs it must run is not retried.
  await assert.rejects(waitForReleaseRuns(runs, 5, () => {}, viewer({ 11: [{ status: 'completed', conclusion: 'failure', jobs: [] }], 33: [built[33]], 22: [built[22]] }), () => {}),
    (error) => !(error instanceof RunFailedError) && /release-build\.yml run 11 ended as failure without the jobs it must run; start a new one\.$/.test(error.message));
  await assert.rejects(waitForReleaseRuns(runs, 5, () => {}, viewer({ 11: [built[11]], 33: [{ status: 'completed', conclusion: 'success', jobs: [job('rustfmt')] }], 22: [built[22]] }), () => {}),
    /ci\.yml run 33 ended as success without the jobs it must run; start a new one with package=true\./);
});

// As GitHub answers for a job no machine took (2.5.1, run 51540569482 attempt 11): cancelled, with no steps, and the jobs that need it skipped.
const unassigned = (name, databaseId) => ({ ...job(name, 'completed', 'cancelled'), databaseId, steps: [] });
const mac = 'desktop package (macos-15-intel / x64)';
const linux = job('native archive (x86_64-unknown-linux-gnu)');
const noMachine = (attempt) => ({ status: 'completed', conclusion: 'failure', attempt, jobs: [linux, unassigned(mac, 5)] });

test('waitForReleaseRuns re-runs only the run whose job got no runner, cancels nothing, and returns the new attempt', async () => {
  const reruns = [];
  let waits = 0;
  const passed = await waitForReleaseRuns(runs, 4, () => waits++, viewer({
    11: [
      // Not re-run before the run has finished: GitHub refuses that, and its other jobs are still building.
      { status: 'in_progress', attempt: 1, jobs: [job('native archive (x86_64-unknown-linux-gnu)', 'in_progress', ''), unassigned(mac, 5)] },
      noMachine(1),
      // The old attempt, still shown just after the re-run: not re-run twice.
      noMachine(1),
      { status: 'in_progress', attempt: 2, jobs: [linux, job(mac, 'in_progress', '')] },
      { ...built[11], attempt: 2 },
    ],
    33: [
      { status: 'completed', attempt: 1, jobs: [...packaged.slice(0, 4), unassigned('release build / desktop package (macos-15 / arm64)', 6), job('desktop smoke (macOS ${{ matrix.arch }})', 'completed', 'skipped')] },
      { status: 'in_progress', attempt: 2, jobs: packaged.slice(0, 4) },
      built[33],
    ],
    22: [built[22]],
  }), () => assert.fail('nothing to cancel'), (id) => [5, 6].includes(id), (id) => reruns.push(id));
  assert.deepEqual(reruns, ['33', '11']);
  assert.deepEqual(passed, { '--package-run': '2', '--ci-run': '2', '--npm-run': '1' });
  assert.equal(waits, 4);
});

test('waitForReleaseRuns still stops at once for a real failure beside a job without a runner, or a job someone cancelled', async () => {
  const wait = (views, noRunner) => {
    const cancelled = [];
    return assert.rejects(waitForReleaseRuns(runs, 5, () => assert.fail('waited'), viewer(views), (id) => cancelled.push(id), noRunner, () => assert.fail('re-ran')), (error) => {
      assert.ok(error instanceof RunFailedError);
      assert.deepEqual(cancelled, ['33']);
      // The message names the job that failed, not the one without a machine.
      assert.match(error.message, /^Did not pass: release-build\.yml run 11: [^,]+ \((failure|cancelled)\)\. Cancelled run 33\.$/);
      return true;
    });
  };
  const going = { status: 'in_progress', attempt: 1, jobs: packaged.slice(0, 4) };
  await wait({ 11: [{ status: 'completed', attempt: 1, jobs: [job(linux.name, 'completed', 'failure'), unassigned(mac, 5)] }], 33: [going], 22: [built[22]] }, () => true);
  // A failure in another run stops a run that waits for its re-run too.
  await wait({ 11: [{ status: 'completed', attempt: 1, jobs: [job(linux.name, 'completed', 'failure')] }], 33: [{ ...going, jobs: [...going.jobs, unassigned('desktop smoke (macOS arm64)', 6)] }], 22: [built[22]] }, () => true);
  // Cancelled in the queue by a person: the same answer from gh run view, without the annotation.
  await wait({ 11: [noMachine(1)], 33: [going], 22: [built[22]] }, () => false);
  // A job cancelled on its machine is never asked about.
  await wait({ 11: [{ status: 'completed', attempt: 1, jobs: [{ ...unassigned(mac, 5), steps: [{ name: 'Set up job' }] }] }], 33: [going], 22: [built[22]] }, () => assert.fail('asked'));
});

test('waitForReleaseRuns gives up on a job that never gets a runner, without cancelling the other runs', async () => {
  let attempt = 1;
  // Fewer polls than re-runs: each re-run starts the time limit again.
  await assert.rejects(waitForReleaseRuns(runs, 3, () => {}, (id) => (id === '11' ? noMachine(attempt) : { status: 'in_progress', attempt: 1, jobs: [] }),
    () => assert.fail('nothing to cancel'), () => true, () => attempt++),
  (error) => error instanceof RunFailedError && error.runIds.join() === '11'
    && error.message.startsWith(`GitHub had no machine for ${mac} in release-build.yml run 11, also after 10 re-runs. Nothing failed and no run was cancelled`));
  assert.equal(attempt, 11);
});

test('gotNoRunner reads GitHub\'s annotation on the job, and prepare\'s re-run asks for the failed jobs only', { skip: process.platform === 'win32' }, async () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-gh-'));
  const PATH = process.env.PATH;
  try {
    writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
echo "$*" >> "${dir}/calls"
case "$*" in
  *check-runs/5/*) echo '[{"annotation_level":"failure","message":"The job was not acquired by Runner of type hosted even after multiple attempts"},{"annotation_level":"notice","message":"Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times."}]' ;;
  *check-runs/6/*) echo '[{"annotation_level":"failure","message":"The run was canceled by @someone."}]' ;;
  *) echo '[]' ;;
esac
`);
    chmodSync(path.join(dir, 'gh'), 0o755);
    process.env.PATH = `${dir}${path.delimiter}${PATH}`;
    assert.deepEqual([5, 6, 7].map(gotNoRunner), [true, false, false]);
    await waitForReleaseRuns(runs, 3, () => {}, viewer({ 11: [noMachine(1), { ...built[11], attempt: 2 }], 33: [built[33]], 22: [built[22]] }));
    assert.match(readFileSync(path.join(dir, 'calls'), 'utf8'), /\nrun rerun 11 --failed\n$/);
  } finally {
    process.env.PATH = PATH;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('assertBuiltCommit accepts only a run that built the release commit', () => {
  const release = 'a'.repeat(40);
  assert.doesNotThrow(() => assertBuiltCommit({ databaseId: 7, headSha: release }, release));
  // main moved on after the release commit: the run built something else.
  assert.throws(() => assertBuiltCommit({ databaseId: 7, headSha: 'b'.repeat(40) }, release), /Run 7 built b{40}, not the release commit a{40}/);
  assert.throws(() => assertBuiltCommit({ databaseId: 7 }, release), /not the release commit/);
  assert.throws(() => assertBuiltCommit({ databaseId: 7, headSha: 'v2.3.2' }, 'v2.3.2'), /full commit id/);
});

test('newRun finds the run a dispatch added', () => {
  const before = [{ databaseId: 2 }, { databaseId: 1 }];
  assert.deepEqual(newRun(before, [{ databaseId: 3, headSha: 'x' }, ...before]), { databaseId: 3, headSha: 'x' });
  assert.equal(newRun(before, before), undefined);
});

test('updatePublicKey requires 64 hex characters and lowercases them', () => {
  assert.equal(updatePublicKey(` ${'AB'.repeat(32)}\n`), 'ab'.repeat(32));
  assert.throws(() => updatePublicKey(undefined), /NOYCE_UPDATE_PUBLIC_KEY/);
  assert.throws(() => updatePublicKey('ab'.repeat(31)), /64-hex/);
});

test('assertEmbedsKey finds the key in a binary in either case', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-key-'));
  try {
    const key = 'd75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a';
    const binary = path.join(dir, 'noyce.exe');
    writeFileSync(binary, Buffer.concat([Buffer.from([0x4d, 0x5a, 0, 0xff]), Buffer.from(key.toUpperCase()), Buffer.from([0])]));
    assert.doesNotThrow(() => assertEmbedsKey(binary, key));
    assert.throws(() => assertEmbedsKey(binary, 'ab'.repeat(32)), /does not embed/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('pollForRun throws when no run appears, so nothing merges unwatched', () => {
  let tries = 0;
  const waits = [];
  assert.throws(() => pollForRun(() => { tries++; return undefined; }, 'ci.yml on chore/v9.9.9-checksums', 150, (ms) => waits.push(ms)), /No run appeared for ci\.yml on chore\/v9\.9\.9-checksums/);
  assert.equal(tries, 150);
  assert.ok(waits.every((ms) => ms === 2000));
  let calls = 0;
  assert.deepEqual(pollForRun(() => (++calls === 3 ? { databaseId: 5 } : undefined), 'x', 30, () => {}), { databaseId: 5 });
});

test('tagCommitFromLsRemote returns the commit for lightweight, annotated and absent tags', () => {
  const tagObject = '9077ae889f4f8f1678c643f60690f6cc2ac621ef';
  const commit = '613d45b4bd99522e0b72b19f609d99c8a803d230';
  assert.equal(tagCommitFromLsRemote(`${commit}\trefs/tags/v1.0.1\n`), commit);
  assert.equal(tagCommitFromLsRemote(`${tagObject}\trefs/tags/v1.0.1\n${commit}\trefs/tags/v1.0.1^{}\n`), commit);
  assert.equal(tagCommitFromLsRemote(''), '');
});

test('runIdFromDispatch reads the run gh workflow run printed', () => {
  assert.equal(runIdFromDispatch('https://github.com/NoyceDev/noyce/actions/runs/50229968867\n'), '50229968867');
  assert.equal(runIdFromDispatch('Created workflow_dispatch event for ci.yml at main\nhttps://github.com/NoyceDev/noyce/actions/runs/7\n'), '7');
  // GitHub can still answer 204 with no run details; gh then prints nothing.
  assert.equal(runIdFromDispatch(''), '');
});

test('publishedState classifies the GitHub release and npm checks', () => {
  const ghNotFound = /release not found/i;
  const npmNotFound = /E404/;
  for (const [result, notFound, expected] of [
    [{ status: 1, stdout: '', stderr: 'release not found\n' }, ghNotFound, 'no'],
    [{ status: 0, stdout: '{"tagName":"v2.3.2"}\n', stderr: '' }, ghNotFound, 'yes'],
    [{ status: 1, stdout: '', stderr: 'npm error code E404\nnpm error 404 No match found for version 9.9.9\n' }, npmNotFound, 'no'],
    // Older npm prints nothing and exits 0 for a version that does not exist.
    [{ status: 0, stdout: '\n', stderr: '' }, npmNotFound, 'no'],
    [{ status: 0, stdout: '2.3.2\n', stderr: '' }, npmNotFound, 'yes'],
    [{ status: 1, stdout: '', stderr: 'error connecting to api.github.com\n' }, ghNotFound, 'unknown'],
    [{ status: 1, stdout: '', stderr: 'npm error code ENOTFOUND\nnpm error network request failed\n' }, npmNotFound, 'unknown'],
    // The command could not start at all (spawnSync gives status null).
    [{ status: null, stdout: undefined, stderr: undefined }, npmNotFound, 'unknown'],
  ]) assert.equal(publishedState(result, notFound), expected, JSON.stringify(result));
});

test('staleTagMessage gives the tag-moving command only when nothing is published', () => {
  const base = { version: '2.3.3', tagCommit: 'a'.repeat(40), commit: 'b'.repeat(40), name: '@noycedev/cli' };
  const move = 'git push origin :refs/tags/v2.3.3 && git tag -d v2.3.3';
  assert.match(staleTagMessage({ ...base, release: 'no', npm: 'no' }), /Nothing is published for v2\.3\.3/);
  assert.ok(staleTagMessage({ ...base, release: 'no', npm: 'no' }).includes(move));
  for (const [release, npm] of [['yes', 'no'], ['no', 'yes'], ['yes', 'unknown']]) {
    const message = staleTagMessage({ ...base, release, npm });
    assert.match(message, /already published; release the fix as a new version/);
    assert.ok(!message.includes(move));
  }
  assert.match(staleTagMessage({ ...base, release: 'unknown', npm: 'no' }), /Could not check whether v2\.3\.3 is published\. Only if/);
});

test('assertNotReleased stops prepare once the version has a GitHub release', () => {
  assert.doesNotThrow(() => assertNotReleased('2.3.3', 'no'));
  assert.throws(() => assertNotReleased('2.3.2', 'yes'), /v2\.3\.2 is already released; prepare would replace its signed latest\.json/);
  assert.throws(() => assertNotReleased('2.3.2', 'unknown'), /Could not check whether v2\.3\.2 is already released/);
});

test('assertBuiltCommit refuses a run from the other workflow', () => {
  const release = 'a'.repeat(40);
  assert.doesNotThrow(() => assertBuiltCommit({ databaseId: 1, headSha: release, workflowName: 'CI' }, release, 'ci.yml'));
  assert.doesNotThrow(() => assertBuiltCommit({ databaseId: 3, headSha: release, workflowName: 'Release build' }, release, 'release-build.yml'));
  // A package=true ci.yml run builds the same packages, beside third-party test code: never the files that ship.
  assert.throws(() => assertBuiltCommit({ databaseId: 1, headSha: release, workflowName: 'CI' }, release, 'release-build.yml'), /Run 1 is a "CI" run, not release-build\.yml \("Release build"\)/);
  assert.throws(() => assertBuiltCommit({ databaseId: 3, headSha: release, workflowName: 'Release build' }, release, 'ci.yml'), /not ci\.yml/);
  assert.doesNotThrow(() => assertBuiltCommit({ databaseId: 2, headSha: release, workflowName: 'Npm additional release targets' }, release, 'npm-release-build.yml'));
  // The npm run's id passed as --package-run, and the other way round.
  assert.throws(() => assertBuiltCommit({ databaseId: 2, headSha: release, workflowName: 'Npm additional release targets' }, release, 'ci.yml'), /Run 2 is a "Npm additional release targets" run, not ci\.yml \("CI"\)/);
  assert.throws(() => assertBuiltCommit({ databaseId: 1, headSha: release, workflowName: 'CI' }, release, 'npm-release-build.yml'), /not npm-release-build\.yml/);
});

test('startRun cancels its run and the ci.yml run when main moved between the two dispatches', { skip: process.platform === 'win32' }, () => {
  // A stand-in gh on PATH: the dispatch makes run 7, which built another commit.
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-gh-'));
  const PATH = process.env.PATH;
  try {
    writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
echo "$*" >> "${dir}/calls"
case "$1 $2" in
  "run list") echo '[]' ;;
  "workflow run") echo 'https://github.com/o/r/actions/runs/7' ;;
  "run view") echo '{"databaseId":7,"headSha":"${'b'.repeat(40)}","url":"u"}' ;;
esac
`);
    chmodSync(path.join(dir, 'gh'), 0o755);
    process.env.PATH = `${dir}${path.delimiter}${PATH}`;
    assert.throws(() => startRun('npm-release-build.yml', 'main', 'a'.repeat(40), [], ['5']), (error) => error.moved && /Cancelled run 7\. Cancelled run 5\. Start the release again from main's new head\./.test(error.message));
    assert.match(readFileSync(path.join(dir, 'calls'), 'utf8'), /run cancel 7\nrun cancel 5\n$/);
  } finally {
    process.env.PATH = PATH;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('gh runs in the repository whatever folder the release is started from', { skip: process.platform === 'win32' }, () => {
  // gh finds the repository from its working folder; started elsewhere, every gh call failed.
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-gh-'));
  const PATH = process.env.PATH;
  const cwd = process.cwd();
  try {
    writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
pwd >> "${dir}/calls"
case "$1 $2" in
  "release view") echo '{"tagName":"v2.3.3"}' ;;
  "run view") echo '{"headSha":"${'a'.repeat(40)}","workflowName":"CI","conclusion":"success"}' ;;
esac
`);
    chmodSync(path.join(dir, 'gh'), 0o755);
    process.env.PATH = `${dir}${path.delimiter}${PATH}`;
    process.chdir(dir);
    assert.equal(releaseState('2.3.3'), 'yes');
    assertRunBuilt('1', 'a'.repeat(40), 'ci.yml');
    waitForRun('1');
    const root = fileURLToPath(new URL('../../', import.meta.url)).replace(/[\\/]$/, '');
    assert.deepEqual(readFileSync(path.join(dir, 'calls'), 'utf8').trim().split('\n'), [root, root, root]);
  } finally {
    process.chdir(cwd);
    process.env.PATH = PATH;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('waitForRun gives up on a run that never finishes', { skip: process.platform === 'win32' }, () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-gh-'));
  const PATH = process.env.PATH;
  try {
    // gh run watch on a run that hangs; gh run view says it is still running.
    writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
case "$1 $2" in
  "run watch") exec sleep 5 ;;
  "run view") echo '{"conclusion":""}' ;;
esac
`);
    chmodSync(path.join(dir, 'gh'), 0o755);
    process.env.PATH = `${dir}${path.delimiter}${PATH}`;
    const started = Date.now();
    assert.throws(() => waitForRun('9', 300), /Run 9 had not finished after 0 minutes; check it with: gh run view 9/);
    assert.ok(Date.now() - started < 4000);
  } finally {
    process.env.PATH = PATH;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('uncommittedChanges skips only the files the release writes, so an edited install.sh stops it', () => {
  const repo = mkdtempSync(path.join(tmpdir(), 'noyce-clean-'));
  try {
    const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', ...args], { cwd: repo, encoding: 'utf8' });
    const written = ['web/public/downloads/SHA256SUMS', 'web/public/downloads/SHA256SUMS-v1.0.0.txt', 'web/public/downloads/THIRD_PARTY_NOTICES.html', 'web/public/downloads/noyce-android-console-v1.0.0.json', 'npm/noyce/THIRD_PARTY_NOTICES.html'];
    git('init', '-q');
    mkdirSync(path.join(repo, 'web/public/downloads'), { recursive: true });
    mkdirSync(path.join(repo, 'npm/noyce'), { recursive: true });
    for (const file of [...written, 'web/public/downloads/install.sh']) writeFileSync(path.join(repo, file), 'old');
    git('add', '-A');
    git('commit', '-q', '-m', 'release');
    for (const file of written) writeFileSync(path.join(repo, file), 'new');
    assert.equal(uncommittedChanges(repo), '');
    writeFileSync(path.join(repo, 'web/public/downloads/install.sh'), 'new');
    assert.match(uncommittedChanges(repo), /install\.sh/);
  } finally {
    rmSync(repo, { recursive: true, force: true });
  }
});

const workflows = new URL('../../.github/workflows/', import.meta.url);
const readWorkflow = (name) => readFileSync(new URL(name, workflows), 'utf8');
const jobsOf = (workflow) => workflow.split(/^ {2}(?=[\w-]+:$)/m);
// True when `job` uploads `artifact` under a name pattern whose matrix values all come from one matrix entry.
const jobUploads = (job, artifact) => {
  const entries = [...job.matchAll(/^( +)- \w+: .+(?:\n\1 {2}\w+: .+)*/gm)].map(([entry]) => Object.fromEntries([...entry.matchAll(/(\w+): (.+)/g)].map(([, key, value]) => [key, value.trim()])));
  return [...job.matchAll(/upload-artifact@[\s\S]*?\n\s+name: (.+)/g)].some(([, name]) => {
    const keys = [...name.matchAll(/\$\{\{ matrix\.(\w+) \}\}/g)].map(([, key]) => key);
    const match = new RegExp(`^${name.split(/\$\{\{ matrix\.\w+ \}\}/).map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('(.+)')}$`).exec(artifact);
    return match && (!keys.length || entries.some((entry) => keys.every((key, i) => entry[key] === match[i + 1])));
  });
};
const uploaded = (workflow, artifact) => jobsOf(workflow).some((job) => jobUploads(job, artifact));

test('the workflows upload every artifact the release scripts download, and the scripts name no other', () => {
  const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8');
  const releaseBuild = readWorkflow('release-build.yml');
  const npm = readWorkflow('npm-release-build.yml');
  // Each set comes from the workflow of the run the scripts download it from.
  assert.equal(RUN_WORKFLOWS['--package-run'], 'release-build.yml');
  assert.equal(RUN_WORKFLOWS['--npm-run'], 'npm-release-build.yml');
  for (const artifact of [...ARTIFACTS.prepare, ...ARTIFACTS.release]) assert.ok(uploaded(releaseBuild, artifact), `release-build.yml does not upload ${artifact}`);
  for (const { from } of Object.values(updateFiles('1.0.0'))) assert.ok([...ARTIFACTS.prepare, ...ARTIFACTS.cli].includes(from.split(/[\\/]/)[0]), `prepare does not download ${from}`);
  for (const artifact of [...ARTIFACTS.npm, ...ARTIFACTS.cli]) assert.ok(uploaded(npm, artifact), `npm-release-build.yml does not upload ${artifact}`);
  assert.ok(!uploaded(releaseBuild, 'native-riscv64-unknown-linux-gnu') && !uploaded(releaseBuild, 'desktop-ubuntu-22.04-ia32'));
  // Each value exists on some entry, but not together: macos-15 with x64 builds no desktop-macos-15-arm64.
  const x64Only = releaseBuild.replace(/(- os: macos-15\n +arch: )arm64/, '$1x64');
  assert.notEqual(x64Only, releaseBuild);
  assert.ok(!uploaded(x64Only, 'desktop-macos-15-arm64'));
  // Every artifact name the scripts use is one they download.
  const named = (script) => [...read(script).matchAll(/'((?:release-windows|desktop|native|npm-extra|cli-archive)-[\w.-]+)'/g)].map(([, name]) => name);
  for (const name of named('./prepare-windows-release.mjs')) assert.ok(ARTIFACTS.prepare.includes(name), `prepare uses ${name}`);
  for (const name of named('./finish-cross-platform-release.mjs')) assert.ok([...ARTIFACTS.release, ...ARTIFACTS.npm].includes(name), `finish uses ${name}`);
  assert.ok(named('./finish-cross-platform-release.mjs').length >= 13);
});

test('no job that uploads a release artifact restores or saves a cache', () => {
  // A cache entry any branch could save unpacks over the toolchain, ~/.cargo or target/ before the build.
  const caching = /Swatinem\/rust-cache|actions\/cache[@/]|gradle\/actions|^\s+cache(-dependency-path)?:/m;
  const names = Object.values(ARTIFACTS).flat();
  let checked = 0;
  for (const file of readdirSync(workflows).filter((name) => name.endsWith('.yml'))) {
    for (const job of jobsOf(readWorkflow(file)).filter((text) => names.some((name) => jobUploads(text, name)))) {
      checked++;
      assert.doesNotMatch(job, caching, `${file}: ${job.split('\n')[0]} uses a cache`);
      // setup-node 5 and later cache npm by themselves when a package.json names npm as its package manager.
      for (const [step] of job.matchAll(/setup-node@.*(?:\n {8,}.*)*/g)) assert.match(step, /package-manager-cache: false/, `${file}: ${job.split('\n')[0]} lets setup-node cache`);
    }
  }
  assert.ok(checked >= 3);
});

test('every release script run directly loads its imports', () => {
  // The other scripts are imported or run by a test already.
  for (const [script, args, message] of [
    ['prepare-windows-release.mjs', ['--package-run', '1', '--npm-run', '3'], /Pass all of --package-run, --ci-run, --npm-run, or none/],
    ['check-embedded-key.mjs', [], /Usage: node scripts\/release\/check-embedded-key\.mjs/],
    ['add-packages-to-manifest.mjs', [], /Usage: node scripts\/release\/add-packages-to-manifest\.mjs/],
  ]) {
    const { status, stderr } = spawnSync(process.execPath, [fileURLToPath(new URL(`./${script}`, import.meta.url)), ...args], { encoding: 'utf8' });
    assert.equal(status, 1, script);
    assert.match(stderr, message);
  }
});

test('cmdArgs quotes what cmd would split and refuses what it would expand', () => {
  const notice = 'This package has moved. Install @noycedev/cli instead: npm install -g @noycedev/cli';
  assert.deepEqual(cmdArgs(['deprecate', '@gnomcode/cli-linux-x64', notice, 'C:\\Users\\A B\\x.tgz']), ['deprecate', '@gnomcode/cli-linux-x64', `"${notice}"`, '"C:\\Users\\A B\\x.tgz"']);
  assert.throws(() => cmdArgs(['%PATH%']), /Cannot pass/);
  assert.throws(() => cmdArgs(['say "hi"']), /Cannot pass/);
});

test('prepareFailureHint offers to reuse the runs only while they may still be running', () => {
  const all = '--package-run 11 --ci-run 33 --npm-run 22';
  assert.deepEqual(prepareFailureHint(new Error('x'), { runs, started: false, passed: false }), []);
  assert.deepEqual(prepareFailureHint(Object.assign(new Error('x'), { moved: true }), { runs, started: true, passed: false }), []);
  const rerun = prepareFailureHint(new RunFailedError(['33', '11'], 'x'), { runs, started: true, passed: false });
  assert.match(rerun[0], /finished, re-run the failed and cancelled jobs with: gh run rerun 33 --failed && gh run rerun 11 --failed$/);
  assert.ok(rerun[1].endsWith(`reuse the runs with ${all}.`));
  assert.match(prepareFailureHint(new RunFailedError('33', 'x'), { runs, started: true, passed: false })[0], /shows it finished, re-run the failed and cancelled jobs with: gh run rerun 33 --failed$/);
  assert.equal(prepareFailureHint(new Error('x'), { runs, started: true, passed: false })[0],
    `release-build.yml run 11, ci.yml run 33, npm-release-build.yml run 22 may still be running; reuse them with ${all}.`);
  // Stopped after starting only the release build: a run started by hand on main could build a later commit, and
  // prepare deletes the release branch, so cancel and start all three again.
  assert.deepEqual(prepareFailureHint(new Error('x'), { runs: { '--package-run': '11', '--ci-run': '33' }, started: true, passed: false }),
    ['Not every run started. Cancel release-build.yml run 11, ci.yml run 33 with: gh run cancel 11 && gh run cancel 33, then run prepare again.']);
  // After all passed: a missing key, a failed download or a leftover file, never "may still be running".
  const done = prepareFailureHint(new Error('x'), { runs, started: true, passed: true }).join('\n');
  assert.doesNotMatch(done, /still be running/);
  assert.match(done, /passed/);
  assert.ok(done.includes(all));
});

test('assertRunsBuilt takes each run id only for the workflow its flag names', { skip: process.platform === 'win32' }, () => {
  // A stand-in gh: run 1 is a Release build run, 2 a CI run, 3 an npm run, all of the release commit.
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-gh-'));
  const PATH = process.env.PATH;
  const commit = 'a'.repeat(40);
  try {
    writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
case "$3" in
  1) name='Release build' ;;
  2) name='CI' ;;
  3) name='Npm additional release targets' ;;
esac
echo "{\\"headSha\\":\\"${commit}\\",\\"workflowName\\":\\"$name\\",\\"attempt\\":2}"
`);
    chmodSync(path.join(dir, 'gh'), 0o755);
    process.env.PATH = `${dir}${path.delimiter}${PATH}`;
    assert.doesNotThrow(() => assertRunsBuilt({ '--package-run': '1', '--ci-run': '2', '--npm-run': '3' }, commit));
    // finish passes no ci.yml run.
    assert.doesNotThrow(() => assertRunsBuilt({ '--package-run': '1', '--npm-run': '3' }, commit));
    // The ci.yml run given as the package run, as prepare printed it before the release build had a run of its own.
    assert.throws(() => assertRunsBuilt({ '--package-run': '2', '--npm-run': '3' }, commit), /Run 2 is a "CI" run, not release-build\.yml/);
    assert.throws(() => assertRunsBuilt({ '--package-run': '1', '--ci-run': '1', '--npm-run': '3' }, commit), /Run 1 is a "Release build" run, not ci\.yml/);
    // finish: each run must still be on the attempt prepare checked and the owner signed.
    assert.doesNotThrow(() => assertRunsBuilt({ '--package-run': '1', '--npm-run': '3' }, commit, { '--package-run': '2', '--npm-run': '2' }));
    assert.throws(() => assertRunsBuilt({ '--package-run': '1', '--npm-run': '3' }, commit, { '--package-run': '2', '--npm-run': '1' }),
      /npm-release-build\.yml run 3 was re-run \(attempt 2, not 1 as prepare-windows-release\.mjs passed\)/);
  } finally {
    process.env.PATH = PATH;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('the release run runs only first-party code and tools that ship, and ci.yml tests what it builds', () => {
  const releaseBuild = readWorkflow('release-build.yml');
  const ci = readWorkflow('ci.yml');
  // Started only by hand (prepare) or by ci.yml: no push or pull request runs it.
  assert.match(releaseBuild, /^on:\n {2}workflow_dispatch:\n {2}workflow_call:\n\n/m);
  // Web dependencies, Playwright, linters and test runners stay in ci.yml, where they cannot reach a shipped file.
  assert.doesNotMatch(releaseBuild, /playwright|npm (run )?(lint|typecheck|test)\b|npm (i|install) |npx (?!electron-forge )|working-directory: web\b|cd web\b/);
  assert.equal([...releaseBuild.matchAll(/^ +npm ci$/gm)].length, 1, 'only the apps/desktop install Electron Forge needs');
  assert.match(ci, /^ {2}release-build:\n {4}if: inputs\.package\n(?: {4}#.*\n)* {4}name: release build\n {4}uses: \.\/\.github\/workflows\/release-build\.yml\n/m);
  // The tests of the packages need the call, and run in ci.yml only.
  for (const name of ['desktop-mac-smoke', 'release-e2e']) {
    assert.match(jobsOf(ci).find((text) => text.startsWith(`${name}:`)) ?? '', /\n {4}needs: \[release-build\]\n/, name);
  }
  assert.ok(!jobsOf(releaseBuild).some((text) => /download-artifact/.test(text)));
});

test('release-build.yml smoke-tests the archive each native archive job uploads, for every target', () => {
  const jobs = jobsOf(readWorkflow('release-build.yml'));
  const smoke = (job) => /\n +- name: Smoke-test the archive\n(?: {8}.*\n)+/.exec(job)?.[0] ?? '';
  const unpackAndRun = /tar -xzf target\/release-assets\/\*\.tar\.gz -C "\$RUNNER_TEMP\/smoke"\n +node scripts\/smoke\/run-packaged-smoke\.mjs --binary "\$RUNNER_TEMP\/smoke\/noyce"\n/;
  // Linux: the native archive job, every target.
  const linux = jobs.find((text) => text.startsWith('package:')) ?? '';
  const step = smoke(linux);
  assert.match(step, unpackAndRun);
  assert.ok(linux.indexOf('Stage current target only') < linux.indexOf(step) && linux.indexOf(step) < linux.indexOf('upload-artifact@'));
  assert.doesNotMatch(linux, /^ {4}if:/m);
  assert.doesNotMatch(step, /^ {8}if:/m);
  // macOS: the desktop package job builds the binary once and makes the archive too, smoke-tested before its upload.
  const desktop = jobs.find((text) => text.startsWith('package-desktop:')) ?? '';
  const macStep = smoke(desktop);
  assert.match(macStep, unpackAndRun);
  assert.match(macStep, /^ {8}if: runner\.os == 'macOS'\n/m);
  const nativeUpload = desktop.indexOf('name: native-${{ matrix.target }}');
  assert.ok(desktop.indexOf('Package the native archive (macOS)') < desktop.indexOf(macStep) && desktop.indexOf(macStep) < nativeUpload);
  // Four targets in all: two Linux, two macOS.
  assert.equal([...linux.matchAll(/^ {12}target: /gm)].length + [...desktop.matchAll(/^ {12}target: /gm)].length, 4);
  // ci.yml no longer smoke-tests its own copies of the archives instead.
  assert.ok(!jobsOf(readWorkflow('ci.yml')).some((text) => text.startsWith('package-smoke:')));
  assert.equal(releaseRunState({ status: 'completed', jobs: packaged }), 'done');
});

test('tempDir clears a stopped run\'s folder and creates its own, refusing one another user made first', () => {
  const base = mkdtempSync(path.join(tmpdir(), 'noyce-tempdir-'));
  const saved = { TMPDIR: process.env.TMPDIR, TMP: process.env.TMP, TEMP: process.env.TEMP };
  const { rmSync: realRm } = fs;
  Object.assign(process.env, { TMPDIR: base, TMP: base, TEMP: base });
  try {
    mkdirSync(path.join(base, 'stage'));
    writeFileSync(path.join(base, 'stage', 'stale'), 'left by a killed run');
    const dir = tempDir('stage');
    assert.equal(dir, path.join(base, 'stage'));
    assert.deepEqual(readdirSync(dir), []);
    if (process.platform !== 'win32') assert.equal(statSync(dir).mode & 0o777, 0o700);
    // Someone creates the folder between the clear and the create: tempDir must not adopt it.
    fs.rmSync = (target, options) => { realRm(target, options); mkdirSync(target); };
    syncBuiltinESMExports();
    assert.throws(() => tempDir('stage'), { code: 'EEXIST' });
  } finally {
    fs.rmSync = realRm;
    syncBuiltinESMExports();
    for (const [key, value] of Object.entries(saved)) { if (value === undefined) delete process.env[key]; else process.env[key] = value; }
    rmSync(base, { recursive: true, force: true });
  }
  assert.equal(existsSync(base), false);
});

test('every release job has a time limit', () => {
  // GitHub's default is 6 hours, longer than prepare waits.
  for (const [file, names] of [['release-build.yml', ['package', 'package-desktop']], ['npm-release-build.yml', ['build']], ['ci.yml', ['desktop-mac-smoke', 'release-e2e']]]) {
    for (const name of names) {
      const job = jobsOf(readWorkflow(file)).find((text) => text.startsWith(`${name}:`)) ?? '';
      assert.match(job, /\n {4}timeout-minutes: \d+\n/, `${file}: ${name}`);
    }
  }
});

test('parseRunAttempt takes the <id>@<attempt> prepare prints and nothing else', () => {
  assert.deepEqual(parseRunAttempt('50307259935@2', '--package-run'), { id: '50307259935', attempt: '2' });
  for (const value of [undefined, '50307259935', '50307259935@', 'x@1']) {
    assert.throws(() => parseRunAttempt(value, '--npm-run'), /Pass --npm-run <id>@<attempt> as prepare-windows-release\.mjs printed it\./);
  }
});

// Stand-in git and gh for prepare: main moved past the release commit; runs 11, 33 and 22 are as `runs[id]` or `run` gives
// (passed by default), and gh refuses to cancel a completed one; the download fails unless the shell command `download` stands in. `remoteBranch` is false when origin has
// no release branch to delete; a gh call matching the shell pattern `slow` hangs, as gh does on a slow network, and one
// matching `fail` fails, as gh does when the network drops.
function prepareStandIn(dir, { run = { status: 'completed', conclusion: 'success' }, runs = {}, remoteBranch = true, slow, fail, download = 'exit 1' } = {}) {
  const commit = 'a'.repeat(40);
  const names = { 11: 'Release build', 33: 'CI', 22: 'Npm additional release targets' };
  const jobs = { 11: ['native archive (x86_64-unknown-linux-gnu)', 'desktop package (windows-latest / x64)'], 33: packaged.map(({ name }) => name), 22: ['npm binary (win32-arm64)'] };
  for (const [id, list] of Object.entries(jobs)) {
    const state = runs[id] ?? run;
    writeFileSync(path.join(dir, `view-${id}.json`), JSON.stringify({ databaseId: Number(id), headSha: commit, url: 'u', workflowName: names[id], attempt: 1, ...state, jobs: state.status === 'completed' ? list.map((name) => job(name)) : [] }));
  }
  writeFileSync(path.join(dir, 'git'), `#!/bin/sh
echo "git $*" >> "${dir}/calls"
case "$*" in
  "rev-parse HEAD") echo ${commit} ;;
  *refs/heads/main*) printf '${'b'.repeat(40)}\trefs/heads/main\n' ;;
  "push origin :refs/heads/"*) ${remoteBranch ? 'true' : `echo "error: unable to delete '\${3#:refs/heads/}': remote ref does not exist" >&2; exit 1`} ;;
esac
`);
  writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
echo "gh $*" >> "${dir}/calls"
${slow ? `case "$*" in ${slow}) sleep 30 ;; esac` : ''}
${fail ? `case "$*" in ${fail}) echo 'connection reset' >&2; exit 1 ;; esac` : ''}
case "$1 $2" in
  "release view") echo 'release not found' >&2; exit 1 ;;
  "run list") echo '[]' ;;
  "workflow run") case "$3" in release-build.yml) id=11 ;; ci.yml) id=33 ;; *) id=22 ;; esac; echo "https://github.com/o/r/actions/runs/$id" ;;
  "run view") cat "${dir}/view-$3.json" ;;
  "run cancel") if grep -q '"status":"completed"' "${dir}/view-$3.json"; then echo 'Cannot cancel a workflow run that is completed' >&2; exit 1; fi ;;
  "run download") ${download} ;;
esac
`);
  chmodSync(path.join(dir, 'git'), 0o755);
  chmodSync(path.join(dir, 'gh'), 0o755);
  return {
    commit,
    args: [fileURLToPath(new URL('./prepare-windows-release.mjs', import.meta.url))],
    env: { ...process.env, PATH: `${dir}${path.delimiter}${process.env.PATH}`, TMPDIR: dir, NOYCE_UPDATE_PUBLIC_KEY: 'a'.repeat(64) },
    calls: () => readFileSync(path.join(dir, 'calls'), 'utf8'),
  };
}
const releaseBranch = () => `release/v${JSON.parse(readFileSync(new URL('../../web/package.json', import.meta.url), 'utf8')).version}`;

test('prepare starts the runs on a release branch at HEAD when main has moved on, and deletes the branch', { skip: process.platform === 'win32' }, () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-prepare-'));
  try {
    const { commit, args, env, calls } = prepareStandIn(dir);
    const { status, stdout, stderr } = spawnSync(process.execPath, args, { encoding: 'utf8', env });
    assert.equal(status, 1, stderr);
    assert.doesNotMatch(stderr, /origin\/main is at/);
    assert.match(stdout, /started release-build\.yml run 11/);
    const branch = releaseBranch();
    // Forced: a branch an earlier prepare left at another commit is replaced, not refused.
    assert.ok(calls().includes(`git push origin +${commit}:refs/heads/${branch}\n`), calls());
    for (const dispatch of [`release-build.yml --ref ${branch}\n`, `ci.yml --ref ${branch} -f package=true\n`, `npm-release-build.yml --ref ${branch}\n`]) {
      assert.ok(calls().includes(`gh workflow run ${dispatch}`), dispatch);
    }
    // Deleted once prepare stops, after the runs, even though the download failed.
    assert.ok(calls().endsWith(`git push origin :refs/heads/${branch}\n`), calls());
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('prepare reusing runs deletes a release branch an earlier prepare left, and says nothing when there is none', { skip: process.platform === 'win32' }, () => {
  const branch = releaseBranch();
  for (const remoteBranch of [true, false]) {
    const dir = mkdtempSync(path.join(tmpdir(), 'noyce-prepare-'));
    try {
      const { args, env, calls } = prepareStandIn(dir, { remoteBranch });
      const { status, stderr } = spawnSync(process.execPath, [...args, '--package-run', '11', '--ci-run', '33', '--npm-run', '22'], { encoding: 'utf8', env });
      assert.equal(status, 1, stderr);
      assert.doesNotMatch(calls(), /workflow run|push origin \+/);
      assert.ok(calls().endsWith(`git push origin :refs/heads/${branch}\n`), calls());
      assert.doesNotMatch(stderr, /Could not delete|unable to delete|failed to push/);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }
});

test('prepare refuses files from a run re-run while it downloaded them', { skip: process.platform === 'win32' }, () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-prepare-'));
  try {
    const { args, env } = prepareStandIn(dir, { download: `sed 's/"attempt":1/"attempt":2/' "${dir}/view-11.json" > "${dir}/new" && mv "${dir}/new" "${dir}/view-11.json"` });
    const { status, stderr } = spawnSync(process.execPath, args, { encoding: 'utf8', env });
    assert.equal(status, 1, stderr);
    assert.match(stderr, /release-build\.yml run 11 was re-run \(attempt 2, not 1 as/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// Runs prepare and, once its output matches `when`, sends SIGINT: to prepare alone, as `kill -INT` does, or with `group` to
// prepare and the gh it is waiting on, as Ctrl-C in a terminal does (gh dies first, so prepare sees a failed gh, not the
// signal). A prepare that ignores the signal would wait for 2 hours, so it is killed after 15 seconds.
async function interrupt(args, env, when, { group = false } = {}) {
  const child = spawn(process.execPath, args, { env, stdio: ['ignore', 'pipe', 'pipe'], detached: group });
  const kill = (signal) => (group ? process.kill(-child.pid, signal) : child.kill(signal));
  let stdout = '';
  let stderr = '';
  child.stdout.on('data', (data) => {
    if (!when.test(stdout) && when.test(stdout += data)) setTimeout(() => kill('SIGINT'), 300);
  });
  child.stderr.on('data', (data) => { stderr += data; });
  const timer = setTimeout(() => kill('SIGKILL'), 15_000);
  const [code] = await once(child, 'close');
  clearTimeout(timer);
  if (group) try { kill('SIGKILL'); } catch { /* the group is gone */ }
  return { code, stderr };
}

test('prepare stopped by a signal cancels the runs it started and deletes the release branch', { skip: process.platform === 'win32' }, async () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-prepare-'));
  try {
    const { args, env, calls } = prepareStandIn(dir, { run: { status: 'in_progress', conclusion: '' } });
    // Sent while prepare waits for the runs, between two polls.
    const { code, stderr } = await interrupt(args, env, /waiting for all three/);
    assert.equal(code, 130, stderr);
    for (const id of ['11', '33', '22']) assert.ok(calls().includes(`gh run cancel ${id}\n`), calls());
    assert.ok(calls().endsWith(`git push origin :refs/heads/${releaseBranch()}\n`), calls());
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('prepare stopped by Ctrl-C while gh polls the runs cancels them and deletes the release branch', { skip: process.platform === 'win32' }, async () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-prepare-'));
  try {
    const { args, env, calls } = prepareStandIn(dir, { run: { status: 'in_progress', conclusion: '' }, slow: '"run view 11 --json status"*' });
    const { code, stderr } = await interrupt(args, env, /waiting for all three/, { group: true });
    assert.equal(code, 130, stderr);
    for (const id of ['11', '33', '22']) assert.ok(calls().includes(`gh run cancel ${id}\n`), calls());
    assert.doesNotMatch(stderr, /reuse them|may not be listed/);
    assert.ok(calls().endsWith(`git push origin :refs/heads/${releaseBranch()}\n`), calls());
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('prepare stopped by Ctrl-C while starting the runs cancels the ones already started, the one it was reading too', { skip: process.platform === 'win32' }, async () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-prepare-'));
  try {
    const { args, env, calls } = prepareStandIn(dir, { run: { status: 'in_progress', conclusion: '' }, slow: '"run view 33 --json databaseId"*' });
    const { code, stderr } = await interrupt(args, env, /started release-build\.yml run 11/, { group: true });
    assert.equal(code, 130, stderr);
    for (const id of ['11', '33']) assert.ok(calls().includes(`gh run cancel ${id}\n`), calls());
    assert.doesNotMatch(calls(), /gh run cancel 22/);
    assert.ok(calls().endsWith(`git push origin :refs/heads/${releaseBranch()}\n`), calls());
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('prepare stopped by Ctrl-C while starting a run says to look for it on the release branch', { skip: process.platform === 'win32' }, async () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-prepare-'));
  try {
    const { args, env, calls } = prepareStandIn(dir, { run: { status: 'in_progress', conclusion: '' }, slow: '"workflow run ci.yml"*' });
    const { code, stderr } = await interrupt(args, env, /started release-build\.yml run 11/, { group: true });
    assert.equal(code, 130, stderr);
    assert.ok(calls().includes('gh run cancel 11\n'), calls());
    // GitHub may have accepted the dispatch gh was sending, and prepare never learned that run's id.
    assert.ok(stderr.includes(`A run started as prepare stopped may not be listed above; check gh run list --branch ${releaseBranch()} and cancel any still going.`), stderr);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('prepare that could not read a run it started names that run among the ones to cancel', { skip: process.platform === 'win32' }, () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-prepare-'));
  try {
    const { args, env } = prepareStandIn(dir, { run: { status: 'in_progress', conclusion: '' }, fail: '"run view 33 --json databaseId"*' });
    const { status, stderr } = spawnSync(process.execPath, args, { encoding: 'utf8', env });
    assert.equal(status, 1, stderr);
    assert.match(stderr, /Not every run started\. Cancel release-build\.yml run 11, ci\.yml run 33 with: gh run cancel 11 && gh run cancel 33, then run prepare again\./);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('stopSignal reads the signal that stopped gh, also from a wrapped error and from the exit status Ctrl-C gives on Windows', () => {
  const ctrlC = { status: 0xC000013A, signal: null };
  assert.equal(stopSignal({ signal: 'SIGTERM' }), 'SIGTERM');
  assert.equal(stopSignal({ cause: { signal: 'SIGINT' } }), 'SIGINT');
  assert.equal(stopSignal(ctrlC), 'SIGINT');
  assert.equal(stopSignal({ cause: ctrlC }), 'SIGINT');
  // As a signed 32-bit exit code.
  assert.equal(stopSignal({ status: 0xC000013A | 0 }), 'SIGINT');
  // Git for Windows raises SIGINT on Ctrl-C, which exits 128 + 2.
  assert.equal(stopSignal({ status: 130, signal: null }), 'SIGINT');
  assert.equal(stopSignal({ cause: { status: 130 } }), 'SIGINT');
  for (const error of [{ status: 1, signal: null }, new Error('x'), undefined]) assert.equal(stopSignal(error), undefined);
});

test('prepare stopped after a run passed says so instead of asking to cancel it', { skip: process.platform === 'win32' }, async () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-prepare-'));
  try {
    const pending = { status: 'in_progress', conclusion: '' };
    const { args, env, calls } = prepareStandIn(dir, { runs: { 33: pending, 22: pending } });
    const { code, stderr } = await interrupt(args, env, /waiting for all three/);
    assert.equal(code, 130, stderr);
    for (const id of ['11', '33', '22']) assert.ok(calls().includes(`gh run cancel ${id}\n`), calls());
    assert.match(stderr, /Run 11 had already finished\./);
    assert.doesNotMatch(stderr, /gh run cancel 11/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('the Rust toolchain is pinned to one release, and no workflow installs targets or components for another', () => {
  // A floating "stable" lets the shipped build and the ci.yml run that tested it use different compilers.
  assert.match(readFileSync(new URL('../../rust-toolchain.toml', import.meta.url), 'utf8'), /^channel = "\d+\.\d+\.\d+"$/m);
  // dtolnay/rust-toolchain installs its own toolchain, which rust-toolchain.toml overrides: what it adds goes unused.
  for (const file of readdirSync(workflows)) assert.doesNotMatch(readWorkflow(file), /dtolnay\/rust-toolchain@[^\n]*\n\s+with:/, file);
});

test('the release workflows install the pinned toolchain with rustup, and run no toolchain action', () => {
  for (const file of ['release-build.yml', 'npm-release-build.yml']) {
    const workflow = readWorkflow(file);
    // dtolnay/rust-toolchain installs stable, which rust-toolchain.toml overrides: third-party code with no effect.
    assert.doesNotMatch(workflow, /dtolnay\//, file);
    for (const job of jobsOf(workflow).filter((text) => /\bcargo /.test(text))) {
      // Before any cargo or rustup command: rustup's install of a missing active toolchain is deprecated.
      const install = job.indexOf('- run: rustup toolchain install\n');
      assert.ok(install > 0 && install < job.search(/\b(cargo|rustup target) /), `${file}: ${job.split('\n')[0]}`);
    }
  }
});

test('a re-run of a dispatched ci.yml run does not need its branch, which prepare deletes', () => {
  const ci = readWorkflow('ci.yml');
  // paths-filter fetches the branch by name, so it runs only for the events whose jobs it gates.
  assert.match(ci, /- uses: dorny\/paths-filter@\S+ # \S+\n(?: {8}#.*\n)* {8}if: github\.event_name != 'workflow_dispatch'\n/);
  const gated = jobsOf(ci).filter((text) => /\n {4}needs: changes\n/.test(text));
  assert.ok(gated.length >= 10);
  for (const job of gated) assert.match(job, /\n {4}if: .*github\.event_name == 'workflow_dispatch'/, job.split('\n')[0]);
});

test('the MSRV check builds with the one toolchain it installs', () => {
  const job = jobsOf(readWorkflow('ci.yml')).find((text) => text.startsWith('msrv:')) ?? '';
  const msrv = /^rust-version = "(\d+\.\d+)"$/m.exec(readFileSync(new URL('../../Cargo.toml', import.meta.url), 'utf8'))?.[1];
  assert.ok(msrv);
  // One exact name for the job, cache key included: `cargo +1.88` beside a 1.88.0 install made rustup add a second.
  assert.match(job, new RegExp(`\\n {4}env:\\n {6}RUSTUP_TOOLCHAIN: ${msrv.replace('.', '\\.')}\\.0\\n`));
  assert.match(job, new RegExp(`\\n {6}- run: rustup toolchain install ${msrv.replace('.', '\\.')}\\.0 --profile minimal\\n`));
  assert.doesNotMatch(job, /dtolnay\/|cargo \+/);
});
