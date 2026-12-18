// The GitHub Actions runs a release is built from. prepare-windows-release.mjs starts them on the
// release commit; finish-cross-platform-release.mjs reuses the same runs, so the installers the
// owner smoke-tested and signed are the ones that ship.
import { execFileSync } from 'node:child_process';

// Only these jobs gate a release: a package=true run also carries unrelated jobs (device e2e).
const PACKAGING_JOB = /^(desktop package|native archive|packaged smoke|desktop smoke)/;

function gh(args) {
  return execFileSync('gh', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] });
}

function sleep(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

function dispatchedRuns(workflow) {
  return JSON.parse(gh(['run', 'list', '--workflow', workflow, '--event', 'workflow_dispatch', '--limit', '20', '--json', 'databaseId,headSha']));
}

/** Names of the packaging jobs that did not pass; empty when the run can ship. */
export function failedPackagingJobs(jobs) {
  const packaging = jobs.filter((job) => PACKAGING_JOB.test(job.name));
  if (!packaging.length) return ['no packaging jobs found'];
  return packaging.filter((job) => job.conclusion !== 'success').map((job) => `${job.name} (${job.conclusion})`);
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

/** Starts `workflow` on `ref`, checks the new run builds `commit`, and returns its id. */
export function startRun(workflow, ref, commit, fields = []) {
  const before = dispatchedRuns(workflow);
  gh(['workflow', 'run', workflow, '--ref', ref, ...fields.flatMap((field) => ['-f', field])]);
  for (let attempt = 0; attempt < 30; attempt++) {
    const run = newRun(before, dispatchedRuns(workflow));
    if (run) {
      assertBuiltCommit(run, commit);
      return String(run.databaseId);
    }
    sleep(2000);
  }
  throw new Error(`Started ${workflow} on ${ref} but could not find the run.`);
}

/** Throws unless the run built `commit`. */
export function assertRunBuilt(runId, commit) {
  const { headSha } = JSON.parse(gh(['run', 'view', String(runId), '--json', 'headSha']));
  assertBuiltCommit({ databaseId: runId, headSha }, commit);
}

/** Waits for a package=true ci.yml run and throws unless every packaging job passed. */
export function waitForPackaging(runId) {
  execFileSync('gh', ['run', 'watch', String(runId)], { stdio: 'inherit' });
  const failed = failedPackagingJobs(JSON.parse(gh(['run', 'view', String(runId), '--json', 'jobs'])).jobs);
  if (failed.length) throw new Error(`Packaging jobs in run ${runId} did not all pass: ${failed.join(', ')}`);
}

/** Waits for a run and throws unless it succeeded. */
export function waitForRun(runId) {
  execFileSync('gh', ['run', 'watch', String(runId), '--exit-status'], { stdio: 'inherit' });
}
