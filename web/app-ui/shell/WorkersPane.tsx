// Workers: other agents doing parts of a job, each in its own worktree. One Overview row, one pane.
// Two kinds live here as one list. A one-task worker (workers_*) is started from this chat and,
// when it finishes, Noyce runs the project checks, opens a pull request and can merge it. A plan
// (orchestration_*) splits a job into several workers that start in order, a few at a time.
import { MetaState } from '../ui/MetaState';
import { EmptyState } from '../ui/Primitives';
import { ReplyMarkdown } from '../ui/ReplyMarkdown';
import { useCallback, useEffect, useId, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import type { Chat, Model, Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import { useKept } from '../data/kept';
import { Confirm } from '../ui/Confirm';
import { Icon } from '../ui/Icon';
import { Select, SelectOption } from '../ui/Select';
import { LoadError, SkRows } from '../ui/Skeleton';
import { useRefreshOnReturn, useTransientNotice } from '../ui/live';
import {
  parseLimit, stepActions, type Turn, pauseChoice, pauseText, planBadge, type PauseReply, actionsFor, agentOptionLabel, canCleanUpPlan, canMessagePlanWorker, canMessageWorker, canSteerPlan, canStopPlanWorker, elapsedLabel, finishNote,
  isActive, lastMessageLabel, limitLabel, planDefaultExpanded, planProgress, planWorkerStart, planWorkerState, plansForChat, receiptsText, stateBadge, workersRowStatus,
  type AgentChoice, type CleanupSummary, type MessageReceipt, type Plan, type PlanWorker, type Refusal, type Worker, type WorkerAction,
  planNeedsUserCount, workerAttentionTransitions, workerNeedsUser, workersNeedsUserCount, type WorkerAlert,
} from '../ui/workers';
import { reason } from '../ui/format';
import { WorkerSteps, PullRequestLink } from '../ui/WorkerSteps';
import { LimitField, PlanLimit } from '../ui/PlanLimit';
import { HeavyCommands } from '../ui/HeavyCommands';
import { conversationKey } from '../data/snapshot-chats';
import { Toast } from '../ui/Toast';

const FALLBACK_AGENTS: AgentChoice[] = [
  { id: 'claude-code', name: 'Claude Code', installed: true, provider: 'claude-code', used_pct: null, stop_pct: 100, blocked: false },
  { id: 'codex', name: 'Codex', installed: true, provider: 'codex', used_pct: null, stop_pct: 100, blocked: false },
  { id: 'antigravity', name: 'Antigravity', installed: true, provider: 'antigravity', used_pct: null, stop_pct: 100, blocked: false },
];
const MAX_TASKS = 8;
/** Fired after the pane starts, stops or changes a worker, so the Overview row reads the lists again at once. */
const CHANGED = 'noyce:workers-changed';
/** Fired when a worker transitions into needs_user or stalled, so the shell shows a clickable corner toast. */
export const WORKER_ALERT_EVENT = 'noyce:worker-alert';
const changed = () => window.dispatchEvent(new Event(CHANGED));
const emitWorkerAlert = (alert: WorkerAlert) => window.dispatchEvent(new CustomEvent<WorkerAlert>(WORKER_ALERT_EVENT, { detail: alert }));

export interface WorkersData {
  workers: Worker[] | null;
  plans: Plan[] | null;
  agents: AgentChoice[];
  /** Builds and long tests that take turns on this computer. */
  turns: Turn[];
  autoMerge: boolean;
  setAutoMerge: (on: boolean) => void;
  /** Why workers or plans could not be read; empty when both loaded. */
  failed: string;
  stale: boolean;
  reload: () => Promise<void>;
  setPlans: (update: (plans: Plan[]) => Plan[]) => void;
}

/** This chat's one-task workers and its folder's plans, read again every few seconds while any run. */
export function useWorkers(source: Source, chat: Chat): WorkersData {
  const conversation = conversationKey(chat);
  const [workers, setWorkers] = useKept<Worker[] | null>(source, `workers ${conversation}`, null);
  const [plans, setAllPlans] = useKept<Plan[] | null>(source, 'plans', null);
  const [agents, setAgents] = useState<AgentChoice[]>([]);
  const [turns, setTurns] = useState<Turn[]>([]);
  const [autoMerge, setAutoMerge] = useState(false);
  const [failed, setFailed] = useState('');
  const [stale, setStale] = useState(false);
  const loaded = useRef(false);
  const inFlight = useRef(false);
  const seenAttention = useRef<Map<string, string> | null>(null);
  const leadId = chat.id;
  const reload = useCallback(async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    try {
      const [w, p, t] = await Promise.allSettled([
        source.command({ type: 'workers_list', lead_id: leadId }, 'workers_list', 15000),
        source.command({ type: 'orchestration_list' }, 'orchestration_list', 10000),
        source.command({ type: 'turns_list', lead_id: leadId }, 'turns_list', 10000),
      ]);
      // Extra: a Noyce that knows no turns yet, or a missed read, shows none.
      setTurns(t.status === 'fulfilled' && Array.isArray(t.value.turns) ? (t.value.turns as Turn[]) : []);
      const problems: string[] = [];
      if (w.status === 'fulfilled') {
        setWorkers(Array.isArray(w.value.workers) ? (w.value.workers as Worker[]) : []);
        setAgents(Array.isArray(w.value.agents) ? (w.value.agents as AgentChoice[]) : []);
        setAutoMerge(Boolean(w.value.auto_merge));
      } else {
        problems.push(w.reason instanceof Error && w.reason.message ? w.reason.message : 'Noyce did not answer.');
        setWorkers((v) => v ?? []);
      }
      if (p.status === 'fulfilled') setAllPlans(Array.isArray(p.value.plans) ? (p.value.plans as Plan[]) : []);
      else {
        const why = p.reason instanceof Error && p.reason.message ? p.reason.message : 'Noyce did not answer.';
        if (!problems.includes(why)) problems.push(why);
        setAllPlans((v) => v ?? []);
      }
      // Once something loaded, a failed refresh keeps the last list and only says it may be old.
      setStale(loaded.current && problems.length > 0);
      if (!loaded.current || !problems.length) setFailed(problems.join(' '));
      if (!problems.length) loaded.current = true;
    } finally {
      inFlight.current = false;
    }
  }, [source, leadId, setWorkers, setAllPlans]);
  useEffect(() => { loaded.current = false; seenAttention.current = null; setFailed(''); }, [conversation]);
  useEffect(() => { void reload(); }, [reload]);
  const folderPlans = plans === null ? null : plansForChat(plans, chat, chat.workspace);
  useEffect(() => {
    if (workers === null || folderPlans === null) return;
    const prev = seenAttention.current;
    const { next, alerts } = workerAttentionTransitions(prev ?? new Map(), workers, folderPlans);
    seenAttention.current = next;
    if (prev !== null) {
      for (const alert of alerts) emitWorkerAlert(alert);
    }
  }, [workers, folderPlans]);
  const active = (workers ?? []).some((w) => isActive(w.state)) || (folderPlans ?? []).some((p) => p.state === 'running');
  useEffect(() => {
    // A read that failed (a busy link) is tried again soon, so a row never stays at "Not loaded".
    const timer = window.setInterval(() => void reload(), failed ? 4000 : active ? 3000 : 15000);
    return () => window.clearInterval(timer);
  }, [reload, active, failed]);
  useRefreshOnReturn(() => void reload());
  useEffect(() => {
    const again = () => void reload();
    window.addEventListener(CHANGED, again);
    return () => window.removeEventListener(CHANGED, again);
  }, [reload]);
  // Workers and plans started or stopped on another device show here at once.
  useDataChanged(source, ['workers', 'orchestration'], () => void reload());
  return {
    workers, plans: folderPlans, agents, turns, autoMerge, setAutoMerge, failed, stale, reload,
    setPlans: (update) => setAllPlans((list) => update(list ?? [])),
  };
}

/** The Overview's one Workers row: what is running or done, and an arrow to the Workers pane. */
export function WorkersRow({ source, chat, onOpen }: { source: Source; chat: Chat; onOpen: () => void }) {
  const { workers, plans, failed } = useWorkers(source, chat);
  const loading = workers === null || plans === null;
  const needsYou = loading ? 0 : workersNeedsUserCount(workers ?? [], plans ?? []);
  const status = loading ? '' : failed && !workers?.length && !plans?.length ? 'Not loaded' : workersRowStatus(workers ?? [], plans ?? []);
  return (
    <button type="button" className="ov-row" title={failed && status === 'Not loaded' ? `Could not read workers: ${failed} Open the pane to try again.` : 'Hand parts of a job to other agents'}
      aria-label={`Workers${status ? `: ${status}` : ''}. Opens in a pane.`} onClick={onOpen}>
      <Icon name="chats" /><span className="grow">Workers</span>
      {needsYou > 0 && <span className="wk-badge" data-tone="warn"><span className="dot waiting" aria-hidden="true" />Needs you{needsYou > 1 ? ` (${needsYou})` : ''}</span>}
      {needsYou === 0 && <MetaState text={status} empty={status === 'None yet'} />}
      <Icon name="forward" size={14} />
    </button>
  );
}

/** The Workers pane: one sentence on what workers are, New plan, then every worker with its status. */
export function WorkersPane({ source, chat, position, layoutControl, onClose, onOpenChat }: {
  source: Source;
  chat: Chat;
  position?: CSSProperties;
  layoutControl?: ReactNode;
  onClose: () => void;
  onOpenChat: (id: string) => void;
}) {
  const data = useWorkers(source, chat);
  const { workers, plans, agents, turns, autoMerge, failed, stale, reload } = data;
  const [composing, setComposing] = useState(false);
  const [models, setModels] = useState<Model[]>([]);
  const [busy, setBusy] = useState('');
  const [note, setNote] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;
  const [now, setNow] = useState(() => Date.now());
  const [cleanupPrompt, setCleanupPrompt] = useState<{ plan: Plan; summary: CleanupSummary } | null>(null);
  const [forceCleanup, setForceCleanup] = useState(false);
  const [discardPrompt, setDiscardPrompt] = useState<{ worker: Worker; message: string } | null>(null);
  useEffect(() => { source.models().then(setModels).catch(() => setModels([])); }, [source]);
  const anyActive = (workers ?? []).some((w) => isActive(w.state));
  useEffect(() => {
    if (!anyActive) return undefined;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [anyActive]);

  const report = (ok: boolean, text: string) => { setNote(ok ? '' : text); say(ok ? text : ''); changed(); };

  /** Sends words to one worker, or to every running worker of a plan. Resolves true once Noyce has them. */
  const message = (target: { plan_id?: string; worker_id?: string }, text: string): Promise<boolean> =>
    source.command({ type: 'workers_message', lead_id: chat.id, ...target, text }, 'workers_message', 20000)
      .then((reply) => {
        const { ok, text: said } = receiptsText((reply.messages as MessageReceipt[]) ?? []);
        report(ok, said);
        return ok;
      })
      .catch((e: Error) => { report(false, `The message was not sent: ${e.message}`); return false; });

  /** Pauses workers or lets them go on: one, those of a plan, or all of this chat. */
  const control: Control = (kind, target, name, now) => {
    setBusy(controlKey(kind, target));
    const type = `workers_${kind}`;
    void source.command({ type, lead_id: chat.id, ...target, ...(now ? { now } : {}) }, type, 60000)
      .then((reply) => {
        const { ok, text } = pauseText(kind, (reply.workers as PauseReply[]) ?? [], now);
        report(ok, name ? `${name}: ${text}` : text);
        void reload();
      })
      .catch((e: Error) => report(false, `${name || 'The workers'} ${kind === 'pause' ? 'did not pause' : 'did not go on'}: ${e.message}`))
      .finally(() => setBusy(''));
  };

  const stopPlanWorker = (plan: Plan, worker: PlanWorker) => {
    setBusy(`${plan.id}:stop:${worker.id}`);
    void source.command({ type: 'workers_stop', lead_id: chat.id, plan_id: plan.id, worker_id: worker.id }, 'workers_stop', 60000)
      .then((reply) => {
        const updated = reply.plan as Plan | undefined;
        if (updated) data.setPlans((list) => list.map((p) => (p.id === updated.id ? updated : p)));
        report(true, `${worker.label} was stopped. Its worktree stays, and the plan goes on.`);
      })
      .catch((e: Error) => report(false, `${worker.label} was not stopped: ${e.message}`))
      .finally(() => setBusy(''));
  };

  const addWorker = (plan: Plan, spec: NewWorker): Promise<string> =>
    source.command({ type: 'orchestration_add', lead_id: chat.id, plan_id: plan.id, workers: [spec] }, 'orchestration_ack', 60000)
      .then((reply) => {
        const updated = reply.plan as Plan | undefined;
        if (updated) data.setPlans((list) => list.map((p) => (p.id === updated.id ? updated : p)));
        if (typeof reply.paused_reason === 'string') report(false, reply.paused_reason);
        else report(true, `A worker was added to ${plan.title}.`);
        return '';
      })
      .catch((e: Error) => `The worker was not added: ${e.message}`);

  const actOnWorker = (worker: Worker, action: WorkerAction) => {
    const key = `${worker.id}:${action.kind}${action.step ?? ''}`;
    setBusy(key);
    if (action.kind === 'discard') {
      void discardWorker(worker, false).finally(() => setBusy(''));
      return;
    }
    const request: Record<string, unknown> =
      action.kind === 'stop' ? { type: 'workers_stop', id: worker.id }
        : action.kind === 'retry' ? { type: 'workers_retry', id: worker.id }
          : { type: 'workers_step', id: worker.id, step: action.step };
    void source.command(request, request.type as string, 60000)
      .then((r) => {
        if (r.ok === false && r.refused) { report(false, (r.refused as Refusal).message); return; }
        report(true, action.kind === 'stop' ? 'Worker stopped.' : action.kind === 'retry' ? 'Started a fresh worker on the same task.' : `${action.label} started.`);
      })
      .catch((e: Error) => report(false, `${action.label} did not work: ${e.message}`))
      .finally(() => setBusy(''));
  };

  const stepPlanWorker = (plan: Plan, worker: PlanWorker, action: WorkerAction) => {
    setBusy(`${plan.id}:${worker.id}:step${action.step}`);
    void source.command({ type: 'workers_step', plan_id: plan.id, worker_id: worker.id, step: action.step }, 'workers_step', 60000)
      .then(() => { report(true, `${worker.label}: ${action.label} started.`); void reload(); })
      .catch((e: Error) => report(false, `${worker.label}: ${action.label} did not work: ${e.message}`))
      .finally(() => setBusy(''));
  };

  /** Saves another limit; a plan that was paused at the old one goes on. */
  const changeLimit = (plan: Plan, usd: number | null): Promise<string> =>
    source.command({ type: 'orchestration_budget', plan_id: plan.id, budget_usd: usd }, 'orchestration_ack', 15000)
      .then(() => {
        if (plan.state === 'paused_quota') actOnPlan(plan, 'run');
        else report(true, usd === null ? `${plan.title} has no spending limit now.` : `The spending limit of ${plan.title} is $${usd.toFixed(2)} now.`);
        void reload();
        return '';
      })
      .catch((e: Error) => `The limit was not changed: ${e.message}`);

  const discardWorker = (worker: Worker, force: boolean) =>
    source.command({ type: 'workers_discard', id: worker.id, force }, 'workers_discard', 60000)
      .then((r) => {
        if (r.ok === false && r.needs_confirm) {
          setDiscardPrompt({ worker, message: typeof r.message === 'string' ? r.message : 'This worktree has uncommitted changes.' });
          return;
        }
        report(true, 'Worker discarded and archived. Its chat history is kept.');
      })
      .catch((e: Error) => report(false, `Discard did not work: ${e.message}`));

  const runPlanCleanup = (plan: Plan, force: boolean) => {
    setBusy(`${plan.id}:cleanup`);
    setNote('');
    return source.command({ type: 'orchestration_cleanup', plan_id: plan.id, force }, 'orchestration_ack', 60000)
      .then((reply) => {
        const updated = reply.plan as Plan | undefined;
        if (updated) data.setPlans((list) => list.map((p) => (p.id === updated.id ? updated : p)));
        const summary = reply.cleanup as CleanupSummary | undefined;
        const parts: string[] = [];
        if (summary) {
          if (summary.worktrees_removed) parts.push(`${summary.worktrees_removed} ${summary.worktrees_removed === 1 ? 'worktree' : 'worktrees'} removed`);
          if (summary.branches_deleted) parts.push(`${summary.branches_deleted} ${summary.branches_deleted === 1 ? 'branch' : 'branches'} pruned`);
          if (summary.chats_archived) parts.push(`${summary.chats_archived} ${summary.chats_archived === 1 ? 'chat' : 'chats'} archived`);
          if (summary.kept_dirty || summary.kept_unmerged) parts.push('unmerged work kept');
        }
        report(true, parts.length ? `${plan.title} cleaned up: ${parts.join(', ')}.` : `${plan.title} archived.`);
      })
      .catch((e: Error) => report(false, `Could not clean up ${plan.title}: ${reason(e, 'no answer')}. Its work is still there; try again.`))
      .finally(() => setBusy(''));
  };

  const requestPlanCleanup = (plan: Plan) => {
    setBusy(`${plan.id}:cleanup`);
    setNote('');
    void source.command({ type: 'orchestration_cleanup', plan_id: plan.id, preview: true }, 'orchestration_ack', 30000)
      .then((reply) => {
        const summary = reply.cleanup as CleanupSummary | undefined;
        if (reply.needs_confirm && summary) {
          setForceCleanup(false);
          setCleanupPrompt({ plan, summary });
          setBusy('');
          return;
        }
        void runPlanCleanup(plan, false);
      })
      .catch((e: Error) => { report(false, `Could not inspect ${plan.title}: ${reason(e, 'no answer')}. Nothing was removed; try again.`); setBusy(''); });
  };

  const actOnPlan = (plan: Plan, kind: 'run' | 'cancel', retry?: PlanWorker) => {
    setBusy(retry ? `${plan.id}:retry:${retry.id}` : `${plan.id}:${kind}`);
    setNote('');
    const request = kind === 'run'
      ? { type: 'orchestration_run', plan_id: plan.id, ...(retry ? { retry: retry.id } : {}) }
      : { type: 'orchestration_cancel', plan_id: plan.id };
    void source.command(request, 'orchestration_ack', 15000)
      .then((reply) => {
        const updated = reply.plan as Plan | undefined;
        if (updated) data.setPlans((list) => list.map((p) => (p.id === updated.id ? updated : p)));
        if (typeof reply.paused_reason === 'string') report(false, reply.paused_reason);
        else if (retry) report(true, `${retry.label} is starting again on a new branch. Its first try's branch stays for review.`);
        else report(true, kind === 'run' ? `${plan.title} is running.` : `${plan.title} was cancelled. Workers that were running are stopped.`);
      })
      .catch((e: Error) => report(false, retry
        ? `${retry.label} did not start again: ${e.message}`
        : `Could not ${kind === 'run' ? 'run' : 'cancel'} ${plan.title}: ${e.message} Try again.`))
      .finally(() => setBusy(''));
  };

  const toggleAuto = (enabled: boolean) => {
    data.setAutoMerge(enabled);
    void source.command({ type: 'workers_auto_merge', lead_id: chat.id, enabled }, 'workers_auto_merge', 15000)
      .catch((e: Error) => { data.setAutoMerge(!enabled); report(false, `The switch did not change: ${e.message}`); });
  };

  const loading = workers === null || plans === null;
  const singles = workers ?? [];
  const planList = [...(plans ?? [])].reverse();
  const activePlans = planList.filter((p) => !p.archived);
  const archivedPlans = planList.filter((p) => p.archived);
  const activeSingles = singles.filter((w) => !w.archived);
  const archivedSingles = singles.filter((w) => w.archived);
  const steered = activePlans.filter(canSteerPlan);
  const states = [...activeSingles.map((w) => w.state), ...steered.flatMap((p) => p.workers.map((w) => w.status))];
  const several = states.filter((s) => ['starting', 'running', 'stalled', 'pausing', 'paused'].includes(s)).length > 1;
  const nothing = !loading && activeSingles.length === 0 && activePlans.length === 0 && archivedSingles.length === 0 && archivedPlans.length === 0;
  const runningCount = states.filter((s) => ['starting', 'running'].includes(s)).length;
  const needsCount = workersNeedsUserCount(activeSingles, activePlans);
  const totalCount = activeSingles.length + activePlans.reduce((n, p) => n + p.workers.length, 0);

  return (
    <section className="panel wk-pane" data-pane="workers" style={position} aria-label="Workers">
      <header className="diff-head">
        {layoutControl}
        <span className="grow ellipsis"><b>Workers</b> <span className="faint">{chat.project}</span></span>
        {!composing && several && <PauseButtons states={states} target={{}} name="" busy={busy} onControl={control} />}
        {!composing && <button type="button" className="btn sm primary" aria-label="New plan" onClick={() => { setComposing(true); setNote(''); }}><Icon name="plus" size={14} /><span className="btn-text">New plan</span></button>}
        <button type="button" className="icon-btn" aria-label="Refresh workers" title="Read the workers again" onClick={() => void reload()}><Icon name="refresh" size={16} /></button>
        <button type="button" className="icon-btn" aria-label="Close Workers" title="Close. Workers keep running." onClick={onClose}><Icon name="close" size={16} /></button>
      </header>
      <div className="wk-spec" aria-label="Workers summary">
        <div className="op-spec-cell"><span className="op-spec-label">Running</span><span className="op-spec-val">{runningCount} <span className="op-spec-sub">of {totalCount}</span></span></div>
        <div className="op-spec-cell"><span className="op-spec-label">Needs you</span><span className={`op-spec-val${needsCount > 0 ? ' warn' : ''}`}>{needsCount}</span></div>
        <div className="op-spec-cell"><span className="op-spec-label">Plans</span><span className="op-spec-val">{activePlans.length}</span></div>
        <div className="op-spec-cell" style={{ justifyContent: 'center' }}>
          <span className="op-spec-label" id="wk-auto-label">Auto-merge</span>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginTop: 2 }}>
            <button type="button" role="switch" aria-checked={autoMerge} aria-labelledby="wk-auto-label" title="Open and merge pull requests automatically when checks pass" className="switch" onClick={() => toggleAuto(!autoMerge)}><span /></button>
            <span className="op-spec-sub">{autoMerge ? 'On' : 'Off'}</span>
          </div>
        </div>
      </div>
      <div className="wk-pane-body">
        {composing && (
          <PlanForm source={source} chat={chat} agents={agents} models={models} onCancel={() => setComposing(false)}
            onStarted={(text, plan) => {
              setComposing(false);
              if (plan) data.setPlans((list) => [...list.filter((p) => p.id !== plan.id), plan]);
              report(true, text);
            }} />
        )}
        {note && <div className="op-attention-bar" role="alert" style={{ margin: '0 calc(var(--s3) * -1)' }}><span className="op-attention-msg">{note}</span></div>}
        <Toast of={toast} />
        {failed && !stale && <LoadError what="workers" reason={failed} recovery="Noyce keeps workers on your computer. Check that it is running, then retry." onRetry={() => void reload()} compact />}
        {stale && <div className="op-attention-bar" role="status" style={{ margin: '0 calc(var(--s3) * -1)' }}><span className="op-status warn"><span className="op-dot" aria-hidden="true" /></span><span className="op-attention-msg">List may be out of date. Retrying automatically.</span></div>}
        {loading && <SkRows n={3} />}
        {nothing && !failed && !composing && (
          <EmptyState size="fill" icon={<Icon name="branch" size={20} />} title="No workers in this chat"
            reason="Split a larger job into parallel agents. Each worker runs in its own Git worktree and opens a PR when checks pass."
            action={<button type="button" className="btn sm primary" onClick={() => { setComposing(true); setNote(''); }}><Icon name="plus" size={14} />New plan</button>} />
        )}

        {activePlans.map((plan) => (
          <PlanCard key={plan.id} plan={plan} busy={busy} onOpenChat={onOpenChat} onRun={() => actOnPlan(plan, 'run')} onCancel={() => actOnPlan(plan, 'cancel')} onRetry={(w) => actOnPlan(plan, 'run', w)} onCleanup={() => requestPlanCleanup(plan)}
            agents={agents} onControl={control} onMessage={message} onStop={(w) => stopPlanWorker(plan, w)} onAdd={(spec) => addWorker(plan, spec)} onStep={(w, a) => stepPlanWorker(plan, w, a)} onLimit={(usd) => changeLimit(plan, usd)} />
        ))}

        {activeSingles.length > 0 && (
          <div className="wk-group" role="group" aria-labelledby="wk-singles">
            <h3 id="wk-singles" className="op-spec-label" style={{ margin: '4px 0 6px' }}>One-task workers</h3>
            {[...activeSingles].reverse().map((w) => <WorkerCard key={w.id} worker={w} now={now} busy={busy} onOpenChat={() => onOpenChat(w.session_id)} onAct={(a) => actOnWorker(w, a)} onMessage={message} onControl={control} />)}
          </div>
        )}

        <HeavyCommands turns={turns} />

        {(archivedPlans.length > 0 || archivedSingles.length > 0) && (
          <details className="wk-group wk-archived">
            <summary className="wk-group-title">Archived ({archivedPlans.length + archivedSingles.length})</summary>
            {archivedPlans.map((plan) => (
              <PlanCard key={plan.id} plan={plan} busy={busy} onOpenChat={onOpenChat} onRun={() => actOnPlan(plan, 'run')} onCancel={() => actOnPlan(plan, 'cancel')} onRetry={(w) => actOnPlan(plan, 'run', w)} />
            ))}
            {[...archivedSingles].reverse().map((w) => <WorkerCard key={w.id} worker={w} now={now} busy={busy} onOpenChat={() => onOpenChat(w.session_id)} onAct={(a) => actOnWorker(w, a)} />)}
          </details>
        )}
      </div>
      {cleanupPrompt && (
        <Confirm
          title={`Clean up ${cleanupPrompt.plan.title}?`}
          body={`Some worker worktrees still have uncommitted changes or unmerged commits: ${cleanupPrompt.summary.items.map((item) => `${item.branch} (${[item.dirty ? 'uncommitted changes' : '', item.unmerged_commits ? `${item.unmerged_commits} unmerged commit${item.unmerged_commits === 1 ? '' : 's'}` : ''].filter(Boolean).join(', ')})`).join('; ')}. Clean worktrees will be removed and worker chats archived (history stays intact).`}
          action={forceCleanup ? 'Discard unmerged & clean up' : 'Keep unmerged & clean up'}
          onCancel={() => { setCleanupPrompt(null); setForceCleanup(false); }}
          onConfirm={() => { const p = cleanupPrompt.plan; const force = forceCleanup; setCleanupPrompt(null); setForceCleanup(false); void runPlanCleanup(p, force); }}
        >
          <label className="menu-item check-item confirm-check">
            <input className="control-check" type="checkbox" checked={forceCleanup} onChange={(e) => setForceCleanup(e.target.checked)} />
            <span className="grow">Also discard uncommitted changes and delete unmerged branches</span>
          </label>
        </Confirm>
      )}
      {discardPrompt && (
        <Confirm
          title="Discard worker with uncommitted changes?"
          body={`${discardPrompt.message} Confirming deletes the worktree checkout and branch. The worker chat is archived, not deleted.`}
          action="Discard changes"
          onCancel={() => setDiscardPrompt(null)}
          onConfirm={() => { const w = discardPrompt.worker; setDiscardPrompt(null); setBusy(`${w.id}:discard`); void discardWorker(w, true).finally(() => setBusy('')); }}
        />
      )}
    </section>
  );
}

