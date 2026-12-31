// Lead chat workers: types and the pure wording/decision helpers the Workers view uses.
import { chatMatches } from '../data/snapshot-chats';
import { money } from './format';
export type WorkerState = 'starting' | 'running' | 'stalled' | 'finished' | 'failed' | 'stopped' | 'pausing' | 'paused';
export type StepState = 'pending' | 'running' | 'passed' | 'failed' | 'skipped';
export type StepName = 'checks' | 'pr' | 'merge';

export interface WorkerStep { name: StepName; state: StepState; detail: string }

export interface Worker {
  id: string;
  lead_id: string;
  agent: string;
  model?: string | null;
  agent_name: string;
  provider: string;
  task: string;
  session_id: string;
  state: WorkerState;
  started_at: string;
  finished_at?: string | null;
  last_output_at: string;
  last_line: string;
  limit_used_pct?: number | null;
  report?: string | null;
  error?: string | null;
  steps: WorkerStep[];
  pr_url?: string | null;
  pr_number?: number | null;
  retried_as?: string | null;
  archived?: boolean;
  worktree_path: string;
  branch: string;
  base_branch: string;
  needs_user?: boolean;
  needs_user_kind?: string | null;
  needs_user_reason?: string | null;
  last_message?: LastMessage | null;
  pause?: Pause | null;
}

/** Set while a worker is pausing or paused; `note` says what became of it, or why it could not go on. */
export interface Pause { note?: string | null }

/** Where the last message from the main chat to a worker is. */
export interface LastMessage { state: 'queued' | 'delivered' | 'read' | 'failed'; at: number }

/** What became of one message to one worker, as the daemon answers. */
export interface MessageReceipt { worker_id: string; delivery: 'delivered' | 'queued' | 'failed'; message: string }

export interface AgentChoice {
  id: string;
  name: string;
  installed: boolean;
  provider: string;
  used_pct: number | null;
  stop_pct: number;
  blocked: boolean;
}

export interface Alternative { agent: string; used_pct: number; stop_pct: number }
export interface Refusal { message: string; alternatives: Alternative[] }

export interface WorkerSettings {
  stop_pct: Record<string, number>;
  default_stop_pct: number;
  stall_minutes: number;
  checks_command: string;
  auto_merge_leads: string[];
}

export const STEP_TITLES: Record<StepName, string> = {
  checks: 'Project checks',
  pr: 'Pull request',
  merge: 'Merge',
};

export function isActive(state: WorkerState): boolean {
  return state === 'starting' || state === 'running' || state === 'stalled' || state === 'pausing';
}

export function stateBadge(state: WorkerState): { label: string; tone: 'ok' | 'warn' | 'danger' | 'neutral' } {
  switch (state) {
    case 'running': return { label: 'Running', tone: 'ok' };
    case 'finished': return { label: 'Finished', tone: 'ok' };
    case 'stalled': return { label: 'Stalled', tone: 'warn' };
    case 'failed': return { label: 'Failed', tone: 'danger' };
    case 'stopped': return { label: 'Stopped', tone: 'neutral' };
    case 'pausing': return { label: 'Pausing', tone: 'neutral' };
    case 'paused': return { label: 'Paused', tone: 'neutral' };
    default: return { label: 'Starting', tone: 'neutral' };
  }
}

export function stepBadge(state: StepState): { label: string; tone: 'ok' | 'warn' | 'danger' | 'neutral' } {
  switch (state) {
    case 'passed': return { label: 'Done', tone: 'ok' };
    case 'failed': return { label: 'Failed', tone: 'danger' };
    case 'running': return { label: 'Running', tone: 'warn' };
    case 'skipped': return { label: 'Skipped', tone: 'neutral' };
    default: return { label: 'Waiting', tone: 'neutral' };
  }
}

/** "45s", "3m 12s", "1h 5m" between the start and the finish (or now, for a live worker). */
export function elapsedLabel(worker: Pick<Worker, 'started_at' | 'finished_at' | 'state'>, now: number): string {
  const start = Date.parse(worker.started_at);
  if (Number.isNaN(start)) return '-';
  const end = worker.finished_at ? Date.parse(worker.finished_at) : now;
  const secs = Math.max(0, Math.round(((Number.isNaN(end) ? now : end) - start) / 1000));
  if (secs < 60) return `${secs}s`;
  if (secs < 3600) return `${Math.floor(secs / 60)}m ${secs % 60}s`;
  return `${Math.floor(secs / 3600)}h ${Math.floor((secs % 3600) / 60)}m`;
}

