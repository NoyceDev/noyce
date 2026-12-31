import { REMOTE_AGENTS } from '../../data/remote-agents.js';

// Scheduled task form and run list logic, kept free of React so it can be unit tested.

export type When = 'every' | 'daily' | 'weekdays' | 'pr_opened' | 'pr_check_failed' | 'pr_review_requested';
export type Unit = 'minutes' | 'hours';
export type Access = 'project' | 'edits' | 'commands';
/** A project's trust setting: Ask, Trust edits or Trust fully. */
export type Trust = 'ask' | 'edits' | 'full' | 'skip_all';
export type Missed = 'run_once' | 'skip';
export type AgentId = string;
export type CliProfile = { id: string; name: string };
export type TerminalCli = { id: string; name?: string; label?: string; binary: string; installed: boolean };

/** A saved task as the desktop sends it (`automation_jobs_list`). */
export type Job = {
  id: string;
  name: string;
  repo: string;
  agent: string;
  model?: string | null;
  prompt: string;
  trigger_kind: 'interval' | 'pr_opened' | 'pr_check_failed' | 'pr_review_requested';
  repeat?: 'interval' | 'daily' | 'weekdays';
  interval_minutes: number;
  time_of_day?: string | null;
  paused: boolean;
  cancelled: boolean;
  next_run_at: string;
  last_run_at?: string | null;
  ask_before_run?: boolean;
  access?: Access;
  timeout_minutes?: number;
  missed?: Missed;
  last_skip?: { at: string; reason: string; detail?: string | null } | null;
  /** The SSH machine runs start on; absent for this computer. */
  machine_id?: string | null;
};

/** One run as the desktop sends it (`automation_runs_list`). */
export type Run = {
  id: string;
  source: string;
  source_id: string;
  event_key: string;
  name: string;
  repo: string;
  agent: string;
  model?: string | null;
  prompt: string;
  machine_id?: string | null;
  session_id: string;
  status: string;
  created_at: string;
  updated_at: string;
  error?: string | null;
  launched?: boolean;
  started_at?: string | null;
  finished_at?: string | null;
  needs_you?: string | null;
  limit_hit?: boolean;
  output?: string | null;
  /** Its folder is in no Git project, so the agent works in the folder itself: nothing to merge or discard. */
  in_folder?: boolean;
};

export type FormState = {
  name: string;
  agent: AgentId;
  model: string;
  repo: string;
  prompt: string;
  when: When;
  every: string;
  unit: Unit;
  time: string;
  access: Access;
  askFirst: boolean;
  timeout: string;
  missed: Missed;
  /** '' is this computer, else the SSH machine's id; `repo` is then the folder there. */
  machine: string;
};

export const AGENT_NAMES: Record<string, string> = Object.fromEntries(REMOTE_AGENTS.map((a) => [a.agent, a.name]));
const CORE_AGENTS: [string, string][] = REMOTE_AGENTS.filter((a) => !usesAgentDefaults(a.agent)).map((a) => [a.agent, a.name]);

/** Whether Noyce has no scoped permission options for `agent` and leaves permissions to the agent's own defaults. */
export function usesAgentDefaults(agent: string): boolean {
  return !['claude-code', 'claude', 'codex', 'antigravity', 'agy'].includes(agent);
}

/** Whether Noyce can reopen a run's chat and ask it to continue once a usage limit resets. */
export function canResumeOnLimit(agent: string): boolean {
  return ['claude-code', 'claude', 'codex'].includes(agent);
}

/** Display name for any automation agent id (built-in, OpenCode, terminal agent, plugin preset, or saved CLI profile). */
export function agentLabel(agent: string, profiles: CliProfile[] = []): string {
  if (agent in AGENT_NAMES) return AGENT_NAMES[agent];
  if (agent.startsWith('cli:')) {
    const id = agent.slice(4);
    return profiles.find((p) => p.id === id)?.name || id;
  }
  if (agent.startsWith('generic-cli:plugin:')) {
    return agent.replace(/^generic-cli:plugin:/, '').split(':').pop() || agent;
  }
  return agent.replace(/^generic-cli:/, '');
}

/** The agent options offered by the scheduled task form for a target. */
export function automationAgentOptions({
  machineAgents,
  installedClis = [],
  cliProfiles = [],
  currentAgent = '',
}: {
  machineAgents?: string[] | null;
  installedClis?: TerminalCli[];
  cliProfiles?: CliProfile[];
  currentAgent?: string;
}): [string, string][] {
  const options: [string, string][] = [];
  const push = (id: string, label: string) => {
    if (id && !options.some(([existing]) => existing === id)) options.push([id, label]);
  };
  if (machineAgents) {
    for (const id of machineAgents) push(id, agentLabel(id, cliProfiles));
  } else {
    for (const [id, label] of CORE_AGENTS) push(id, label);
    for (const cli of installedClis) {
      if (!cli.installed) continue;
      const id = cli.id === 'opencode' ? 'opencode' : `generic-cli:${cli.binary}`;
      push(id, cli.name || cli.label || agentLabel(id, cliProfiles));
    }
  }
  for (const profile of cliProfiles) {
    if (profile.id) push(`cli:${profile.id}`, `${profile.name || profile.id} (CLI profile)`);
  }
  if (currentAgent && !options.some(([id]) => id === currentAgent)) {
    push(currentAgent, agentLabel(currentAgent, cliProfiles));
  }
  return options;
}