type SendMessage = (target: { plan_id?: string; worker_id?: string }, text: string) => Promise<boolean>;
type Target = { plan_id?: string; worker_id?: string };
type Control = (kind: 'pause' | 'resume', target: Target, name: string, now?: boolean) => void;
const controlKey = (kind: string, target: Target) => `${kind}:${target.plan_id ?? ''}:${target.worker_id ?? ''}`;

/** Pause, Pause now while they are on their way, and Resume; `name` is empty for all of this chat. */
function PauseButtons({ states, held, target, name, busy, onControl }: { states: string[]; held?: boolean; target: Target; name: string; busy: string; onControl: Control }) {
  const can = pauseChoice(states, held);
  const all = target.worker_id ? '' : ' all';
  const say = (verb: string) => `${verb}${name ? ` ${name}` : ' workers'}`;
  return (
    <>
      {can.pause && <button type="button" className="btn sm outline" aria-label={say(`Pause${all}`)} title="It ends its step, saves its work and closes, so it uses nothing of your computer." disabled={Boolean(busy)} onClick={() => onControl('pause', target, name)}>{busy === controlKey('pause', target) ? 'Pausing...' : `Pause${all}`}</button>}
      {can.now && <button type="button" className="btn sm outline" aria-label={`Pause now: ${name.replace(/^of /, '') || 'all workers'}`} title="Do not wait for the end of the step. Its folder stays as it is." disabled={Boolean(busy)} onClick={() => onControl('pause', target, name, true)}>Pause now</button>}
      {can.resume && <button type="button" className="btn sm outline" aria-label={say(`Resume${all}`)} title="Go on in the same chat." disabled={Boolean(busy)} onClick={() => onControl('resume', target, name)}>{busy === controlKey('resume', target) ? 'Starting...' : `Resume${all}`}</button>}
    </>
  );
}