export function limitLabel(used: number | null | undefined, stop?: number | null): string {
  if (used == null) return 'No limit reading';
  const base = `${Math.round(used)}% used`;
  return stop == null ? base : `${base}, stops at ${Math.round(stop)}%`;
}

/** The label of an agent in the picker, saying up front when it is past its stop threshold. */
export function agentOptionLabel(agent: AgentChoice): string {
  if (!agent.installed) return `${agent.name} (not installed)`;
  if (agent.used_pct == null) return agent.name;
  if (agent.blocked) return `${agent.name} (${Math.round(agent.used_pct)}% used, over its ${Math.round(agent.stop_pct)}% stop)`;
  return `${agent.name} (${Math.round(agent.used_pct)}% used)`;
}

/**
 * What to know before handing a task to `agent`, or '' when nothing. A custom CLI agent cannot
 * say when its turn ends, so Noyce sees it finish only by its report file or by it exiting.
 */
export function finishNote(agent: AgentChoice, single: boolean): string {
  if (!agent.id.startsWith('generic-cli:')) return '';
  return `${agent.name} is a custom CLI agent, so Noyce can tell it finished only when it writes its report to .noyce/worker/REPORT.md or exits. ${single
    ? 'If it does neither, the worker shows as stalled and you can check its chat.'
    : 'If it does neither, the plan keeps waiting for it.'}`;
}

export type WorkerAction = { kind: 'stop' | 'retry' | 'discard' | 'chat' | 'step'; step?: StepName; label: string };

/** The buttons a worker offers right now, in order. */
export function actionsFor(worker: Worker): WorkerAction[] {
  const actions: WorkerAction[] = [{ kind: 'chat', label: 'Open chat' }];
  if (isActive(worker.state) || worker.state === 'paused') actions.push({ kind: 'stop', label: 'Stop' });
  if (!worker.retried_as && (worker.state === 'failed' || worker.state === 'stopped' || worker.state === 'stalled')) {
    actions.push({ kind: 'retry', label: 'Retry' });
  }
  if (worker.state === 'finished') actions.push(...stepActions(worker.steps));
  return actions;
}

/** The steps a finished worker of either kind can take right now. */
export function stepActions(steps: WorkerStep[]): WorkerAction[] {
  const actions: WorkerAction[] = [];
  const [checks, pr, merge] = ['checks', 'pr', 'merge'].map((n) => steps.find((s) => s.name === n)?.state ?? 'pending');
  if (merge !== 'passed' && (checks === 'failed' || checks === 'skipped' || checks === 'passed')) {
    actions.push({ kind: 'step', step: 'checks', label: 'Run checks' });
  }
  if ((checks === 'passed' || checks === 'skipped') && (pr === 'pending' || pr === 'failed')) {
    actions.push({ kind: 'step', step: 'pr', label: 'Open PR' });
  }
  if (pr === 'passed' && (merge === 'pending' || merge === 'failed' || merge === 'skipped')) {
    actions.push({ kind: 'step', step: 'merge', label: 'Merge' });
  }
  return actions;
}

/** One heavy command in this computer's queue; `command` is left out when it belongs to another chat. */
export interface Turn { id: string; state: 'running' | 'waiting'; command?: string | null; worker?: string | null; seconds: number }

/** "cargo test (Fix login), 3 min" */
export function turnText(turn: Turn): string {
  const minutes = Math.floor(turn.seconds / 60);
  return `${turn.command || 'A command of another chat'}${turn.worker ? ` (${turn.worker})` : ''}, ${minutes ? `${minutes} min` : 'less than a minute'}`;
}

/* ---------- Plans: several workers of one job, started in order (orchestration) ---------- */

export type PlanWorkerStatus = 'pending' | 'starting' | 'running' | 'completed' | 'failed' | 'cancelled' | 'skipped' | 'pausing' | 'paused';