/** Time limits offered in the form, in minutes. */
export const TIMEOUTS: [string, string][] = [['15', '15 minutes'], ['30', '30 minutes'], ['60', '1 hour'], ['120', '2 hours'], ['240', '4 hours'], ['480', '8 hours'], ['720', '12 hours']];

/** The offered time limits, with the task's own one among them when an agent chose another. */
export function timeoutOptions(minutes: string): [string, string][] {
  if (!minutes || TIMEOUTS.some(([value]) => value === minutes)) return TIMEOUTS;
  return [...TIMEOUTS, [minutes, `${minutes} minutes`] as [string, string]].sort(([a], [b]) => Number(a) - Number(b));
}

export const MIN_MINUTES = 5;
export const MAX_MINUTES = 10080;

export function defaultForm(): FormState {
  return { name: '', agent: 'claude-code', model: '', repo: '', prompt: '', when: 'daily', every: '1', unit: 'hours', time: '09:00', access: 'project', askFirst: false, timeout: '60', missed: 'run_once', machine: '' };
}

const PR_WHENS: When[] = ['pr_opened', 'pr_check_failed', 'pr_review_requested'];
export const isPullRequestWhen = (when: When) => PR_WHENS.includes(when);

/** The form filled in from a saved task, for Edit. */
export function formFromJob(job: Job): FormState {
  const base = defaultForm();
  const when: When = job.trigger_kind !== 'interval' ? job.trigger_kind
    : job.repeat === 'daily' ? 'daily' : job.repeat === 'weekdays' ? 'weekdays' : 'every';
  const hours = job.interval_minutes % 60 === 0;
  return {
    ...base,
    name: job.name,
    agent: job.agent?.trim() || 'codex',
    model: job.model?.trim() || '',
    repo: job.repo,
    prompt: job.prompt,
    when,
    every: String(hours ? job.interval_minutes / 60 : job.interval_minutes),
    unit: hours ? 'hours' : 'minutes',
    time: job.time_of_day || base.time,
    access: job.access === 'commands' || job.access === 'edits' ? job.access : 'project',
    askFirst: job.ask_before_run === true,
    timeout: String(job.timeout_minutes ?? 60),
    missed: job.missed === 'skip' ? 'skip' : 'run_once',
    machine: job.machine_id || '',
  };
}

export type FieldErrors = Partial<Record<'name' | 'repo' | 'prompt' | 'every' | 'time' | 'when', string>>;

/** Minutes between runs for an "every" schedule, or null when the number is not usable. */
export function intervalMinutes(state: Pick<FormState, 'every' | 'unit'>): number | null {
  if (!/^\d+$/.test(state.every.trim())) return null;
  const n = Number(state.every.trim());
  return state.unit === 'hours' ? n * 60 : n;
}

const TIME = /^([01]?\d|2[0-3]):([0-5]\d)$/;

/** Field errors in plain words. `githubReady` says whether pull request triggers can work. */
export function validate(state: FormState, githubReady: boolean): FieldErrors {
  const errors: FieldErrors = {};
  if (!state.name.trim()) errors.name = 'Give the task a name.';
  if (!state.repo.trim()) errors.repo = 'Choose the project folder the agent works in.';
  if (!state.prompt.trim()) errors.prompt = 'Write what the agent should do.';
  else if (state.prompt.length > 16000) errors.prompt = 'Keep the instructions under 16,000 characters.';
  if (state.when === 'every') {
    const minutes = intervalMinutes(state);
    if (minutes === null) errors.every = 'Enter a whole number.';
    else if (minutes < MIN_MINUTES) errors.every = 'Use 5 minutes or more.';
    else if (minutes > MAX_MINUTES) errors.every = 'Use at most 7 days (168 hours).';
  }
  if ((state.when === 'daily' || state.when === 'weekdays') && !TIME.test(state.time.trim())) errors.time = 'Choose a time, for example 09:00.';
  if (isPullRequestWhen(state.when) && !githubReady) errors.when = 'Sign in to GitHub first (see Bots), or choose a time instead.';
  return errors;
}