type NewWorker = { agent: string; prompt: string; depends_on: string[] };

/** A message to a worker: the box opens in place, keeps the words when they were not taken, and closes once they were. */
function MessageBox({ to, hint, onSend, onClose }: { to: string; hint: string; onSend: (text: string) => Promise<boolean>; onClose: () => void }) {
  const id = useId();
  const [text, setText] = useState('');
  const [sending, setSending] = useState(false);
  const send = () => {
    if (!text.trim() || sending) return;
    setSending(true);
    void onSend(text.trim()).then((ok) => { setSending(false); if (ok) onClose(); });
  };
  return (
    <form className="wk-message" aria-label={`Message ${to}`} onSubmit={(e) => { e.preventDefault(); send(); }}
      onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); onClose(); } else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); send(); } }}>
      <label className="ov-field-label" htmlFor={id}>Message to {to}</label>
      <textarea id={id} className="wk-task" rows={2} maxLength={4000} autoFocus value={text} disabled={sending} aria-describedby={`${id}-hint`} onChange={(e) => setText(e.target.value)} />
      <p className="wk-hint" id={`${id}-hint`}>{hint}</p>
      <div className="wk-actions">
        <button type="submit" className="btn sm primary" disabled={sending || !text.trim()}>{sending ? 'Sending...' : 'Send'}</button>
        <button type="button" className="btn sm ghost" disabled={sending} onClick={onClose}>Cancel</button>
      </div>
    </form>
  );
}

