// The GitHub Actions runs a release is built from. prepare-windows-release.mjs starts them on the
// release commit; finish-cross-platform-release.mjs reuses the same runs, so the installers the
// owner smoke-tested and signed are the ones that ship.
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, readFileSync, rmSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

// Every ci.yml job gates a release except those with continue-on-error, which cannot fail the run.
const NON_GATING_JOB = /^handoff evals/;
// Jobs ci.yml skips by design in a package=true run (`if: ... && !inputs.package`): GitHub still lists them, as skipped.
const SKIPPED_IN_RELEASE_JOB = /^device e2e \(ios simulator\)$/;
// The jobs each run (by RUN_WORKFLOWS flag) must list before it counts as passed, by name prefix. A package=true ci.yml
// run has all of its own; the jobs that test the packages are listed only once they are built.
const REQUIRED_JOBS = {
  '--package-run': ['native archive', 'desktop package'],
  '--ci-run': ['release build / native archive', 'release build / desktop package', 'desktop smoke', 'console e2e (Windows release binary'],
  '--npm-run': ['npm binary'],
};
// gh finds the repository from its working folder, so it runs there wherever the script was started.
const root = fileURLToPath(new URL('../../', import.meta.url));

/**
 * The workflow of each run a release uses, by the flag that names it. `--package-run` builds the files that ship
 * (release-build.yml runs nothing else, so no third-party test code can replace them); `--ci-run` is ci.yml
 * with package=true, every test plus the same packages again for the smoke and e2e jobs; `--npm-run` builds
 * the two extra npm binaries and their command-line archives.
 */
export const RUN_WORKFLOWS = { '--package-run': 'release-build.yml', '--ci-run': 'ci.yml', '--npm-run': 'npm-release-build.yml' };

const SHIPPED = [
  'release-windows-x64', 'desktop-windows-11-arm-arm64', 'desktop-ubuntu-22.04-x64', 'desktop-macos-15-intel-x64', 'desktop-macos-15-arm64',
  'native-aarch64-apple-darwin', 'native-x86_64-apple-darwin', 'native-aarch64-unknown-linux-gnu', 'native-x86_64-unknown-linux-gnu',
];
const CLI_ARCHIVES = ['cli-archive-win32-arm64', 'cli-archive-linux-x64-musl'];

/**
 * The artifacts the release downloads: prepare takes `prepare` from the release-build.yml run and `cli` from the
 * npm-release-build.yml run; finish takes `release` and `npm` from the same runs. release-runs.test.mjs checks the workflows upload them.
 */
export const ARTIFACTS = {
  prepare: [...SHIPPED, 'release-windows-arm64'],
  cli: CLI_ARCHIVES,
  release: SHIPPED,
  npm: ['npm-extra-win32-arm64', 'npm-extra-linux-x64-musl', ...CLI_ARCHIVES],
};

/** `gh run download` arguments for `names` only. */
export const downloadArgs = (runId, names, dir) => ['run', 'download', String(runId), ...names.flatMap((name) => ['-n', name]), '--dir', dir];

/**
 * Uncommitted changes to tracked files, except the ones prepare and finish write themselves. Anything else,
 * such as an edit to install.sh, would ship with the website deploy.
 */
export function uncommittedChanges(cwd) {
  return execFileSync('git', [
    'status', '--porcelain', '--untracked-files=no', '--', '.',
    ':!web/public/downloads/SHA256SUMS*', ':!web/public/downloads/THIRD_PARTY_NOTICES.html',
    ':!web/public/downloads/noyce-android-console-v*.json', ':!npm/noyce/THIRD_PARTY_NOTICES.html',
  ], { cwd, encoding: 'utf8' }).trim();
}

/**
 * `args` for a Windows shell, which npm and npx (.cmd scripts) need: Node joins them with spaces unquoted,
 * so quote any argument cmd would split or interpret.
 */
