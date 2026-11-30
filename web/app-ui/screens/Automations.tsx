// Automations: chats waiting to continue after a limit resets, and spending rules.
import { type FormEvent, useCallback, useEffect, useState } from 'react';
import type { DesktopApi, Source } from '../data/source';

type Resume = { session_id: string; agent: string; eligible_after?: string; runs_completed: number; max_runs: number };
type Rule = { id: string; agent?: string | null; max_spend_usd?: number | null; max_turns?: number | null; action: string };

const AGENTS: [string, string][] = [['', 'Any agent'], ['claude-code', 'Claude Code'], ['codex', 'Codex'], ['antigravity', 'Antigravity']];

export function Automations({ source }: { source: Source }) {
  const api = source.desktop;
  if (!api) {
    return <main className="panel page"><div className="page-inner"><h1>Automations</h1><p className="set-desc">Open Gnomcode on your computer to manage spending rules and resume automations.</p></div></main>;
  }
  return <AutomationsBody api={api} />;
}

function AutomationsBody({ api }: { api: DesktopApi }) {
  const [queue, setQueue] = useState<Resume[] | null>(null);
  const [rules, setRules] = useState<Rule[] | null>(null);
  const [queueFailed, setQueueFailed] = useState(false);
  const [rulesFailed, setRulesFailed] = useState(false);
  const [agent, setAgent] = useState('');
  const [spend, setSpend] = useState('');
  const [action, setAction] = useState('Warn');
  const [error, setError] = useState('');

  const load = useCallback(() => {
    api.get<Resume[]>('resume-queue').then((items) => { setQueue(items); setQueueFailed(false); }).catch(() => setQueueFailed(true));
    api.get<Rule[]>('rules').then((items) => { setRules(items); setRulesFailed(false); }).catch(() => setRulesFailed(true));
  }, [api]);
  useEffect(load, [load]);

  const run = (fn: () => Promise<unknown>) => {
    setError('');
    fn().then(load).catch((e: Error) => setError(e.message || 'That did not work.'));
  };

  const addRule = (e: FormEvent) => {
    e.preventDefault();
    if (!spend) return;
    run(() => api.post('rules', { id: `rule-${Date.now()}`, project_id: null, agent: agent || null, max_spend_usd: Number(spend), max_turns: null, action }).then(() => setSpend('')));
  };

  return (
    <main className="panel page" aria-labelledby="auto-title">
      <div className="page-inner">
        <div className="page-head"><h1 id="auto-title">Automations</h1></div>

        <section aria-label="Continue after a limit">
          <h2>Continue after a limit resets</h2>
          {queueFailed && <p className="set-desc" role="status">Could not load the resume queue.</p>}
          {!queueFailed && queue?.length === 0 && <p className="set-desc">Nothing is waiting. When a chat stops at a limit, choose "Continue when it resets" in the chat.</p>}
          {queue && queue.length > 0 && (
            <div className="set-card">
              {queue.map((q) => (
                <div key={q.session_id} className="set-row">
                  <div className="grow"><div>{q.agent}</div><div className="set-desc">{q.eligible_after ? `Continues after ${new Date(q.eligible_after).toLocaleString()}` : 'Waiting for the limit to reset'}</div></div>
                  <button type="button" className="btn outline" onClick={() => run(() => api.post('resume-queue/disarm', { session_id: q.session_id }))}>Cancel</button>
                </div>
              ))}
            </div>
          )}
        </section>

        <section aria-label="Spending rules">
          <h2>Spending rules</h2>
          {rulesFailed && <p className="set-desc" role="status">Could not load spending rules.</p>}
          {!rulesFailed && rules?.length === 0 && <p className="set-desc">No spending rules.</p>}
          <p className="set-desc">Get warned, or stop a chat, when it spends more than you set.</p>
          {rules && rules.length > 0 && (
            <div className="set-card" style={{ marginTop: 12 }}>
              {rules.map((r) => (
                <div key={r.id} className="set-row">
                  <div className="grow"><div>{AGENTS.find(([v]) => v === (r.agent || ''))?.[1] || r.agent} over ${r.max_spend_usd ?? '-'}</div><div className="set-desc">{r.action === 'HardStop' ? 'Stops the chat' : 'Warns you'}</div></div>
                  <button type="button" className="btn outline danger" onClick={() => run(() => api.del(`rules/${encodeURIComponent(r.id)}`))}>Delete</button>
                </div>
              ))}
            </div>
          )}
          <form className="rule-form" onSubmit={addRule}>
            <label className="sr" htmlFor="rule-agent">Agent</label>
            <select id="rule-agent" value={agent} onChange={(e) => setAgent(e.target.value)}>{AGENTS.map(([v, t]) => <option key={v} value={v}>{t}</option>)}</select>
            <label className="sr" htmlFor="rule-spend">Spend limit in dollars</label>
            <span className="money-input">$<input id="rule-spend" type="number" min="1" step="1" placeholder="25" value={spend} onChange={(e) => setSpend(e.target.value)} /></span>
            <label className="sr" htmlFor="rule-action">Then</label>
            <select id="rule-action" value={action} onChange={(e) => setAction(e.target.value)}><option value="Warn">Warn me</option><option value="HardStop">Stop the chat</option></select>
            <button type="submit" className="btn primary" disabled={!spend}>Add rule</button>
          </form>
        </section>
        {(queueFailed || rulesFailed) && <button type="button" className="btn outline" onClick={load}>Retry loading automations</button>}
        {error && <p className="error" role="alert">{error}</p>}
      </div>
    </main>
  );
}