/** One more worker for a plan that exists, which may wait for a worker of that plan. */
function AddWorker({ plan, agents, onAdd, onClose }: { plan: Plan; agents: AgentChoice[]; onAdd: (spec: NewWorker) => Promise<string>; onClose: () => void }) {
  const id = useId();
  const choices = (agents.length ? agents : FALLBACK_AGENTS).filter((a) => a.installed);
  const [task, setTask] = useState('');
  const [after, setAfter] = useState('now');
  const [agent, setAgent] = useState((choices.find((a) => !a.blocked) ?? choices[0])?.id ?? '');
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState('');
  return (
    <form className="wk-message" aria-label={`Add a worker to ${plan.title}`} onSubmit={(e) => {
      e.preventDefault();
      if (!task.trim() || !agent || adding) return;
      setAdding(true); setError('');
      void onAdd({ agent, prompt: task.trim(), depends_on: after === 'now' ? [] : [after] })
        .then((why) => { setAdding(false); if (why) setError(why); else onClose(); });
    }}>
      <label className="ov-field-label" htmlFor={`${id}-task`}>Task</label>
      <textarea id={`${id}-task`} className="wk-task" rows={2} maxLength={4000} autoFocus value={task} disabled={adding} onChange={(e) => setTask(e.target.value)} />
      <div className="ov-field-pair">
        <div className="ov-field">
          <label className="ov-field-label" htmlFor={`${id}-after`}>Starts</label>
          <Select id={`${id}-after`} aria-label="Starts" value={after} onValueChange={setAfter} disabled={adding}>
            <SelectOption value="now">Right away</SelectOption>
            {plan.workers.filter((w) => ['pending', 'starting', 'running', 'completed'].includes(w.status)).map((w) => <SelectOption key={w.id} value={w.id}>{`After ${w.label}`}</SelectOption>)}
          </Select>
        </div>
        <div className="ov-field">
          <label className="ov-field-label" htmlFor={`${id}-agent`}>Agent</label>
          <Select id={`${id}-agent`} aria-label="Agent" value={agent} onValueChange={setAgent} disabled={adding}>
            {choices.map((a) => <SelectOption key={a.id} value={a.id}>{agentOptionLabel(a)}</SelectOption>)}
          </Select>
        </div>
      </div>
      {error && <p className="error" role="alert">{error}</p>}
      <div className="wk-actions">
        <button type="submit" className="btn sm primary" disabled={adding || !task.trim() || !agent}>{adding ? 'Adding...' : 'Add worker'}</button>
        <button type="button" className="btn sm ghost" disabled={adding} onClick={onClose}>Cancel</button>
      </div>
    </form>
  );
}