/** One sentence next to a disabled Save button saying what is still needed. */
export function missingSummary(errors: FieldErrors): string {
  const missing = [errors.name && 'a name', errors.repo && 'a project folder', errors.prompt && 'instructions'].filter(Boolean) as string[];
  const other = errors.every || errors.time || errors.when;
  if (missing.length === 0) return other ? `Fix the schedule: ${other}` : '';
  const list = missing.length === 1 ? missing[0] : `${missing.slice(0, -1).join(', ')} and ${missing[missing.length - 1]}`;
  return `Add ${list} to save.`;
}

/** The request `automation_job_create` / `automation_job_update` take. */
export function toRequest(state: FormState, timezoneOffsetMinutes: number): Record<string, unknown> {
  const pr = isPullRequestWhen(state.when);
  return {
    name: state.name.trim(),
    agent: state.agent,
    model: state.model.trim() || null,
    repo: state.repo.trim(),
    prompt: state.prompt.trim(),
    trigger_kind: pr ? state.when : 'interval',
    repeat: state.when === 'daily' || state.when === 'weekdays' ? state.when : 'interval',
    interval_minutes: intervalMinutes(state) ?? 60,
    time_of_day: state.time.trim(),
    timezone_offset_minutes: timezoneOffsetMinutes,
    ask_before_run: state.askFirst,
    access: state.access,
    timeout_minutes: Number(state.timeout) || 60,
    missed: state.missed,
    machine_id: state.machine || null,
  };
}

const pad = (n: number) => String(n).padStart(2, '0');
const minutesText = (minutes: number) => {
  if (minutes % 1440 === 0) return minutes === 1440 ? 'day' : `${minutes / 1440} days`;
  if (minutes % 60 === 0) return minutes === 60 ? 'hour' : `${minutes / 60} hours`;
  return `${minutes} minutes`;
};

/** A task's schedule in plain words: "Every day at 09:00". */
export function describeSchedule(job: Pick<Job, 'trigger_kind' | 'repeat' | 'interval_minutes' | 'time_of_day'>): string {
  if (job.trigger_kind === 'pr_opened') return 'When a pull request opens';
  if (job.trigger_kind === 'pr_check_failed') return 'When checks fail on a pull request';
  if (job.trigger_kind === 'pr_review_requested') return 'When someone asks for your review';
  if (job.repeat === 'daily') return `Every day at ${job.time_of_day ?? '09:00'}`;
  if (job.repeat === 'weekdays') return `Weekdays at ${job.time_of_day ?? '09:00'}`;
  return `Every ${minutesText(job.interval_minutes)}`;
}

/** When a form's schedule would first run if saved now (the desktop counts from the moment it saves). */
export function previewNextRun(state: FormState, now: Date): Date | null {
  if (state.when === 'every') {
    const minutes = intervalMinutes(state);
    return minutes === null || minutes < MIN_MINUTES || minutes > MAX_MINUTES ? null : new Date(now.getTime() + minutes * 60_000);
  }
  if (state.when !== 'daily' && state.when !== 'weekdays') return null;
  const match = TIME.exec(state.time.trim());
  if (!match) return null;
  for (let day = 0; day < 9; day += 1) {
    const at = new Date(now.getFullYear(), now.getMonth(), now.getDate() + day, Number(match[1]), Number(match[2]), 0, 0);
    const weekend = at.getDay() === 0 || at.getDay() === 6;
    if (at > now && !(state.when === 'weekdays' && weekend)) return at;
  }
  return null;
}

/** "Today 21:41", "Tomorrow 09:00" or "Mon 7 Dec 09:00", on this computer's clock. */
export function formatWhen(date: Date, now: Date): string {
  const time = `${pad(date.getHours())}:${pad(date.getMinutes())}`;
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diff = Math.round((day(date) - day(now)) / 86_400_000);
  if (diff === 0) return `Today ${time}`;
  if (diff === 1) return `Tomorrow ${time}`;
  if (diff === -1) return `Yesterday ${time}`;
  const weekday = date.toLocaleDateString('en-GB', { weekday: 'short' });
  const month = date.toLocaleDateString('en-GB', { month: 'short' });
  return `${weekday} ${date.getDate()} ${month} ${time}`;
}

/** Why a due run did not start, in one sentence. */
export function skipText(skip: Job['last_skip'], now: Date): string {
  if (!skip) return '';
  const at = formatWhen(new Date(skip.at), now);
  if (skip.reason === 'still_running') return `Skipped ${at}: the previous run was still going.`;
  if (skip.reason === 'missed') return `Skipped ${at}: Noyce was not running then, and this task skips missed times.`;
  return `Could not start ${at}: ${skip.detail || 'the desktop did not say why.'}`;
}

export type RunView = { label: 'Needs you' | 'Starting' | 'Running' | 'Finished' | 'Failed' | 'Stopping' | 'Stopped'; tone: 'needs' | 'active' | 'done' | 'failed' | 'stopped'; detail: string };

