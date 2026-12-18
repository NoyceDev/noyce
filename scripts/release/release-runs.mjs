// The GitHub Actions runs a release is built from. prepare-windows-release.mjs starts them on the
// release commit; finish-cross-platform-release.mjs reuses the same runs, so the installers the
// owner smoke-tested and signed are the ones that ship.
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';

// Only these jobs gate a release: a package=true run also carries unrelated jobs (device e2e).
const PACKAGING_JOB = /^(desktop package|native archive|packaged smoke|desktop smoke)/;

function gh(args) {
  return execFileSync('gh', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] });
}

function sleep(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

function dispatchedRuns(workflow, ref) {
  return JSON.parse(gh(['run', 'list', '--workflow', workflow, '--branch', ref, '--event', 'workflow_dispatch', '--limit', '20', '--json', 'databaseId,headSha,url']));
}

/** The commit a tag names in `git ls-remote origin refs/tags/<t> refs/tags/<t>^{}` output; '' when absent. */
export function tagCommitFromLsRemote(output) {
  const lines = output.split('\n').filter(Boolean).map((line) => line.split('\t'));
  // An annotated tag lists its own object first; the peeled ^{} line is the commit.
  return (lines.find(([, name]) => name.endsWith('^{}')) ?? lines[0])?.[0] ?? '';
}

/** The release update public key from NOYCE_UPDATE_PUBLIC_KEY, lowercase; throws unless it is 64 hex. */
export function updatePublicKey(value = process.env.NOYCE_UPDATE_PUBLIC_KEY) {
  if (!/^[0-9a-fA-F]{64}$/.test(value?.trim() ?? '')) throw new Error('Set NOYCE_UPDATE_PUBLIC_KEY to the 64-hex release update public key.');
  return value.trim().toLowerCase();
}

/** Throws unless the binary embeds `key`: option_env! stores it as plain text, in either case. */
export function assertEmbedsKey(file, key) {
  if (!readFileSync(file).toString('latin1').toLowerCase().includes(key)) {
    throw new Error(`${file} does not embed the release update public key (NOYCE_UPDATE_PUBLIC_KEY).`);
  }
}

/**
 * 'done', 'failed' or 'pending' for a package=true run, from `gh run view --json status,conclusion,jobs`.
 * The smoke jobs only appear once the jobs they need finish, so a run with archives or desktop
 * packages but no smoke jobs yet is still pending.
 */
export function packagingState({ status, jobs }) {
  const packaging = jobs.filter((job) => PACKAGING_JOB.test(job.name));
  const has = (prefix) => packaging.some((job) => job.name.startsWith(prefix));
  if (packaging.some((job) => job.status === 'completed' && job.conclusion !== 'success')) return 'failed';
  const complete = packaging.length > 0 && packaging.every((job) => job.status === 'completed')
    && (!has('native archive') || has('packaged smoke')) && (!has('desktop package') || has('desktop smoke'));
  if (complete) return 'done';
  return status === 'completed' ? 'failed' : 'pending';
}

/** Throws unless the run built `commit`. */
export function assertBuiltCommit(run, commit) {
  if (!/^[0-9a-f]{40}$/.test(commit ?? '')) throw new Error(`Expected a full commit id, got ${commit}.`);
  if (run?.headSha !== commit) throw new Error(`Run ${run?.databaseId} built ${run?.headSha}, not the release commit ${commit}.`);
}

/** The run in `after` that is not in `before`, newest first as gh lists them. */
export function newRun(before, after) {
  const known = new Set(before.map((run) => run.databaseId));
  return after.find((run) => !known.has(run.databaseId));
}

/** Calls `find` up to `attempts` times, 2 s apart, until it returns a run; throws if none appears. */
export function pollForRun(find, what, attempts = 30, wait = sleep) {
  for (let attempt = 0; attempt < attempts; attempt++) {
    const run = find();
    if (run) return run;
    wait(2000);
  }
  throw new Error(`No run appeared for ${what}.`);
}

/** Starts `workflow` on `ref`, checks the new run builds `commit`, and returns its id and URL. */
export function startRun(workflow, ref, commit, fields = []) {
  const before = dispatchedRuns(workflow, ref);
  gh(['workflow', 'run', workflow, '--ref', ref, ...fields.flatMap((field) => ['-f', field])]);
  let run;
  try {
    run = pollForRun(() => newRun(before, dispatchedRuns(workflow, ref)), `${workflow} on ${ref}`);
  } catch {
    throw new Error(`Started ${workflow} on ${ref}, but no run appeared within a minute. Find it with: gh run list --workflow ${workflow} --branch ${ref} --event workflow_dispatch`);
  }
  try {
    assertBuiltCommit(run, commit);
  } catch (error) {
    let note = `Cancelled run ${run.databaseId}.`;
    try { gh(['run', 'cancel', String(run.databaseId)]); } catch { note = `Could not cancel it; run: gh run cancel ${run.databaseId}`; }
    throw new Error(`${error.message} ${note}`, { cause: error });
  }
  return { id: String(run.databaseId), url: run.url };
}

/** Waits up to 5 minutes for the ci.yml run of `headSha` on `branch` to appear, then for it to pass. */
export function waitForBranchCi(branch, headSha) {
  const run = pollForRun(() => JSON.parse(gh(['run', 'list', '--workflow', 'ci.yml', '--branch', branch, '--limit', '20', '--json', 'databaseId,headSha']))
    .find((candidate) => candidate.headSha === headSha), `ci.yml on ${branch} at ${headSha}`, 150);
  waitForRun(run.databaseId);
}

/** Throws unless the run built `commit`. */
export function assertRunBuilt(runId, commit) {
  const { headSha } = JSON.parse(gh(['run', 'view', String(runId), '--json', 'headSha']));
  assertBuiltCommit({ databaseId: runId, headSha }, commit);
}

/**
 * Polls a package=true ci.yml run every 30 s, for up to 2 hours, until its packaging jobs are done.
 * Throws as soon as one fails; the run's other jobs (device e2e) are not waited for.
 */
export function waitForPackaging(runId, attempts = 240, wait = sleep, view = () => JSON.parse(gh(['run', 'view', String(runId), '--json', 'status,conclusion,jobs']))) {
  for (let attempt = 0; attempt < attempts; attempt++) {
    const run = view();
    const state = packagingState(run);
    if (state === 'done') return;
    if (state === 'failed') {
      const failed = run.jobs.filter((job) => PACKAGING_JOB.test(job.name) && job.status === 'completed' && job.conclusion !== 'success');
      throw new Error(`Packaging jobs in run ${runId} did not all pass: ${failed.map((job) => `${job.name} (${job.conclusion})`).join(', ') || `the run ended as ${run.conclusion || run.status}`}`);
    }
    wait(30_000);
  }
  throw new Error(`Run ${runId}'s packaging jobs had not finished after 2 hours; check it with: gh run view ${runId}`);
}

/** Waits for a run and throws unless it succeeded. */
export function waitForRun(runId) {
  execFileSync('gh', ['run', 'watch', String(runId), '--exit-status'], { stdio: 'inherit' });
}