const WORKING_HINT = 'It gets this as soon as it is free. A message answers no approval or question.';
const DONE_HINT = 'It starts again with this and writes a new report.';

type Draft = { text: string; after: number | null };

/** New plan: one task starts a worker now; two or more make a plan that starts them in order. */
function PlanForm({ source, chat, agents, models, onCancel, onStarted }: {
  source: Source;
  chat: Chat;
  agents: AgentChoice[];
  models: Model[];
  onCancel: () => void;
  onStarted: (message: string, plan?: Plan) => void;
}) {
  const uid = useId();
  const [title, setTitle] = useState('');
  const [tasks, setTasks] = useState<Draft[]>([{ text: '', after: null }]);
  const [agent, setAgent] = useState('');
  const [model, setModel] = useState('');
  const [concurrency, setConcurrency] = useState(2);
  const [limit, setLimit] = useState('');
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState('');
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const filled = tasks.map((t, i) => ({ ...t, i, text: t.text.trim() })).filter((t) => t.text);
  const single = filled.length <= 1;
  const choices = agents.length ? agents : FALLBACK_AGENTS;
  const picked = choices.find((a) => a.id === agent && a.installed) ?? choices.find((a) => a.installed && !a.blocked) ?? choices.find((a) => a.installed);
  const agentId = picked?.id ?? '';
  const baseAgent = agentId.split('@')[0];
  const agentModels = models.filter((m) => m.agent === baseAgent);
  const pickedModel = agentModels.some((m) => m.id === model) ? model : '';
  const missing = filled.length === 0 ? 'Describe what the worker should do.'
    : !single && !title.trim() ? 'Name the plan so you can find it later.'
      : !single && parseLimit(limit) === undefined ? 'Enter a spending limit above 0, or leave it empty.'
      : !agentId ? 'No agent is installed to run a worker. Install Claude Code, Codex or Antigravity on your computer, then try again.' : '';

  const setTask = (i: number, patch: Partial<Draft>) => setTasks((list) => list.map((t, j) => (j === i ? { ...t, ...patch } : t)));
  const removeTask = (i: number) => setTasks((list) => list.filter((_, j) => j !== i)
    .map((t) => ({ ...t, after: t.after === null || t.after === i ? null : t.after > i ? t.after - 1 : t.after })));

  const startSingle = (id: string, modelOverride?: string) => {
    const chosenModel = modelOverride !== undefined ? modelOverride : pickedModel;
    setStarting(true); setError(''); setRefusal(null);
    void source.command({ type: 'workers_start', lead_id: chat.id, agent: id, ...(chosenModel ? { model: chosenModel } : {}), task: filled[0].text }, 'workers_start', 60000)
      .then((r) => {
        if (r.ok === false && r.refused) { setRefusal(r.refused as Refusal); return; }
        onStarted('Worker started in its own worktree.');
      })
      .catch((e: Error) => setError(`The worker was not started: ${e.message}`))
      .finally(() => setStarting(false));
  };

  const startPlan = async () => {
    setStarting(true); setError('');
    const kept = new Set(filled.map((t) => t.i));
    let created: Plan | undefined;
    try {
      const reply = await source.command({
        type: 'orchestration_create',
        title: title.trim(),
        repo_path: chat.workspace || '',
        session_id: chat.id,
        max_concurrency: concurrency,
        ...(parseLimit(limit) ? { budget_usd: parseLimit(limit) } : {}),
        workers: filled.map(({ text, after, i }) => ({
          id: `w${i + 1}`,
          label: `Worker ${i + 1}`,
          agent: agentId,
          ...(pickedModel ? { model: pickedModel } : {}),
          prompt: text,
          depends_on: after !== null && kept.has(after) ? [`w${after + 1}`] : [],
        })),
      }, 'orchestration_ack', 10000);
      created = reply.plan as Plan | undefined;
      if (!created) throw new Error('Noyce did not return the plan.');
    } catch (e) {
      setError(`The plan was not saved: ${e instanceof Error ? e.message : String(e)} Nothing started; try again.`);
      setStarting(false);
      return;
    }
    try {
      const run = await source.command({ type: 'orchestration_run', plan_id: created.id }, 'orchestration_ack', 15000);
      const running = (run.plan as Plan | undefined) ?? created;
      onStarted(typeof run.paused_reason === 'string' ? `${created.title} is saved but paused: ${run.paused_reason}` : `${created.title} started. Workers start in order as earlier ones finish.`, running);
    } catch (e) {
      onStarted(`${created.title} is saved but did not start: ${e instanceof Error ? e.message : String(e)} Press Run on the plan to try again.`, created);
    } finally {
      setStarting(false);
    }
  };

  return (
    <form className="wk-form" aria-label="New plan" onSubmit={(e) => { e.preventDefault(); if (missing || starting) return; if (single) startSingle(agentId); else void startPlan(); }}>
      {tasks.length > 1 && (
        <div className="ov-field">
          <label className="ov-field-label" htmlFor={`${uid}-title`}>Plan name</label>
          <input id={`${uid}-title`} type="text" maxLength={100} placeholder="e.g. Add dark mode to settings" value={title} onChange={(e) => setTitle(e.target.value)} disabled={starting} />
        </div>
      )}
      {tasks.map((task, i) => (
        <div className="ov-field" key={i}>
          <div className="ov-field-head">
            <label className="ov-field-label" htmlFor={`${uid}-task-${i}`}>{tasks.length > 1 ? `Worker ${i + 1} task` : 'Task'}</label>
            {tasks.length > 1 && (
              <button type="button" className="icon-btn" aria-label={`Remove worker ${i + 1}`} title={`Remove worker ${i + 1}`} disabled={starting} onClick={() => removeTask(i)}>
                <Icon name="close" size={13} />
              </button>
            )}
          </div>
          <textarea id={`${uid}-task-${i}`} className="wk-task" rows={i === 0 ? 3 : 2} maxLength={single ? 4000 : 2000} disabled={starting}
            placeholder={i === 0 ? 'What should this worker do? It works on its own branch and cannot touch your files.' : 'e.g. Write tests for the theme toggle'}
            value={task.text} onChange={(e) => setTask(i, { text: e.target.value })} />
          {i > 0 && (
            <div className="ov-field">
              <label className="ov-field-label" htmlFor={`${uid}-after-${i}`}>{`Worker ${i + 1} starts`}</label>
              <Select id={`${uid}-after-${i}`} aria-label={`Worker ${i + 1} starts`} disabled={starting}
                value={task.after === null ? 'now' : String(task.after)}
                onValueChange={(next) => setTask(i, { after: next === 'now' ? null : Number(next) })}>
                <SelectOption value="now">Right away</SelectOption>
                {tasks.slice(0, i).map((_, k) => <SelectOption key={k} value={String(k)}>{`After worker ${k + 1} finishes`}</SelectOption>)}
              </Select>
            </div>
          )}
        </div>
      ))}
      <div className="wk-actions">
        <button type="button" className="btn sm outline" disabled={starting || tasks.length >= MAX_TASKS} onClick={() => setTasks((list) => [...list, { text: '', after: null }])}>
          <Icon name="plus" size={13} />Add another worker
        </button>
      </div>
      <div className="ov-field-pair">
        <div className="ov-field">
          <label className="ov-field-label" htmlFor={`${uid}-agent`}>Agent</label>
          <Select id={`${uid}-agent`} aria-label="Agent" value={agentId} onValueChange={(v) => { setAgent(v); setModel(''); setRefusal(null); }} disabled={starting}>
            {choices.map((a) => <SelectOption key={a.id} value={a.id} disabled={!a.installed}>{agentOptionLabel(a)}</SelectOption>)}
          </Select>
        </div>
        {!baseAgent.startsWith('generic-cli:') && (
          <div className="ov-field">
            <label className="ov-field-label" htmlFor={`${uid}-model`}>Model</label>
            <Select id={`${uid}-model`} aria-label="Model" value={pickedModel} onValueChange={setModel} disabled={starting}>
              <SelectOption value="">Default (agent&apos;s own)</SelectOption>
              {agentModels.map((m) => <SelectOption key={m.id} value={m.id}>{m.name}</SelectOption>)}
            </Select>
          </div>
        )}
        {!single && (
          <div className="ov-field">
            <label className="ov-field-label" htmlFor={`${uid}-conc`}>Run at once</label>
            <Select id={`${uid}-conc`} aria-label="Run at once" value={concurrency} onValueChange={(v) => setConcurrency(Number(v))} disabled={starting}>
              <SelectOption value={1}>1 worker</SelectOption>
              <SelectOption value={2}>2 workers</SelectOption>
              <SelectOption value={4}>4 workers</SelectOption>
            </Select>
          </div>
        )}
      </div>
      {!single && <LimitField value={limit} onChange={setLimit} disabled={starting} />}
      {picked && finishNote(picked, single) && <p className="wk-hint" role="note">{finishNote(picked, single)}</p>}
      {picked?.blocked && !refusal && <p className="wk-hint" role="status">{picked.name} is at {Math.round(picked.used_pct ?? 0)}% of its limit, past your {Math.round(picked.stop_pct)}% stop. {single ? 'Starting it will be refused.' : 'The plan pauses until the limit resets.'}</p>}
      {error && <p className="error" role="alert">{error}</p>}
      {refusal && (
        <div className="wk-explain" role="alert">
          <strong>Not started: over the stop threshold.</strong>
          <span>{refusal.message}</span>
          {refusal.alternatives.length > 0 && (
            <span className="wk-alt">
              {refusal.alternatives.map((alt) => (
                <button key={alt.agent} type="button" className="btn sm outline" disabled={starting} onClick={() => { setAgent(alt.agent); setModel(''); startSingle(alt.agent, ''); }}>
                  Use {choices.find((a) => a.id === alt.agent)?.name ?? alt.agent} ({Math.round(alt.used_pct)}% used)
                </button>
              ))}
            </span>
          )}
        </div>
      )}
      <p className="wk-hint" id={`${uid}-what`}>
        {missing || (single
          ? 'It starts now in its own worktree. When it finishes, Noyce runs your project checks, then you can open a pull request. Add another worker to make a plan.'
          : `Workers start in order, up to ${concurrency} at once. A worker that waits for another gets that worker's report with its task.`)}
      </p>
      <div className="wk-actions">
        <button type="submit" className="btn primary" disabled={starting || Boolean(missing)} aria-describedby={`${uid}-what`}>
          {starting ? 'Starting...' : single ? 'Start worker' : 'Start plan'}
        </button>
        <button type="button" className="btn ghost" disabled={starting} onClick={onCancel}>Cancel</button>
      </div>
    </form>
  );
}

