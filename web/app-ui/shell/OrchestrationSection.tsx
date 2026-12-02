import { Select, SelectOption } from '../ui/Select';
import { useCallback, useEffect, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { LoadError, LoadingState, SkRows } from '../ui/Skeleton';

interface WorkerNode {
  id: string;
  label: string;
  agent: string;
  prompt: string;
  depends_on: string[];
  worktree_branch?: string | null;
  session_id?: string | null;
  status: 'pending' | 'running' | 'completed' | 'failed' | 'cancelled' | 'skipped';
  dispatched: boolean;
  output_summary?: string | null;
  provenance?: string | null;
  error?: string | null;
}

interface OrchestrationPlan {
  id: string;
  title: string;
  repo_path: string;
  max_concurrency: number;
  budget_usd?: number | null;
  spent_usd: number;
  state: 'draft' | 'running' | 'paused_quota' | 'cancelled' | 'completed' | 'partial_failed';
  workers: WorkerNode[];
}

export function OrchestrationSection({ source, chat, onOpenChat, onToast }: {
  source: Source;
  chat: Chat;
  onOpenChat: (id: string) => void;
  onToast: (message: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [plans, setPlans] = useState<OrchestrationPlan[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [title, setTitle] = useState('');
  const [workerPrompt, setWorkerPrompt] = useState('');
  const [workerAgent, setWorkerAgent] = useState<'claude-code' | 'codex'>('claude-code');
  const [concurrency, setConcurrency] = useState(2);
  const [creating, setCreating] = useState(false);

  const loadPlans = useCallback(() => {
    setLoading(true);
    setError('');
    source.command({ type: 'orchestration_list' }, 'orchestration_list', 10000)
      .then((reply) => {
        setPlans(Array.isArray(reply.plans) ? (reply.plans as OrchestrationPlan[]) : []);
      })
      .catch((cause) => {
        setError(cause instanceof Error ? cause.message : 'Could not load orchestration plans');
        setPlans((prev) => prev ?? []);
      })
      .finally(() => setLoading(false));
  }, [source]);

  useEffect(() => {
    if (open) loadPlans();
  }, [open, loadPlans]);

  const createPlan = async (): Promise<boolean> => {
    if (!title.trim() || !workerPrompt.trim()) return false;
    setCreating(true);
    setError('');
    try {
      const reply = await source.command({
        type: 'orchestration_create',
        title: title.trim(),
        repo_path: chat.workspace || '',
        session_id: chat.id,
        max_concurrency: concurrency,
        workers: [
          { id: 'w1', label: 'Worker 1', agent: workerAgent, prompt: workerPrompt.trim() },
        ],
      }, 'orchestration_ack', 10000);
      const created = reply.plan as OrchestrationPlan | undefined;
      if (created) setPlans((prev) => [...(prev || []), created]);
      setTitle('');
      setWorkerPrompt('');
      onToast('Orchestration plan drafted');
      return true;
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not create plan');
      return false;
    } finally {
      setCreating(false);
    }
  };

  const runPlan = async (planId: string) => {
    setError('');
    try {
      const reply = await source.command({ type: 'orchestration_run', plan_id: planId }, 'orchestration_ack', 15000);
      const updated = reply.plan as OrchestrationPlan | undefined;
      if (updated) setPlans((prev) => (prev || []).map((p) => (p.id === updated.id ? updated : p)));
      if (typeof reply.paused_reason === 'string') setError(reply.paused_reason);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not run plan');
    }
  };

  const cancelPlan = async (planId: string) => {
    setError('');
    try {
      const reply = await source.command({ type: 'orchestration_cancel', plan_id: planId }, 'orchestration_ack', 10000);
      const updated = reply.plan as OrchestrationPlan | undefined;
      if (updated) setPlans((prev) => (prev || []).map((p) => (p.id === updated.id ? updated : p)));
      onToast('Orchestration cancelled');
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not cancel plan');
    }
  };

  return (
    <div>
      <button type="button" className="ov-row" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        <Icon name="compare" /><span className="grow">Orchestration</span>
        <span className="meta">{plans ? `${plans.length}` : ''}</span>
      </button>
      {open && (
        <div style={{ display: 'grid', gap: 8, padding: '6px 4px 10px' }}>
          {error && plans !== null && <LoadError what="orchestration plans" reason={error} onRetry={loadPlans} compact />}
          <div style={{ display: 'grid', gap: 'var(--s2)', border: '1px solid var(--border)', borderRadius: 8, padding: 8 }}>
            <input type="text" aria-label="Plan title" placeholder="Plan title..." value={title} onChange={(e) => setTitle(e.target.value)} disabled={creating} />
            <input type="text" aria-label="Worker prompt" placeholder="Worker prompt..." value={workerPrompt} onChange={(e) => setWorkerPrompt(e.target.value)} disabled={creating} />
            <div className="row" style={{ gap: 'var(--s2)', flexWrap: 'wrap' }}>
              <Select aria-label="Worker agent" value={workerAgent} onValueChange={(nextValue) => setWorkerAgent(nextValue as 'claude-code' | 'codex')} disabled={creating}>
                <SelectOption value="claude-code">Claude Code</SelectOption>
                <SelectOption value="codex">Codex</SelectOption>
              </Select>
              <Select aria-label="Max concurrency" value={concurrency} onValueChange={(nextValue) => setConcurrency(Number(nextValue))} disabled={creating}>
                <SelectOption value={1}>1 concurrent</SelectOption>
                <SelectOption value={2}>2 concurrent</SelectOption>
                <SelectOption value={4}>4 concurrent</SelectOption>
              </Select>
              <button type="button" className="btn sm" disabled={creating || !title.trim() || !workerPrompt.trim()} onClick={() => { void createPlan(); }}>
                Draft plan
              </button>
            </div>
          </div>
          <LoadingState
            loading={loading && plans === null}
            error={plans === null ? error : undefined}
            what="orchestration plans"
            onRetry={loadPlans}
            compact
            skeleton={<SkRows n={2} />}
          />
          {!loading && plans && plans.length === 0 && <p className="ov-empty">No orchestration plans yet.</p>}
          {plans && plans.map((plan) => (
            <div key={plan.id} style={{ border: '1px solid var(--border)', borderRadius: 8, padding: 8, display: 'grid', gap: 'var(--s2)' }}>
              <div className="row" style={{ gap: 'var(--s2)', alignItems: 'center' }}>
                <strong className="grow ellipsis">{plan.title}</strong>
                <span className="meta">{plan.state}</span>
              </div>
              <div style={{ display: 'grid', gap: 4 }}>
                {plan.workers.map((w) => (
                  <div key={w.id} style={{ fontSize: '0.85em', display: 'grid', gap: 2 }}>
                    <div className="row" style={{ gap: 'var(--s2)', alignItems: 'center' }}>
                      <span className="ellipsis">{w.label} ({w.agent})</span>
                      <span className="meta">{w.status}</span>
                      {w.session_id && (
                        <button type="button" className="btn sm" onClick={() => onOpenChat(w.session_id!)}>Open</button>
                      )}
                    </div>
                    {w.provenance && <span className="faint small">{w.provenance}</span>}
                    {w.output_summary && <span className="faint small">Untrusted output: {w.output_summary}</span>}
                    {w.error && <span className="error small">{w.error}</span>}
                  </div>
                ))}
              </div>
              <div className="row" style={{ gap: 'var(--s2)' }}>
                {(plan.state === 'draft' || plan.state === 'paused_quota' || plan.state === 'running') && (
                  <button type="button" className="btn sm" onClick={() => { void runPlan(plan.id); }}>
                    {plan.state === 'draft' ? 'Run' : 'Resume'}
                  </button>
                )}
                {(plan.state === 'draft' || plan.state === 'running' || plan.state === 'paused_quota') && (
                  <button type="button" className="btn sm" onClick={() => { void cancelPlan(plan.id); }}>Cancel</button>
                )}
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