export interface PlanWorker {
  id: string;
  label: string;
  agent: string;
  model?: string | null;
  prompt: string;
  depends_on: string[];
  worktree_branch?: string | null;
  session_id?: string | null;
  status: PlanWorkerStatus;
  dispatched: boolean;
  output_summary?: string | null;
  provenance?: string | null;
  error?: string | null;
  /** How many times Retry started it again. */
  attempt?: number;
  needs_user?: boolean;
  needs_user_kind?: string | null;
  needs_user_reason?: string | null;
  last_message?: LastMessage | null;
  pause?: Pause | null;
  /** Checks, pull request and merge once it is done. */
  steps?: WorkerStep[];
  pr_url?: string | null;
  pr_number?: number | null;
}

/** What the workers of a plan used, as the daemon added it up. `usd` is null when no cost is known. */
export interface PlanSpend {
  usd: number | null;
  trust: 'exact' | 'estimated' | 'api' | 'unknown';
  /** Workers whose cost is not, or not wholly, reported. */
  unreported: number;
  level: 'unset' | 'below' | 'near' | 'reached';
}

export type PlanState = 'draft' | 'running' | 'paused_quota' | 'cancelled' | 'completed' | 'partial_failed';

export interface Plan {
  id: string;
  title: string;
  repo_path: string;
  /** The chat the plan was started from; older plans have none. */
  lead_id?: string | null;
  max_concurrency: number;
  budget_usd?: number | null;
  spend?: PlanSpend;
  state: PlanState;
  archived?: boolean;
  /** Paused as a whole: no waiting worker starts. */
  hold?: boolean;
  workers: PlanWorker[];
  needs_user_count?: number;
}

export interface WorkerAlert {
  key: string;
  sessionId: string;
  label: string;
  reason: string;
  kind: string;
}

export interface CleanupItem {
  worker_id: string;
  label: string;
  branch: string;
  dirty: boolean;
  unmerged_commits: number;
  worktree_exists: boolean;
}

export interface CleanupSummary {
  worktrees_removed: number;
  branches_deleted: number;
  chats_archived: number;
  kept_dirty: number;
  kept_unmerged: number;
  needs_confirm: boolean;
  items: CleanupItem[];
  warnings: string[];
}

/** True when a plan is finished or cancelled and can be cleaned up out of the active list. */
export function canCleanUpPlan(plan: Pick<Plan, 'state' | 'archived'>): boolean {
  return !plan.archived && (plan.state === 'completed' || plan.state === 'partial_failed' || plan.state === 'cancelled');
}

/** True when a chat row belongs to a one-task worker or orchestration plan worker. */
export function isWorkerChat(chat: { isWorker?: boolean }): boolean {
  return Boolean(chat.isWorker);
}

/** Decides whether a chat row belongs in the top-level sidebar list under the active toggles. */
export function shouldShowInSidebar(
  chat: { archived?: boolean; isWorker?: boolean },
  opts: { archivedChats: boolean; showWorkers: boolean },
): boolean {
  if (Boolean(chat.archived) !== opts.archivedChats) return false;
  if (!opts.showWorkers && isWorkerChat(chat)) return false;
  return true;
}

/** Short label to show for a worker chat, preferring its own worker label over a truncated title. */
export function workerChatTitle(chat: { title: string; workerLabel?: string }): string {
  return chat.workerLabel?.trim() || chat.title;
}

export const PLAN_STATE: Record<PlanState, string> = {
  draft: 'Not started',
  running: 'Running',
  paused_quota: 'Paused: limit reached',
  cancelled: 'Cancelled',
  completed: 'Done',
  partial_failed: 'Some workers failed',
};

const dollars = (usd: number) => money(usd, 'exact');

/** "~$1.20 of $5.00": what a plan used, and what of it is not known. '' when there is nothing to say. */
export function planSpendText(plan: Pick<Plan, 'budget_usd' | 'spend'>): string {
  const { spend, budget_usd: limit } = plan;
  const of = limit == null ? '' : ` of ${dollars(limit)}`;
  const missing = spend?.unreported ?? 0;
  if (spend?.usd == null) {
    if (!missing) return limit == null ? '' : `Spending limit ${dollars(limit)}`;
    return `Cost not reported${limit == null ? '' : `, limit ${dollars(limit)}`}`;
  }
  const used = `${money(spend.usd, spend.trust)}${of}`;
  if (!missing) return `Used ${used}`;
  return `Used at least ${used}. The cost of ${missing === 1 ? '1 worker' : `${missing} workers`} is not fully reported`;
}