/** Collapsible plan: its progress, each worker's state (a row that opens the worker's chat), Run, Cancel or Clean up. */
function PlanCard({ plan, busy, onOpenChat, onRun, onCancel, onRetry, onCleanup, agents = [], onControl, onMessage, onStop, onAdd, onStep, onLimit }: {
  plan: Plan; busy: string; onOpenChat: (id: string) => void; onRun: () => void; onCancel: () => void; onRetry: (worker: PlanWorker) => void; onCleanup?: () => void;
  agents?: AgentChoice[]; onControl?: Control; onMessage?: SendMessage; onStop?: (worker: PlanWorker) => void; onAdd?: (spec: NewWorker) => Promise<string>;
  onStep?: (worker: PlanWorker, action: WorkerAction) => void; onLimit?: (usd: number | null) => Promise<string>;
}) {
  const bodyId = useId();
  const [form, setForm] = useState<'' | 'message' | 'add'>('');
  const [expanded, setExpanded] = useState(() => planDefaultExpanded(plan.state));
  const prevState = useRef(plan.state);
  useEffect(() => {
    if (prevState.current !== plan.state) {
      if (plan.state === 'running') setExpanded(true);
      prevState.current = plan.state;
    }
  }, [plan.state]);
  const canRun = plan.state === 'draft' || plan.state === 'paused_quota';
  const canCancel = canRun || plan.state === 'running';
  const canCleanup = Boolean(onCleanup) && canCleanUpPlan(plan);
  const needsCount = planNeedsUserCount(plan);
  const canAdd = Boolean(onAdd) && canSteerPlan(plan);
  const canPause = Boolean(onControl) && canSteerPlan(plan) && plan.workers.length > 1;
  const canMessageAll = Boolean(onMessage) && canSteerPlan(plan) && plan.workers.filter((w) => w.status === 'running').length > 1;
  return (
    <article className="wk-card wk-plan" data-state={plan.state} aria-label={`Plan ${plan.title}`}>
      <header className="wk-plan-head">
        <button
          type="button"
          className="wk-plan-toggle"
          aria-expanded={expanded}
          aria-controls={bodyId}
          onClick={() => setExpanded((v) => !v)}
        >
          <Icon name={expanded ? 'chevronDown' : 'chevronRight'} size={14} />
          <strong className="grow ellipsis" title={plan.title}>{plan.title}</strong>
          <span className="wk-badge" data-tone={plan.state === 'partial_failed' ? 'danger' : plan.state === 'paused_quota' ? 'warn' : plan.state === 'completed' || plan.state === 'running' ? 'ok' : 'neutral'}>{planBadge(plan)}</span>
          {needsCount > 0 && <span className="wk-badge" data-tone="warn">Needs you {needsCount}</span>}
        </button>
        <p className="wk-hint wk-plan-summary" role="status">{plan.state === 'draft' ? `${plan.workers.length} ${plan.workers.length === 1 ? 'worker' : 'workers'}, not started yet` : planProgress(plan)} · up to {plan.max_concurrency} at once</p>
      </header>
      {expanded && (
        <div id={bodyId} className="wk-plan-body">
          <ul className="wk-plan-workers">
            {plan.workers.map((w) => (
              <PlanWorkerRow key={w.id} plan={plan} worker={w} busy={busy} onOpenChat={onOpenChat} onRetry={onRetry} onControl={onControl} onMessage={onMessage} onStop={onStop} onStep={onStep} />
            ))}
          </ul>
          <PlanLimit plan={plan} busy={Boolean(busy)} onChange={canRun || plan.state === 'running' ? onLimit : undefined} />
          {plan.state === 'paused_quota' && <p className="wk-hint">No new workers start while the limit is reached. Running workers keep going. {plan.spend?.level === 'reached' ? 'Change the spending limit to go on.' : 'Press Resume once the limit resets.'}</p>}
          {form === 'message' && canMessageAll && <MessageBox to="all running workers" hint={WORKING_HINT} onSend={(text) => onMessage!({ plan_id: plan.id }, text)} onClose={() => setForm('')} />}
          {form === 'add' && canAdd && <AddWorker plan={plan} agents={agents} onAdd={onAdd!} onClose={() => setForm('')} />}
          {!form && (canRun || canCancel || canCleanup || canAdd) && (
            <div className="wk-actions">
              {canRun && <button type="button" className="btn sm primary" disabled={Boolean(busy)} onClick={onRun}>{busy === `${plan.id}:run` ? 'Starting...' : plan.state === 'draft' ? 'Run' : 'Resume'}</button>}
              {canAdd && <button type="button" className="btn sm outline" disabled={Boolean(busy)} onClick={() => setForm('add')}>Add a worker</button>}
              {canMessageAll && <button type="button" className="btn sm outline" disabled={Boolean(busy)} onClick={() => setForm('message')}>Message all</button>}
              {canPause && <PauseButtons states={plan.workers.map((w) => w.status)} held={plan.hold} target={{ plan_id: plan.id }} name={`of ${plan.title}`} busy={busy} onControl={onControl!} />}
              {canCancel && <button type="button" className="btn sm outline" disabled={Boolean(busy)} onClick={onCancel}>{busy === `${plan.id}:cancel` ? 'Cancelling...' : 'Cancel plan'}</button>}
              {canCleanup && <button type="button" className="btn sm outline" disabled={Boolean(busy)} onClick={onCleanup}>{busy === `${plan.id}:cleanup` ? 'Cleaning up...' : 'Clean up'}</button>}
            </div>
          )}
        </div>
      )}
    </article>
  );
}