const ACTIVE = ['awaiting_approval', 'queued', 'launching', 'waiting_for_agent', 'delivering', 'running', 'stopping'];
export const runActive = (run: Pick<Run, 'status'>) => ACTIVE.includes(run.status);

/** A run's state in plain words, with what to do next when it needs the owner or failed. */
export function runView(run: Run): RunView {
  const bot = run.source === 'bot';
  if (run.status === 'awaiting_approval') {
    return { label: 'Needs you', tone: 'needs', detail: bot ? 'Someone asked for this. Approve it to start, or decline.' : 'This task asks before each run. Approve it to start, or decline.' };
  }
  if (run.needs_you && runActive(run)) return { label: 'Needs you', tone: 'needs', detail: run.needs_you };
  switch (run.status) {
    case 'queued': case 'launching': case 'waiting_for_agent': case 'delivering':
      return { label: 'Starting', tone: 'active', detail: run.in_folder ? 'Starting the agent.' : 'Starting the agent in its own worktree.' };
    case 'running': return { label: 'Running', tone: 'active', detail: 'The agent is working. Open the chat to watch.' };
    case 'stopping': return { label: 'Stopping', tone: 'active', detail: run.error || 'Waiting for the agent to stop.' };
    // Only bot replies and the summary an agent wrote on an SSH machine fill `output`.
    case 'completed': return { label: 'Finished', tone: 'done', detail: run.output || (run.in_folder ? 'The agent worked in the folder itself. Open the chat to see what it did.' : run.source === 'job' ? 'Review the changes, then merge or discard them.' : 'Open the chat to see what it did.') };
    case 'stopped': return { label: 'Stopped', tone: 'stopped', detail: run.error || 'Stopped before it finished.' };
    default: return { label: 'Failed', tone: 'failed', detail: run.error || 'The run stopped without saying why. Open the chat to see the last output.' };
  }
}

/** What started a run, in plain words. */
export function startedBy(run: Pick<Run, 'source' | 'event_key'>): string {
  if (run.source === 'bot') return 'Bot request';
  if (run.source === 'jake') return 'Jake';
  if (run.source === 'jake-guest') return 'Jake, on another computer';
  const key = run.event_key;
  if (key.startsWith('now:')) return 'You chose Run now';
  if (key.startsWith('missed:')) return 'Missed while Noyce was closed, run once on return';
  if (key.startsWith('interval:')) return 'On schedule';
  if (key.startsWith('pr_opened:')) return 'A pull request opened';
  if (key.startsWith('ci_failed:')) return 'Checks failed on a pull request';
  if (key.startsWith('review_requested:')) return 'Your review was requested';
  return 'Task';
}

/** Runs that need the owner first, then newest first. */
export function sortRuns(runs: Run[]): Run[] {
  const needs = (run: Run) => runView(run).tone === 'needs';
  return runs.slice().sort((a, b) => Number(needs(b)) - Number(needs(a)) || b.created_at.localeCompare(a.created_at));
}

/** The last finished run of each task, for the task list. */
export function lastRunByTask(runs: Run[]): Map<string, Run> {
  const latest = new Map<string, Run>();
  for (const run of runs) {
    if (run.source !== 'job') continue;
    const seen = latest.get(run.source_id);
    if (!seen || run.created_at > seen.created_at) latest.set(run.source_id, run);
  }
  return latest;
}

const TRUST_NAMES: Record<Exclude<Trust, 'skip_all'>, string> = { ask: 'Ask', edits: 'Trust edits', full: 'Trust fully' };

/** Reads the desktop's trust level; anything else is not known. */
export function readTrust(value: unknown): Trust | null {
  return value === 'ask' || value === 'edits' || value === 'full' || value === 'skip_all' ? value : null;
}

/**
 * The line under "What it may do without asking": the project's trust setting and what it means
 * for a run nobody is watching. `trust` is null when it is not known yet.
 */
export function trustLine(trust: Trust | null, agent = ''): { text: string; warn: boolean } {
  if (agent && usesAgentDefaults(agent)) {
    return { text: 'Uses this agent’s own permission defaults. Noyce has no scoped permission options for it and never passes a bypass flag.', warn: false };
  }
  if (trust === null) return { text: 'Runs with this project’s trust. If the project is set to Ask, a run stops at the first permission question and waits for you.', warn: false };
  if (trust === 'ask') return { text: 'Runs with this project’s trust: Ask. A run will stop at the first permission question and wait for you. Choose Trust edits so it can finish on its own.', warn: true };
  if (trust === 'skip_all') return { text: 'This project is set to Skip all permissions, which does not apply to scheduled tasks. A run may edit files in its own folder and run commands, but not edit files elsewhere on this computer.', warn: true };
  return { text: `Runs with this project’s trust: ${TRUST_NAMES[trust]}.`, warn: false };
}