export function planNearLimit(plan: Pick<Plan, 'spend'>): boolean {
  return plan.spend?.level === 'near' || plan.spend?.level === 'reached';
}

/** The typed limit: dollars, null for none, undefined when it is no amount. */
export function parseLimit(text: string): number | null | undefined {
  if (!text.trim()) return null;
  const usd = Number(text.trim().replace(/^\$/, '').replace(',', '.'));
  return Number.isFinite(usd) && usd >= 0.01 ? usd : undefined;
}

/** The last message to a worker in plain words, or '' when it got none. */
export function lastMessageLabel(last: LastMessage | null | undefined): string {
  switch (last?.state) {
    case 'queued': return 'Your last message waits until the worker is free.';
    case 'delivered': return 'Your last message was delivered.';
    case 'read': return 'The worker has read your last message.';
    case 'failed': return 'Your last message may not have arrived. Open the worker\'s chat to check.';
    default: return '';
  }
}

/** What to say after a message went to one worker or to several. */
export function receiptsText(receipts: MessageReceipt[]): { ok: boolean; text: string } {
  const failed = receipts.filter((r) => r.delivery === 'failed');
  if (receipts.length === 1) return { ok: failed.length === 0, text: receipts[0].message };
  const queued = receipts.filter((r) => r.delivery === 'queued').length;
  const parts = [`${receipts.length - queued - failed.length} of ${receipts.length} workers have your message`];
  if (queued) parts.push(`${queued} get it when they are free`);
  if (failed.length) parts.push(`${failed.length} did not get it`);
  return { ok: failed.length === 0, text: `${parts.join(', ')}.` };
}

/** True when a one-task worker takes a message: it works, or it starts again with it. */
export function canMessageWorker(worker: Worker): boolean {
  const merge = worker.steps.find((s) => s.name === 'merge')?.state;
  return !worker.archived && !worker.retried_as && !['stopped', 'pausing', 'paused'].includes(worker.state) && merge !== 'passed' && merge !== 'running';
}

/** True when a plan still belongs to a chat that can write to, stop and add workers. */
export function canSteerPlan(plan: Plan): boolean {
  return Boolean(plan.lead_id) && !plan.archived && plan.state !== 'cancelled';
}

export function canMessagePlanWorker(plan: Plan, worker: PlanWorker): boolean {
  return canSteerPlan(plan) && Boolean(worker.session_id) && ['running', 'completed', 'failed'].includes(worker.status);
}

export function canStopPlanWorker(plan: Plan, worker: PlanWorker): boolean {
  return canSteerPlan(plan) && plan.state !== 'draft' && ['running', 'starting', 'pending', 'pausing', 'paused'].includes(worker.status);
}

/** What Pause and Resume can do for a worker, or for several together. */
export interface PauseChoice { pause: boolean; now: boolean; resume: boolean }

/** From the states of the workers in question (both kinds), and whether their plan is held. */
export function pauseChoice(states: string[], held = false): PauseChoice {
  const running = states.some((s) => s === 'starting' || s === 'running' || s === 'stalled');
  const pausing = states.includes('pausing');
  return { pause: running, now: !running && pausing, resume: states.includes('paused') || (held && !running && !pausing) };
}

/** What the daemon answers for one worker that was to pause or go on. */
export interface PauseReply { worker_id: string; state: string; message: string }

/** What to say after Pause or Resume, for one worker or several. */
export function pauseText(kind: 'pause' | 'resume', replies: PauseReply[], now = false): { ok: boolean; text: string } {
  // One that is still being started counts as on its way.
  const ok = (r: PauseReply) => kind === 'pause' || r.state === 'running' || r.message.startsWith('It is being started');
  if (!replies.length) return { ok: true, text: kind === 'pause' ? 'Paused. No waiting worker starts.' : 'Waiting workers start again.' };
  if (replies.length === 1) return { ok: ok(replies[0]), text: replies[0].message };
  if (kind === 'pause') return { ok: true, text: now ? `${replies.length} workers are stopped in a moment. Their folders stay.` : `${replies.length} workers end their step, save their work and close.` };
  const stuck = replies.filter((r) => !ok(r));
  const going = `${replies.length - stuck.length} of ${replies.length} workers go on.`;
  return { ok: !stuck.length, text: stuck.length ? `${going} ${stuck[0].message}` : going };
}