/** One worker inside a plan: compact row collapsed by default, expanding to show its prompt and Markdown report. */
function PlanWorkerRow({ plan, worker: w, busy, onOpenChat, onRetry, onControl, onMessage, onStop, onStep }: {
  plan: Plan; worker: PlanWorker; busy: string; onOpenChat: (id: string) => void; onRetry: (worker: PlanWorker) => void; onControl?: Control; onMessage?: SendMessage; onStop?: (worker: PlanWorker) => void;
  onStep?: (worker: PlanWorker, action: WorkerAction) => void;
}) {
  const detailId = useId();
  const [writing, setWriting] = useState(false);
  const canMessage = Boolean(onMessage) && canMessagePlanWorker(plan, w);
  const canStop = Boolean(onStop) && canStopPlanWorker(plan, w);
  const canPause = Boolean(onControl) && canSteerPlan(plan);
  const pauses = <PauseButtons states={[w.status]} target={{ plan_id: plan.id, worker_id: w.id }} name={w.label} busy={busy} onControl={onControl!} />;
  const canRetry = w.status === 'failed' || w.status === 'cancelled';
  const [open, setOpen] = useState(false);
  const state = planWorkerState(plan, w);
  const steps = w.status === 'completed' ? w.steps ?? [] : [];
  const next = onStep && !plan.archived ? stepActions(steps) : [];
  const dot = w.status === 'running' || w.status === 'starting' ? 'running' : w.status === 'failed' ? 'failed' : w.status === 'completed' ? 'done' : w.status === 'pending' && plan.state !== 'draft' && plan.state !== 'cancelled' ? 'waiting' : 'none';
  return (
    <li data-status={w.status}>
      <div className="wk-plan-row">
        <button
          type="button"
          className="wk-plan-worker-toggle"
          aria-expanded={open}
          aria-controls={detailId}
          title={open ? 'Hide details' : 'Show details'}
          onClick={() => setOpen((v) => !v)}
        >
          <Icon name={open ? 'chevronDown' : 'chevronRight'} size={13} />
          <span className={`dot ${dot}`} aria-hidden="true" />
          <span className="grow ellipsis wk-plan-label">{w.label}</span>
          {w.status === 'running' && w.needs_user && <span className="wk-badge" data-tone="warn" title={w.needs_user_reason || 'Open this worker chat to continue'}>Needs you</span>}
          <span className="meta" title={planWorkerStart(plan, w)}>{state}</span>
        </button>
        {w.session_id ? (
          <button
            type="button"
            className="icon-btn wk-plan-open"
            aria-label={`${w.label}: ${state}. Open its chat.`}
            title={w.worktree_branch ? `Open its chat. Branch ${w.worktree_branch}` : 'Open its chat'}
            onClick={() => onOpenChat(w.session_id!)}
          >
            <Icon name="forward" size={14} />
          </button>
        ) : (
          <span className="wk-plan-gap" aria-hidden="true" />
        )}
      </div>
      {w.error && <p className="error small wk-plan-note">{w.error}</p>}
      {w.pause?.note && <p className="wk-hint wk-plan-note" role="status">{w.pause.note}</p>}
      {canPause && (w.status === 'paused' || w.status === 'pausing') && <div className="wk-actions wk-plan-note">{pauses}</div>}
      {canRetry && plan.state !== 'cancelled' && !plan.archived && (
        <div className="wk-actions wk-plan-note">
          <button type="button" className="btn sm outline" aria-label={`Retry ${w.label}`} disabled={Boolean(busy)} onClick={() => onRetry(w)}>
            {busy === `${plan.id}:retry:${w.id}` ? 'Starting...' : 'Retry'}
          </button>
        </div>
      )}
      {steps.length > 0 && (
        <div className="wk-plan-note">
          <WorkerSteps steps={steps} />
          {(next.length > 0 || w.pr_url) && (
            <div className="wk-actions">
              {next.map((a) => (
                <button key={a.step} type="button" className="btn sm outline" aria-label={`${a.label}: ${w.label}`} disabled={Boolean(busy)} onClick={() => onStep!(w, a)}>
                  {busy === `${plan.id}:${w.id}:step${a.step}` ? 'Working...' : a.label}
                </button>
              ))}
              {w.pr_url && <PullRequestLink url={w.pr_url} number={w.pr_number} of={w.label} />}
            </div>
          )}
        </div>
      )}
      {open && (
        <div id={detailId} className="wk-plan-details">
          <p className="wk-plan-prompt">{w.prompt}</p>
          <p className="wk-hint">Starts: {planWorkerStart(plan, w)}{w.worktree_branch ? ` · Branch ${w.worktree_branch}` : ''}</p>
          {w.last_message && <p className="wk-hint" role="status">{lastMessageLabel(w.last_message)}</p>}
          {writing && canMessage && <MessageBox to={w.label} hint={w.status === 'running' ? WORKING_HINT : DONE_HINT} onSend={(text) => onMessage!({ plan_id: plan.id, worker_id: w.id }, text)} onClose={() => setWriting(false)} />}
          {!writing && (canMessage || canStop) && (
            <div className="wk-actions">
              {canMessage && <button type="button" className="btn sm outline" aria-label={`Message ${w.label}`} disabled={Boolean(busy)} onClick={() => setWriting(true)}>Message</button>}
              {canPause && w.status === 'running' && pauses}
              {canStop && <button type="button" className="btn sm danger" aria-label={`Stop ${w.label}`} disabled={Boolean(busy)} onClick={() => onStop!(w)}>{busy === `${plan.id}:stop:${w.id}` ? 'Stopping...' : 'Stop'}</button>}
            </div>
          )}
          {w.output_summary && (
            <div className="wk-plan-report">
              <div className="wk-label">Report</div>
              <ReplyMarkdown text={w.output_summary} className="wk-report-md" />
            </div>
          )}
        </div>
      )}
    </li>
  );
}