export function cmdArgs(args) {
  return args.map((arg) => {
    if (/["%]/.test(arg)) throw new Error(`Cannot pass ${arg} through cmd.`);
    return /[\s&|<>^(),;=]/.test(arg) ? `"${arg}"` : arg;
  });
}

function gh(args) {
  return execFileSync('gh', args, { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] });
}

function sleep(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

function dispatchedRuns(workflow, ref) {
  return JSON.parse(gh(['run', 'list', '--workflow', workflow, '--branch', ref, '--event', 'workflow_dispatch', '--limit', '20', '--json', 'databaseId,headSha,url']));
}

/**
 * A new, empty fixed-name folder under the system temp folder, with any copy a stopped run left removed. Ctrl-C
 * or a closed terminal skips `finally`, so a killed run's folder lasts only until the next run calls this.
 */
export function tempDir(name) {
  const dir = path.join(os.tmpdir(), name);
  rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
  // Not recursive, and private: a folder another user of a shared temp folder made after the clear throws EEXIST.
  mkdirSync(dir, { mode: 0o700 });
  return dir;
}

/** The commit a tag names in `git ls-remote origin refs/tags/<t> refs/tags/<t>^{}` output; '' when absent. */
export function tagCommitFromLsRemote(output) {
  const lines = output.split('\n').filter(Boolean).map((line) => line.split('\t'));
  // An annotated tag lists its own object first; the peeled ^{} line is the commit.
  return (lines.find(([, name]) => name.endsWith('^{}')) ?? lines[0])?.[0] ?? '';
}

/**
 * 'yes', 'no' or 'unknown' from a spawnSync result of `gh release view` or `npm view <name>@<version> version`:
 * found, absent (`notFound` matches the error, or npm printed nothing), or the check itself failed.
 */
export function publishedState({ status, stdout, stderr }, notFound) {
  if (status === 0) return stdout?.trim() ? 'yes' : 'no';
  return notFound.test(stderr ?? '') ? 'no' : 'unknown';
}

const published = (command, args, notFound) => {
  const shell = process.platform === 'win32' && command === 'npm';
  return publishedState(spawnSync(command, shell ? cmdArgs(args) : args, { cwd: root, encoding: 'utf8', shell }), notFound);
};
/** Whether v`version` has a GitHub release: 'yes', 'no' or 'unknown'. */
export const releaseState = (version) => published('gh', ['release', 'view', `v${version}`, '--json', 'tagName'], /release not found/i);
/** Whether `name`@`version` is on npm: 'yes', 'no' or 'unknown'. */
export const npmState = (name, version) => published('npm', ['view', `${name}@${version}`, 'version'], /E404/);

/** Why prepare stops when the tag names another commit, with the way out only when nothing is published. */
export function staleTagMessage({ version, tagCommit, commit, name, release, npm }) {
  const stop = `Tag v${version} already points at ${tagCommit}, not ${commit}.`;
  const move = `git push origin :refs/tags/v${version} && git tag -d v${version}, then run prepare again.`;
  if (release === 'yes' || npm === 'yes') return `${stop} v${version} is already published; release the fix as a new version.`;
  if (release === 'no' && npm === 'no') return `${stop} Nothing is published for v${version} (no GitHub release, no ${name}@${version}), so move the tag: ${move}`;
  return `${stop} Could not check whether v${version} is published. Only if there is no GitHub release and no ${name}@${version}: ${move}`;
}

/**
 * Throws unless the GitHub release for `version` is known to be absent (`release` from publishedState):
 * prepare rewrites latest.json unsigned, and a later deploy would then break Windows updates.
 */
export function assertNotReleased(version, release) {
  if (release === 'yes') throw new Error(`v${version} is already released; prepare would replace its signed latest.json with an unsigned one. Bump the version for a new release.`);
  if (release !== 'no') throw new Error(`Could not check whether v${version} is already released (gh release view v${version}); try again.`);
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

/** Runs with a failed or cancelled job; `gh run rerun <id> --failed` can retry each in place once it has finished. */
export class RunFailedError extends Error {
  constructor(runIds, message) {
    super(message);
    this.runIds = [runIds].flat().map(String);
  }
}

/**
 * What prepare prints after `error`, besides its message. `runs` maps each RUN_WORKFLOWS flag to the run it names
 * (absent until started); `started` is set once prepare started a run for this release (one it could not read too) or
 * found the given runs build the release commit, `passed` once every run passed. Reusing the runs helps only while they may still be running.
 */
export function prepareFailureHint(error, { runs, started, passed }) {
  const flags = Object.keys(RUN_WORKFLOWS);
  const reuse = flags.map((flag) => `${flag} ${runs[flag] || '<id>'}`).join(' ');
  if (error instanceof RunFailedError) {
    return [
      `Once gh run view shows ${error.runIds.length > 1 ? 'them' : 'it'} finished, re-run the failed and cancelled jobs with: ${error.runIds.map((id) => `gh run rerun ${id} --failed`).join(' && ')}`,
      `Once ${error.runIds.length > 1 ? 'they are' : 'it is'} in progress again, reuse the runs with ${reuse}.`,
    ];
  }
  if (!started || error.moved) return [];
  const named = flags.filter((flag) => runs[flag]).map((flag) => `${RUN_WORKFLOWS[flag]} run ${runs[flag]}`).join(', ');
  // A run started by hand would need the release branch prepare deletes, so start all three again.
  if (flags.some((flag) => !runs[flag])) {
    return [`Not every run started. Cancel ${named} with: ${flags.filter((flag) => runs[flag]).map((flag) => `gh run cancel ${runs[flag]}`).join(' && ')}, then run prepare again.`];
  }
  if (passed) {
    return [
      `${named} passed; fix the problem above. If it was on this machine (a download, a leftover file), run again with ${reuse}; if it is in what the runs built, such as a missing update key, fix that and start new runs.`,
    ];
  }
  return [`${named} may still be running; reuse them with ${reuse}.`];
}

/**
 * The run's gating jobs that finished without passing (a skipped job counts: it did not run, unless ci.yml skips it in every
 * release run). Not a job marked `noRunner`, nor in its run a skipped one, which may have needed it: a re-run runs both.
 */
export function failedJobs(jobs) {
  const noRunner = jobs.some((job) => job.noRunner);
  return jobs.filter((job) => !NON_GATING_JOB.test(job.name) && job.status === 'completed' && job.conclusion !== 'success' && !job.noRunner
    && !(job.conclusion === 'skipped' && (noRunner || SKIPPED_IN_RELEASE_JOB.test(job.name))));
}

/**
 * Whether GitHub ended the job because no machine took it. Such a job is cancelled with no steps, but so is one a person
 * cancelled while it was queued: only the annotation tells them apart. A job's id is also its check run's.
 */
export function gotNoRunner(jobId) {
  return JSON.parse(gh(['api', `repos/{owner}/{repo}/check-runs/${jobId}/annotations`])).some(({ message }) => /was not acquired by Runner/i.test(message));
}

/**
 * 'done', 'failed', 'no-runner' or 'pending' for a run, from `gh run view --json status,jobs`. Fails as soon as a gating
 * job fails; 'no-runner' once the whole run has finished and only jobs marked `noRunner` keep it from passing; done only
 * once the whole run has finished with every `required` job (by name prefix) listed.
 */
export function releaseRunState({ status, jobs }, required = REQUIRED_JOBS['--ci-run']) {
  if (failedJobs(jobs).length) return 'failed';
  if (status !== 'completed') return 'pending';
  if (jobs.some((job) => job.noRunner)) return 'no-runner';
  return required.every((prefix) => jobs.some((job) => job.name.startsWith(prefix))) ? 'done' : 'failed';
}

/** Throws unless the run built `commit`. */
export function assertBuiltCommit(run, commit, workflow) {
  if (!/^[0-9a-f]{40}$/.test(commit ?? '')) throw new Error(`Expected a full commit id, got ${commit}.`);
  if (run?.headSha !== commit) throw new Error(`Run ${run?.databaseId} built ${run?.headSha}, not the release commit ${commit}.`);
  // A run id from the other workflow would pass the commit check: compare the workflow's own `name:`.
  const name = workflow && /^name:\s*(.+)$/m.exec(readFileSync(new URL(`../../.github/workflows/${workflow}`, import.meta.url), 'utf8'))?.[1].trim();
  if (workflow && run?.workflowName !== name) throw new Error(`Run ${run?.databaseId} is a "${run?.workflowName}" run, not ${workflow} ("${name}").`);
}

/** The run id in `gh workflow run` output (`.../actions/runs/<id>`), or '' when gh printed none. */
export function runIdFromDispatch(output) {
  return /\/actions\/runs\/(\d+)/.exec(output)?.[1] ?? '';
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

/**
 * Starts `workflow` on `ref`, checks the new run builds `commit`, and returns its id and URL. If `ref` moved,
 * cancels the new run and the `cancelOnMove` runs, and throws an error with `moved` set. If the new run could not be
 * read, throws an error with its id as `runId`.
 */
export function startRun(workflow, ref, commit, fields = [], cancelOnMove = []) {
  const before = dispatchedRuns(workflow, ref);
  const id = runIdFromDispatch(gh(['workflow', 'run', workflow, '--ref', ref, ...fields.flatMap((field) => ['-f', field])]));
  let run;
  try {
    // gh 2.87+ prints the new run's URL; GitHub can still answer without it, so fall back to the run list.
    run = id ? JSON.parse(gh(['run', 'view', id, '--json', 'databaseId,headSha,url'])) : pollForRun(() => newRun(before, dispatchedRuns(workflow, ref)), `${workflow} on ${ref}`);
  } catch (error) {
    // runId: the run started, so prepare cancels it or names it among the runs to cancel.
    if (id) throw Object.assign(new Error(`Started ${workflow} run ${id} on ${ref}, but could not read it (${error.message.trim()}). Check it with: gh run view ${id}`, { cause: error }), { runId: id });
    throw new Error(`Started ${workflow} on ${ref}, but no run appeared within a minute. Find it with: gh run list --workflow ${workflow} --branch ${ref} --event workflow_dispatch`, { cause: error });
  }
  try {
    assertBuiltCommit(run, commit);
  } catch (error) {
    // The branch moved: this run, and any started before it for the same release, built or build the wrong commit.
    const notes = [run.databaseId, ...cancelOnMove].map((id) => {
      try { gh(['run', 'cancel', String(id)]); return `Cancelled run ${id}.`; } catch { return `Could not cancel run ${id}; run: gh run cancel ${id}`; }
    });
    throw Object.assign(new Error(`${error.message} ${notes.join(' ')} Start the release again from ${ref}'s new head.`, { cause: error }), { moved: true });
  }
  return { id: String(run.databaseId), url: run.url };
}

/** Waits up to 5 minutes for the ci.yml run of `headSha` on `branch` to appear, then for it to pass. */
export function waitForBranchCi(branch, headSha) {
  const run = pollForRun(() => JSON.parse(gh(['run', 'list', '--workflow', 'ci.yml', '--branch', branch, '--limit', '20', '--json', 'databaseId,headSha']))
    .find((candidate) => candidate.headSha === headSha), `ci.yml on ${branch} at ${headSha}`, 150);
  waitForRun(run.databaseId);
}

/**
 * Throws unless the run is a `workflow` run (a RUN_WORKFLOWS value) that built `commit` and, when `attempt` is given,
 * is still on that attempt: a re-run replaces the files prepare checked and the owner signed.
 */
export function assertRunBuilt(runId, commit, workflow, attempt) {
  const { headSha, workflowName, attempt: current } = JSON.parse(gh(['run', 'view', String(runId), '--json', 'headSha,workflowName,attempt']));
  assertBuiltCommit({ databaseId: runId, headSha, workflowName }, commit, workflow);
  if (attempt !== undefined && String(current) !== String(attempt)) {
    throw new Error(`${workflow} run ${runId} was re-run (attempt ${current}, not ${attempt} as prepare-windows-release.mjs passed), so its files may differ from the ones checked and signed. Prepare the release again.`);
  }
}

/**
 * Throws unless each run in `runs` (RUN_WORKFLOWS flag to run id) is a run of that flag's workflow that built `commit`,
 * on the attempt `attempts` gives for its flag, if any.
 */
export function assertRunsBuilt(runs, commit, attempts = {}) {
  for (const [flag, runId] of Object.entries(runs)) assertRunBuilt(runId, commit, RUN_WORKFLOWS[flag], attempts[flag]);
}

/** `<id>@<attempt>` as prepare prints it for finish, split; throws on anything else. */
export function parseRunAttempt(value, flag) {
  const match = /^(\d+)@(\d+)$/.exec(value ?? '');
  if (!match) throw new Error(`Pass ${flag} <id>@<attempt> as prepare-windows-release.mjs printed it.`);
  return { id: match[1], attempt: match[2] };
}

// GitHub gives up on a job after 15 to 20 minutes without a machine; preparing 2.5.1 one macOS job met that 7 times in a row.
const MAX_RERUNS = 10;

/**
 * Polls the runs (RUN_WORKFLOWS flag to run id) together every 30 s, for up to 2 hours, until each has passed every
 * gating job (all but the report-only ones), and resolves to the attempt each passed on, by flag. On the first failed job
 * it cancels every run that has not passed, so none builds on for an hour, and rejects with a RunFailedError naming them.
 * A job that got no runner cancels nothing: once its run has finished, that job and the ones that need it are re-run, up to
 * MAX_RERUNS times a run and with 2 more hours each time. gh run view lists all of a run's jobs.
 */
export async function waitForReleaseRuns(runs, attempts = 240, wait = delay,
  view = (id) => JSON.parse(gh(['run', 'view', id, '--json', 'status,conclusion,jobs,attempt'])), cancel = (id) => gh(['run', 'cancel', id]),
  noRunner = gotNoRunner, rerun = (id) => gh(['run', 'rerun', id, '--failed'])) {
  const named = ([flag, id]) => `${RUN_WORKFLOWS[flag]} run ${id}`;
  // The attempts re-run here, by flag.
  const reran = Object.fromEntries(Object.keys(runs).map((flag) => [flag, []]));
  for (let attempt = 0; attempt < attempts; attempt++) {
    const states = Object.entries(runs).map(([flag, id]) => {
      const run = view(String(id));
      // GitHub can still show the finished attempt just after its re-run was asked for.
      if (reran[flag].includes(run.attempt)) return { flag, id: String(id), run, state: 'pending' };
      for (const job of failedJobs(run.jobs)) job.noRunner = job.conclusion === 'cancelled' && job.steps?.length === 0 && noRunner(job.databaseId);
      return { flag, id: String(id), run, state: releaseRunState(run, REQUIRED_JOBS[flag]) };
    });
    if (states.every(({ state }) => state === 'done')) return Object.fromEntries(states.map(({ flag, run }) => [flag, String(run.attempt)]));
    const failed = states.filter(({ state }) => state === 'failed');
    for (const { flag, id, run } of failed) {
      // GitHub lists a skipped reusable workflow call as the calling job alone. Re-running such a run never builds them.
      if (run.jobs.some((job) => /^release build\b/.test(job.name) && job.conclusion === 'skipped')) {
        throw new Error(`Run ${id} is not a package=true run, so it built no packages. Start ci.yml with package=true.`);
      }
      if (!failedJobs(run.jobs).length) throw new Error(`${named([flag, id])} ended as ${run.conclusion || run.status} without the jobs it must run; start a new one${flag === '--ci-run' ? ' with package=true' : ''}.`);
    }
    if (failed.length) {
      const open = states.filter(({ state }) => state !== 'done');
      const notes = open.filter(({ run }) => run.status !== 'completed').map(({ id }) => {
        try { cancel(id); return `Cancelled run ${id}.`; } catch { return `Could not cancel run ${id}; run: gh run cancel ${id}`; }
      });
      const why = failed.map(({ flag, id, run }) => `${named([flag, id])}: ${failedJobs(run.jobs).map((job) => `${job.name} (${job.conclusion})`).join(', ')}`);
      throw new RunFailedError(open.map(({ id }) => id), `Did not pass: ${why.join('; ')}. ${notes.join(' ')}`.trim());
    }
    for (const { flag, id, run } of states.filter(({ state }) => state === 'no-runner')) {
      const jobs = run.jobs.filter((job) => job.noRunner).map((job) => job.name).join(', ');
      if (reran[flag].length >= MAX_RERUNS) {
        throw new RunFailedError(id, `GitHub had no machine for ${jobs} in ${named([flag, id])}, also after ${MAX_RERUNS} re-runs. Nothing failed and no run was cancelled; try again when GitHub has machines free.`);
      }
      rerun(id);
      reran[flag].push(run.attempt);
      console.log(`GitHub had no machine for ${jobs} in ${named([flag, id])}; re-running (${reran[flag].length} of ${MAX_RERUNS}).`);
      attempt = 0;
    }
    // Awaited, so prepare's signal handler can run between polls.
    await wait(30_000);
  }
  throw new Error(`The runs had not finished after 2 hours${Object.values(reran).some((list) => list.length) ? ' since the last re-run' : ''}; check them with: ${Object.values(runs).map((id) => `gh run view ${id}`).join(', ')}`);
}

/** Waits up to `timeoutMs` (3 hours) for a run and throws unless it succeeded. */
export function waitForRun(runId, timeoutMs = 3 * 60 * 60 * 1000) {
  try {
    execFileSync('gh', ['run', 'watch', String(runId), '--exit-status'], { cwd: root, stdio: 'inherit', timeout: timeoutMs });
  } catch (error) {
    if (error.code === 'ETIMEDOUT') throw new Error(`Run ${runId} had not finished after ${Math.round(timeoutMs / 60_000)} minutes; check it with: gh run view ${runId}`, { cause: error });
    const { conclusion } = JSON.parse(gh(['run', 'view', String(runId), '--json', 'conclusion']));
    if (conclusion && conclusion !== 'success') throw new RunFailedError(runId, `Run ${runId} ended as ${conclusion}.`);
    throw error;
  }
}

/**
 * The signal that stopped the gh or git behind `error` (or the error it wraps), if one did. On Windows Ctrl-C sends no
 * signal: gh, a Go program, exits with STATUS_CONTROL_C_EXIT and Git for Windows with 130 (128 + SIGINT), both read here
 * as SIGINT.
 */
export function stopSignal(error) {
  for (const stopped of [error, error?.cause]) {
    if (stopped?.signal) return stopped.signal;
    if (stopped?.status >>> 0 === 0xC000013A || stopped?.status === 130) return 'SIGINT';
  }
  return undefined;
}