/** The badge of a plan: a running plan whose workers are all paused says so. */
export function planBadge(plan: Plan): string {
  const paused = plan.hold || plan.workers.some((w) => w.status === 'paused');
  const working = plan.workers.some((w) => ['starting', 'running', 'pausing'].includes(w.status));
  return plan.state === 'running' && paused && !working ? 'Paused' : PLAN_STATE[plan.state];
}

const PLAN_WORKER_STATE: Record<PlanWorkerStatus, string> = {
  pending: 'Not started',
  starting: 'Starting',
  running: 'Working',
  completed: 'Done',
  failed: 'Failed',
  cancelled: 'Cancelled',
  skipped: 'Skipped: an earlier worker did not finish',
  pausing: 'Pausing: ending its step',
  paused: 'Paused',
};

/** Only running plans start expanded; completed, cancelled, draft and paused plans start collapsed. */
export function planDefaultExpanded(state: PlanState): boolean {
  return state === 'running';
}

/** "2 of 3 workers done · 1 failed", counting only what really happened. */
export function planProgress(plan: Plan): string {
  const total = plan.workers.length;
  const done = plan.workers.filter((w) => w.status === 'completed').length;
  const failed = plan.workers.filter((w) => w.status === 'failed').length;
  const skipped = plan.workers.filter((w) => w.status === 'skipped').length;
  const parts = [`${done} of ${total} ${total === 1 ? 'worker' : 'workers'} done`];
  if (failed) parts.push(`${failed} failed`);
  const stopped = plan.state === 'cancelled' ? 0 : plan.workers.filter((w) => w.status === 'cancelled').length;
  if (stopped) parts.push(`${stopped} stopped`);
  const paused = plan.workers.filter((w) => w.status === 'paused').length;
  if (paused) parts.push(`${paused} paused`);
  if (skipped) parts.push(`${skipped} skipped`);
  return parts.join(' · ');
}

/** What one worker of a plan is doing, in plain words: a waiting worker says what it waits for. */
export function planWorkerState(plan: Plan, worker: PlanWorker): string {
  if (worker.status === 'pending') {
    if (plan.state === 'draft') return 'Not started';
    if (plan.state === 'cancelled') return 'Cancelled';
    if (plan.hold) return 'Waiting: the plan is paused';
    const waitingOnOthers = (worker.depends_on ?? []).some((dep) => plan.workers.find((o) => o.id === dep)?.status !== 'completed');
    return waitingOnOthers ? 'Waiting for earlier workers' : 'Waiting for an open slot';
  }
  if (worker.status === 'running' && worker.needs_user) {
    return worker.needs_user_reason || 'Needs you';
  }
  if (worker.status === 'cancelled' && plan.state !== 'cancelled') return 'Stopped';
  return PLAN_WORKER_STATE[worker.status];
}

/** When a plan worker starts, in the words of the plan form: "Right away" or "After Worker 1". */
export function planWorkerStart(plan: Plan, worker: PlanWorker): string {
  const deps = (worker.depends_on ?? []).map((dep) => plan.workers.find((o) => o.id === dep)?.label ?? dep);
  return deps.length ? `After ${deps.join(' and ')}` : 'Right away';
}

const folderKey = (path: string) => path.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();

/**
 * Plans that belong to this chat: the ones it started. Older plans with no recorded chat fall back
 * to the chat's project folder, so another chat in the same folder never shows a plan that
 * another chat started. With no folder known, those older plans all show.
 */
export function plansForChat(plans: Plan[], chat: { id: string; hostedId?: string; aliasIds?: string[] }, folder: string | undefined): Plan[] {
  const key = folder ? folderKey(folder) : null;
  return plans.filter((plan) => (plan.lead_id ? chatMatches(chat, plan.lead_id) : key === null || folderKey(plan.repo_path) === key));
}