/** One one-task worker: its header opens its chat; below are its progress, steps and buttons. */
function WorkerCard({ worker, now, busy, onOpenChat, onAct, onMessage, onControl }: { worker: Worker; now: number; busy: string; onOpenChat: () => void; onAct: (a: WorkerAction) => void; onMessage?: SendMessage; onControl?: Control }) {
  const [writing, setWriting] = useState(false);
  const canMessage = Boolean(onMessage) && canMessageWorker(worker);
  const badge = stateBadge(worker.state);
  const needsYou = workerNeedsUser(worker);
  const actions = actionsFor(worker).filter((a) => a.kind !== 'chat');
  const merged = worker.steps.find((s) => s.name === 'merge')?.state === 'passed';
  const canDiscard = !worker.archived && !merged && !isActive(worker.state);
  return (
    <article className="wk-card" data-state={worker.state} aria-label={`${worker.agent_name} worker`}>
      <button type="button" className="wk-head wk-head-btn" title="Open its chat" onClick={onOpenChat}>
        <strong className="grow ellipsis">{worker.agent_name}</strong>
        {needsYou && <span className="wk-badge" data-tone="warn"><span className="dot waiting" aria-hidden="true" />Needs you</span>}
        <span className="wk-badge" data-tone={badge.tone}>{badge.label}</span>
        <span className="meta" title="Time since it started">{elapsedLabel(worker, now)}</span>
        <Icon name="forward" size={14} />
      </button>
      <p className="wk-task-text">{worker.task}</p>
      <dl className="wk-facts">
        {worker.model && <div><dt>Model</dt><dd className="ellipsis" title={worker.model}>{worker.model}</dd></div>}
        <div><dt>Branch</dt><dd className="ellipsis" title={`${worker.branch} from ${worker.base_branch}`}>{worker.branch}</dd></div>
        <div><dt>Worktree</dt><dd className="ellipsis" title={worker.worktree_path}>{worker.worktree_path}</dd></div>
        <div><dt>Limit</dt><dd>{limitLabel(worker.limit_used_pct)}</dd></div>
      </dl>
      {worker.last_line && !worker.error && <p className="wk-line" title="Last output line">{worker.last_line}</p>}
      {needsYou && worker.state !== 'stalled' && (
        <div className="wk-explain" role="status">
          <strong>{worker.needs_user_reason || 'Needs your attention.'}</strong>
          <span className="faint">Open its chat to respond.</span>
        </div>
      )}
      {worker.state === 'stalled' && <div className="wk-explain" role="status"><strong>No new output for a while.</strong><span>The agent is still running but has been silent longer than your stall time.</span><span className="faint">Open its chat to see if it is waiting for you. Stop it, or Retry for a fresh start, if it is stuck.</span></div>}
      {worker.error && <div className="wk-explain" role="alert"><strong>{worker.state === 'failed' ? 'The worker did not finish.' : 'Problem'}</strong><span>{worker.error}</span></div>}
      {worker.report && (
        <details className="wk-report">
          <summary>Final report</summary>
          <div className="wk-report-body">
            <ReplyMarkdown text={worker.report} className="wk-report-md" />
          </div>
        </details>
      )}
      {worker.state === 'finished' && (
        <WorkerSteps steps={worker.steps} />
      )}
      {worker.pause?.note && <p className="wk-hint" role="status">{worker.pause.note}</p>}
      {worker.last_message && <p className="wk-hint" role="status">{lastMessageLabel(worker.last_message)}</p>}
      {writing && canMessage && <MessageBox to={worker.agent_name} hint={isActive(worker.state) ? WORKING_HINT : DONE_HINT} onSend={(text) => onMessage!({ worker_id: worker.id }, text)} onClose={() => setWriting(false)} />}
      {!writing && (actions.length > 0 || canDiscard || canMessage || worker.pr_url) && (
        <div className="wk-actions">
          {canMessage && <button type="button" className="btn sm outline" aria-label={`Message ${worker.agent_name}`} disabled={Boolean(busy)} onClick={() => setWriting(true)}>Message</button>}
          {onControl && <PauseButtons states={[worker.state]} target={{ worker_id: worker.id }} name={worker.agent_name} busy={busy} onControl={onControl} />}
          {actions.map((a) => {
            const key = `${worker.id}:${a.kind}${a.step ?? ''}`;
            return (
              <button key={key} type="button" className={`btn sm${a.kind === 'stop' ? ' danger' : ' outline'}`} disabled={Boolean(busy)} onClick={() => onAct(a)}>
                {busy === key ? 'Working...' : a.label}
              </button>
            );
          })}
          {canDiscard && (
            <button type="button" className="btn sm outline" disabled={Boolean(busy)} onClick={() => onAct({ kind: 'discard', label: 'Discard' })}>
              {busy === `${worker.id}:discard` ? 'Discarding...' : 'Discard'}
            </button>
          )}
          {worker.pr_url && <PullRequestLink url={worker.pr_url} number={worker.pr_number} />}
        </div>
      )}
    </article>
  );
}
