// Workers of a lead chat: other CLI agents started in their own worktrees, tracked here.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { Select, SelectOption } from '../ui/Select';
import { useRefreshOnReturn } from '../ui/live';
import {
  STEP_TITLES, actionsFor, agentOptionLabel, elapsedLabel, isActive, limitLabel, stateBadge, stepBadge, summaryLabel,
  type AgentChoice, type Refusal, type Worker, type WorkerAction,
} from '../ui/workers';

const POLL_MS = 3000;

export function WorkersSection({ source, chat, onOpenChat, onToast }: {
  source: Source;
  chat: Chat;
  onOpenChat: (id: string) => void;
  onToast: (message: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [workers, setWorkers] = useState<Worker[] | null>(null);
  const [agents, setAgents] = useState<AgentChoice[]>([]);
  const [autoMerge, setAutoMerge] = useState(false);
  const [failed, setFailed] = useState('');
  const [agent, setAgent] = useState('');
  const [task, setTask] = useState('');
  const [starting, setStarting] = useState(false);
  const [startError, setStartError] = useState('');
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const [busy, setBusy] = useState('');
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const leadId = chat.id;
  const picked = useRef(false);

  const load = useCallback(() => {
    return source.command({ type: 'workers_list', lead_id: leadId }, 'workers_list', 15000)
      .then((r) => {
        setFailed('');
        setWorkers(Array.isArray(r.workers) ? (r.workers as Worker[]) : []);
        const list = Array.isArray(r.agents) ? (r.agents as AgentChoice[]) : [];
        setAgents(list);
        setAutoMerge(Boolean(r.auto_merge));
        if (!picked.current) {
          const first = list.find((a) => a.installed && !a.blocked) ?? list.find((a) => a.installed);
          if (first) { setAgent(first.id); picked.current = true; }
        }
      })
      .catch((e: Error) => setFailed(e.message || 'Gnomcode did not answer.'));
  }, [source, leadId]);

  useEffect(() => { picked.current = false; setWorkers(null); setRefusal(null); setNote(null); void load(); }, [load]);
  useEffect(() => {
    const timer = window.setInterval(() => void load(), POLL_MS);
    return () => window.clearInterval(timer);
  }, [load]);
  useRefreshOnReturn(() => void load());
  const anyActive = (workers || []).some((w) => isActive(w.state));
  useEffect(() => {
    if (!anyActive) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [anyActive]);

  const report = (ok: boolean, text: string) => { setNote({ ok, text }); onToast(text); };

  const start = (agentId: string) => {
    if (!agentId || !task.trim()) return;
    setStarting(true); setStartError(''); setRefusal(null);
    void source.command({ type: 'workers_start', lead_id: leadId, agent: agentId, task: task.trim() }, 'workers_start', 60000)
      .then((r) => {
        if (r.ok === false && r.refused) { setRefusal(r.refused as Refusal); return; }
        setTask('');
        setOpen(true);
        report(true, 'Worker started in its own worktree.');
        return load();
      })
      .catch((e: Error) => setStartError(e.message))
      .finally(() => setStarting(false));
  };

  const act = (worker: Worker, action: WorkerAction) => {
    if (action.kind === 'chat') { onOpenChat(worker.session_id); return; }
    const key = `${worker.id}:${action.kind}${action.step ?? ''}`;
    setBusy(key);
    const request: Record<string, unknown> =
      action.kind === 'stop' ? { type: 'workers_stop', id: worker.id }
        : action.kind === 'retry' ? { type: 'workers_retry', id: worker.id }
          : { type: 'workers_step', id: worker.id, step: action.step };
    void source.command(request, request.type as string, 60000)
      .then((r) => {
        if (r.ok === false && r.refused) { setRefusal(r.refused as Refusal); return; }
        report(true, action.kind === 'stop' ? 'Worker stopped.' : action.kind === 'retry' ? 'Started a fresh worker on the same task.' : `${action.label} started.`);
        return load();
      })
      .catch((e: Error) => report(false, e.message))
      .finally(() => setBusy(''));
  };

  const toggleAuto = (enabled: boolean) => {
    setAutoMerge(enabled);
    void source.command({ type: 'workers_auto_merge', lead_id: leadId, enabled }, 'workers_auto_merge', 15000)
      .catch((e: Error) => { setAutoMerge(!enabled); report(false, e.message); });
  };

  const selected = agents.find((a) => a.id === agent);
  const list = workers || [];
  return (
    <div className="wk" data-state={failed ? 'error' : undefined}>
      <button type="button" className="ov-row" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        <Icon name="terminal" />
        <span className="grow">Workers</span>
        <span className="meta">{failed ? 'Unavailable' : workers === null ? '' : summaryLabel(list)}</span>
      </button>
      {open && (
        <div className="wk-body">
          {failed && (
            <div className="wk-explain" role="alert">
              <strong>Could not load workers.</strong>
              <span>{failed}</span>
              <span className="faint">Gnomcode keeps worker state on the desktop. Make sure the desktop app is running, then reopen this list.</span>
            </div>
          )}
          <form className="wk-form" onSubmit={(e) => { e.preventDefault(); start(agent); }}>
            <label className="wk-label" htmlFor="wk-agent">Run on</label>
            <Select id="wk-agent" aria-label="Worker agent" value={agent} onValueChange={(v) => { setAgent(v); setRefusal(null); }}>
              {agents.map((a) => <SelectOption key={a.id} value={a.id} disabled={!a.installed}>{agentOptionLabel(a)}</SelectOption>)}
            </Select>
            <label className="wk-label" htmlFor="wk-task">Task</label>
            <textarea id="wk-task" className="wk-task" rows={3} maxLength={4000} placeholder="What should this worker do? It gets its own branch and cannot touch your checkout." value={task} onChange={(e) => setTask(e.target.value)} />
            {selected?.blocked && !refusal && <p className="wk-hint" role="status">{selected.name} is at {Math.round(selected.used_pct ?? 0)}% of its limit, past your {Math.round(selected.stop_pct)}% stop. Starting it will be refused.</p>}
            {startError && <div className="wk-explain" role="alert"><strong>The worker was not started.</strong><span>{startError}</span></div>}
            {refusal && (
              <div className="wk-explain" role="alert">
                <strong>Not started: over the stop threshold.</strong>
                <span>{refusal.message}</span>
                {refusal.alternatives.length > 0 && (
                  <span className="wk-alt">
                    {refusal.alternatives.map((alt) => (
                      <button key={alt.agent} type="button" className="btn sm outline" disabled={starting} onClick={() => { setAgent(alt.agent); start(alt.agent); }}>
                        Use {agents.find((a) => a.id === alt.agent)?.name ?? alt.agent} ({Math.round(alt.used_pct)}% used)
                      </button>
                    ))}
                  </span>
                )}
              </div>
            )}
            <div className="wk-actions">
              <button type="submit" className="btn primary" disabled={starting || !agent || !task.trim()}>{starting ? 'Starting...' : 'Start worker'}</button>
              <span className="wk-switch">
                <button type="button" role="switch" aria-checked={autoMerge} aria-label="Merge finished workers automatically" className="switch" onClick={() => toggleAuto(!autoMerge)}><span /></button>
                <span className="faint">Auto-merge for this chat</span>
              </span>
            </div>
          </form>
          {note && <p className={note.ok ? 'wk-hint' : 'error'} role={note.ok ? 'status' : 'alert'}>{note.text}</p>}
          {workers !== null && list.length === 0 && !failed && <p className="ov-empty">No workers yet. Describe a task above and pick an agent to start one.</p>}
          {list.map((w) => <WorkerCard key={w.id} worker={w} now={now} busy={busy} onAct={(a) => act(w, a)} />)}
        </div>
      )}
    </div>
  );
}

function WorkerCard({ worker, now, busy, onAct }: { worker: Worker; now: number; busy: string; onAct: (a: WorkerAction) => void }) {
  const badge = stateBadge(worker.state);
  const actions = actionsFor(worker);
  return (
    <article className="wk-card" data-state={worker.state} aria-label={`${worker.agent_name} worker`}>
      <header className="wk-head">
        <strong className="grow ellipsis">{worker.agent_name}</strong>
        <span className="wk-badge" data-tone={badge.tone}>{badge.label}</span>
        <span className="meta" title="Time since it started">{elapsedLabel(worker, now)}</span>
      </header>
      <p className="wk-task-text">{worker.task}</p>
      <dl className="wk-facts">
        <div><dt>Branch</dt><dd className="ellipsis" title={`${worker.branch} from ${worker.base_branch}`}>{worker.branch}</dd></div>
        <div><dt>Worktree</dt><dd className="ellipsis" title={worker.worktree_path}>{worker.worktree_path}</dd></div>
        <div><dt>Limit</dt><dd>{limitLabel(worker.limit_used_pct)}</dd></div>
      </dl>
      {worker.last_line && !worker.error && <p className="wk-line" title="Last output line">{worker.last_line}</p>}
      {worker.state === 'stalled' && <div className="wk-explain" role="status"><strong>No new output for a while.</strong><span>The agent is still running but has been silent longer than your stall time.</span><span className="faint">Open its chat to see if it is waiting for you. Stop it, or Retry for a fresh start, if it is stuck.</span></div>}
      {worker.error && <div className="wk-explain" role="alert"><strong>{worker.state === 'failed' ? 'The worker did not finish.' : 'Problem'}</strong><span>{worker.error}</span></div>}
      {worker.report && (
        <details className="wk-report">
          <summary>Final report</summary>
          <pre>{worker.report}</pre>
        </details>
      )}
      {worker.state === 'finished' && (
        <ol className="wk-steps" aria-label="After it finished">
          {worker.steps.map((s) => {
            const sb = stepBadge(s.state);
            return (
              <li key={s.name} data-state={s.state}>
                <span className="wk-step-name">{STEP_TITLES[s.name]}</span>
                <span className="wk-badge" data-tone={sb.tone}>{sb.label}</span>
                {s.detail && <span className="wk-step-detail">{s.detail}</span>}
              </li>
            );
          })}
        </ol>
      )}
      <div className="wk-actions">
        {actions.map((a) => {
          const key = `${worker.id}:${a.kind}${a.step ?? ''}`;
          return (
            <button key={key} type="button" className={`btn sm${a.kind === 'stop' ? ' danger' : ' outline'}`} disabled={Boolean(busy)} onClick={() => onAct(a)}>
              {busy === key ? 'Working...' : a.label}
            </button>
          );
        })}
        {worker.pr_url && <a className="btn sm" href={worker.pr_url} target="_blank" rel="noreferrer">View PR{worker.pr_number ? ` #${worker.pr_number}` : ''}</a>}
      </div>
    </article>
  );
}

/** Shown in a worker's own chat: which lead started it, with a way back. */
export function WorkerOfBanner({ source, chat, onOpenChat }: { source: Source; chat: Chat; onOpenChat: (id: string) => void }) {
  const [lead, setLead] = useState<{ id: string; title: string } | null>(null);
  useEffect(() => {
    let live = true;
    setLead(null);
    void source.command({ type: 'workers_of', session_id: chat.hostedId || chat.id }, 'workers_of', 10000)
      .then(async (r) => {
        const of = r.worker_of as { lead_id: string } | null;
        if (!of || !live) return;
        const title = await source.chats().then((all) => all.find((c) => c.id === of.lead_id)?.title).catch(() => undefined);
        if (live) setLead({ id: of.lead_id, title: title || 'the lead chat' });
      })
      .catch(() => undefined);
    return () => { live = false; };
  }, [source, chat.id, chat.hostedId]);
  if (!lead) return null;
  return (
    <section className="chat-lineage" aria-label="Lead chat">
      <div className="grow"><div className="ov-label">Worker of</div><strong>{lead.title}</strong></div>
      <button type="button" className="btn sm" onClick={() => onOpenChat(lead.id)}>Open lead chat</button>
    </section>
  );
}