/** True when a one-task worker needs the user's attention right now. */
export function workerNeedsUser(worker: Pick<Worker, 'state' | 'needs_user'>): boolean {
  return Boolean(isActive(worker.state) && (worker.needs_user || worker.state === 'stalled'));
}

/** Count of running workers in a plan that currently need user attention. */
export function planNeedsUserCount(plan: Plan): number {
  if (typeof plan.needs_user_count === 'number') return plan.needs_user_count;
  return plan.workers.filter((w) => w.status === 'running' && w.needs_user).length;
}

/** Total count of one-task and plan workers that need user attention. */
export function workersNeedsUserCount(workers: Worker[], plans: Plan[]): number {
  const singleCount = workers.filter((w) => workerNeedsUser(w)).length;
  const planCount = plans
    .filter((plan) => plan.state !== 'cancelled')
    .reduce((sum, plan) => sum + planNeedsUserCount(plan), 0);
  return singleCount + planCount;
}

/**
 * Pure transition detector for worker attention alerts. Emits an alert only when a worker enters
 * `needs_user` or `stalled` or changes its attention kind, so polling never spams duplicates.
 */
export function workerAttentionTransitions(
  prev: Map<string, string>,
  workers: Worker[],
  plans: Plan[],
): { next: Map<string, string>; alerts: WorkerAlert[] } {
  const next = new Map<string, string>();
  const alerts: WorkerAlert[] = [];
  for (const w of workers) {
    if (!workerNeedsUser(w)) continue;
    const kind = w.needs_user_kind || (w.state === 'stalled' ? 'stalled' : 'attention');
    const key = `worker:${w.id}`;
    next.set(key, kind);
    if (prev.get(key) !== kind && w.session_id) {
      alerts.push({
        key: `${key}:${kind}`,
        sessionId: w.session_id,
        label: w.agent_name || w.agent,
        reason: w.needs_user_reason || (w.state === 'stalled' ? 'Stalled with no recent output' : 'Needs attention'),
        kind,
      });
    }
  }
  for (const plan of plans) {
    if (plan.state === 'cancelled') continue;
    for (const w of plan.workers) {
      if (w.status !== 'running' || !w.needs_user) continue;
      const kind = w.needs_user_kind || 'attention';
      const key = `plan:${plan.id}:${w.id}`;
      next.set(key, kind);
      if (prev.get(key) !== kind && w.session_id) {
        alerts.push({
          key: `${key}:${kind}`,
          sessionId: w.session_id,
          label: w.label || w.agent,
          reason: w.needs_user_reason || 'Needs attention',
          kind,
        });
      }
    }
  }
  return { next, alerts };
}

/**
 * The Workers row's status on the right of the Overview, over one-task workers and plans together:
 * "Needs you 1" / "Running 2 · Needs you 1" when any need input, else "Running 2", else "3 of 5 done", else "None yet".
 */
export function workersRowStatus(workers: Worker[], plans: Plan[]): string {
  const activeWorkers = workers.filter((w) => !w.archived);
  const planWorkers = plans.filter((plan) => plan.state !== 'cancelled' && !plan.archived).flatMap((plan) => plan.workers);
  const running = activeWorkers.filter((w) => isActive(w.state)).length + planWorkers.filter((w) => ['starting', 'running', 'pausing'].includes(w.status)).length;
  const needsYou = workersNeedsUserCount(activeWorkers, plans.filter((p) => !p.archived));
  if (running && needsYou) return `Running ${running} · Needs you ${needsYou}`;
  if (needsYou) return `Needs you ${needsYou}`;
  if (running) return `Running ${running}`;
  const paused = activeWorkers.filter((w) => w.state === 'paused').length + planWorkers.filter((w) => w.status === 'paused').length;
  if (paused) return `Paused ${paused}`;
  const total = activeWorkers.length + planWorkers.length;
  if (!total) return 'None yet';
  const done = activeWorkers.filter((w) => w.state === 'finished').length + planWorkers.filter((w) => w.status === 'completed').length;
  return `${done} of ${total} done`;
}

/** Whole-number minutes the user typed, or null when it is not a usable value. */
export function parseBounded(text: string, min: number, max: number): number | null {
  if (!text.trim()) return null;
  const value = Number(text);
  return Number.isFinite(value) && value >= min && value <= max ? value : null;
}
