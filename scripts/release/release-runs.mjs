// The GitHub Actions runs a release is built from. prepare-windows-release.mjs starts them on the
// release tag; finish-cross-platform-release.mjs reuses the same runs, so the installers the owner
// signed are the ones that ship.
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

/** Starts `workflow` on the release tag and returns the new run's id. */
export function startRun(workflow, tag, tagCommit, fields = []) {
  const known = new Set(dispatchedRuns(workflow).map((run) => run.databaseId));
  gh(['workflow', 'run', workflow, '--ref', tag, ...fields.flatMap((field) => ['-f', field])]);
  for (let attempt = 0; attempt < 30; attempt++) {
    const run = dispatchedRuns(workflow).find((candidate) => !known.has(candidate.databaseId) && candidate.headSha === tagCommit);
    if (run) return String(run.databaseId);
    sleep(2000);
  }
  throw new Error(`Started ${workflow} on ${tag} but could not find the run.`);
}

/** Throws unless the run built the release tag's commit. */
export function assertRunBuilt(runId, tagCommit) {
  const { headSha } = JSON.parse(gh(['run', 'view', String(runId), '--json', 'headSha']));
  if (headSha !== tagCommit) throw new Error(`Run ${runId} built ${headSha}, not the release tag commit ${tagCommit}.`);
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
