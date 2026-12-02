// Automations: chats waiting to continue after a limit resets, and spending rules.
import { type FormEvent, useCallback, useEffect, useState } from 'react';
import type { DesktopApi, Source } from '../data/source';

type Resume = { session_id: string; agent: string; eligible_after?: string; runs_completed: number; max_runs: number };
type Rule = { id: string; agent?: string | null; max_spend_usd?: number | null; max_turns?: number | null; action: string };
type AutoJob = { id: string; name: string; repo: string; trigger_kind: string; interval_minutes: number; timezone_offset_minutes: number; paused: boolean; cancelled: boolean; next_run_at: string };
type BotConnector = { kind: 'github' | 'linear' | 'slack'; enabled: boolean; authorized_targets: string[]; budget_usd: number; token_valid: boolean };
type BotTask = { id: string; event_id: string; connector: string; target: string; branch: string; untrusted_summary: string; state: string; spent_usd: number; write_approved: boolean };
type BotMemoryState = { version: number; owner_instructions: string; memory_markdown: string; retention_days: number; provenance: { timestamp: number; actor: string; summary: string }[] };

const AGENTS: [string, string][] = [['', 'Any agent'], ['claude-code', 'Claude Code'], ['codex', 'Codex'], ['antigravity', 'Antigravity']];

export function Automations({ source }: { source: Source }) {
  const api = source.desktop;
  if (!api) {
    return <main className="panel page"><div className="page-inner"><h1>Automations</h1><p className="set-desc">Open Gnomcode on your computer to manage spending rules and resume automations.</p></div></main>;
  }
  return <AutomationsBody api={api} source={source} />;
}

function AutomationsBody({ api, source }: { api: DesktopApi; source: Source }) {
  const [queue, setQueue] = useState<Resume[] | null>(null);
  const [rules, setRules] = useState<Rule[] | null>(null);
  const [jobs, setJobs] = useState<AutoJob[] | null>(null);
  const [connectors, setConnectors] = useState<BotConnector[]>([]);
  const [botTasks, setBotTasks] = useState<BotTask[]>([]);
  const [botTarget, setBotTarget] = useState('');
  const [botKind, setBotKind] = useState<'github' | 'linear' | 'slack'>('github');
  const [botMemory, setBotMemory] = useState<BotMemoryState>({ version: 0, owner_instructions: '', memory_markdown: '', retention_days: 30, provenance: [] });
  const [botDiff, setBotDiff] = useState<string[]>([]);
  const [botExport, setBotExport] = useState('');
  const [jobName, setJobName] = useState('');
  const [jobRepo, setJobRepo] = useState('');
  const [jobPrompt, setJobPrompt] = useState('');
  const [jobTrigger, setJobTrigger] = useState('interval');
  const [jobInterval, setJobInterval] = useState('60');
  const [queueFailed, setQueueFailed] = useState(false);
  const [rulesFailed, setRulesFailed] = useState(false);
  const [agent, setAgent] = useState('');
  const [spend, setSpend] = useState('');
  const [action, setAction] = useState('Warn');
  const [error, setError] = useState('');

  const load = useCallback(() => {
    api.get<Resume[]>('resume-queue').then((items) => { setQueue(items); setQueueFailed(false); }).catch(() => setQueueFailed(true));
    api.get<Rule[]>('rules').then((items) => { setRules(items); setRulesFailed(false); }).catch(() => setRulesFailed(true));
    source.command({ type: 'automation_jobs_list' }, 'automation_jobs_list', 5000).then((r) => setJobs(Array.isArray(r.jobs) ? (r.jobs as AutoJob[]) : [])).catch(() => setJobs((j) => j ?? []));
    source.command({ type: 'bot_connectors_list' }, 'bot_connectors_list', 5000).then((r) => {
      setConnectors(Array.isArray(r.connectors) ? (r.connectors as BotConnector[]) : []);
      setBotTasks(Array.isArray(r.tasks) ? (r.tasks as BotTask[]) : []);
    }).catch(() => undefined);
    source.command({ type: 'bot_memory_get', bot_id: botKind }, 'bot_memory', 5000).then((r) => {
      setBotMemory({
        version: typeof r.version === 'number' ? r.version : 0,
        owner_instructions: typeof r.owner_instructions === 'string' ? r.owner_instructions : '',
        memory_markdown: typeof r.memory_markdown === 'string' ? r.memory_markdown : '',
        retention_days: typeof r.retention_days === 'number' ? r.retention_days : 30,
        provenance: Array.isArray(r.provenance) ? (r.provenance as BotMemoryState['provenance']) : [],
      });
    }).catch(() => undefined);
  }, [api, source, botKind]);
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

  const addJob = (e: FormEvent) => {
    e.preventDefault();
    if (!jobName.trim() || !jobRepo.trim() || !jobPrompt.trim()) return;
    run(() => source.command({
      type: 'automation_job_create',
      name: jobName.trim(),
      repo: jobRepo.trim(),
      trigger_kind: jobTrigger,
      interval_minutes: Number(jobInterval) || 60,
      timezone_offset_minutes: -new Date().getTimezoneOffset(),
      prompt: jobPrompt.trim(),
    }, 'automation_job_created', 5000).then(() => { setJobName(''); setJobPrompt(''); }));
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

        <section aria-label="Scheduled prompts and repo triggers">
          <h2>Scheduled prompts &amp; repo triggers</h2>
          <p className="set-desc">Recurring maintenance and PR/check polling. Runs require approval and never expand authority.</p>
          {jobs && jobs.filter((j) => !j.cancelled).length > 0 && (
            <div className="set-card" style={{ marginTop: 12 }}>
              {jobs.filter((j) => !j.cancelled).map((j) => (
                <div key={j.id} className="set-row">
                  <div className="grow">
                    <div>{j.name} · {j.trigger_kind}</div>
                    <div className="set-desc">{j.repo} · Next: {new Date(j.next_run_at).toLocaleString()} (UTC{j.timezone_offset_minutes >= 0 ? `+${j.timezone_offset_minutes / 60}` : j.timezone_offset_minutes / 60}) {j.paused ? '· Paused' : ''}</div>
                  </div>
                  <div className="row" style={{ gap: 6 }}>
                    <button type="button" className="btn outline" onClick={() => run(() => source.command({ type: 'automation_job_pause', id: j.id, paused: !j.paused }, 'automation_job_updated', 5000))}>{j.paused ? 'Resume' : 'Pause'}</button>
                    <button type="button" className="btn outline danger" onClick={() => run(() => source.command({ type: 'automation_job_cancel', id: j.id }, 'automation_job_cancelled', 5000))}>Cancel</button>
                  </div>
                </div>
              ))}
            </div>
          )}
          <form className="rule-form" onSubmit={addJob} style={{ flexWrap: 'wrap', gap: 8 }}>
            <input type="text" aria-label="Schedule name" placeholder="Nightly lint" value={jobName} onChange={(e) => setJobName(e.target.value)} />
            <input type="text" aria-label="Repository path" placeholder="/path/to/repo" value={jobRepo} onChange={(e) => setJobRepo(e.target.value)} />
            <select aria-label="Trigger type" value={jobTrigger} onChange={(e) => setJobTrigger(e.target.value)}>
              <option value="interval">Interval</option>
              <option value="pr_check_failed">PR check failed</option>
              <option value="pr_opened">PR opened</option>
            </select>
            <input type="number" aria-label="Interval minutes" min="5" max="10080" value={jobInterval} onChange={(e) => setJobInterval(e.target.value)} style={{ width: 80 }} />
            <input type="text" aria-label="Maintenance prompt" placeholder="Run cargo clippy and summarize" value={jobPrompt} onChange={(e) => setJobPrompt(e.target.value)} style={{ flex: 1, minWidth: 180 }} />
            <button type="submit" className="btn primary" disabled={!jobName.trim() || !jobRepo.trim() || !jobPrompt.trim()}>Add schedule</button>
          </form>
        </section>

        <section aria-label="Connector inbox">
          <h2>Connector inbox (GitHub, Linear, Slack)</h2>
          <p className="set-desc">Opt-in repo/channel intake on this host. External writes require explicit approval.</p>
          <div className="rule-form" style={{ flexWrap: 'wrap', gap: 8 }}>
            <select aria-label="Connector kind" value={botKind} onChange={(e) => setBotKind(e.target.value as 'github' | 'linear' | 'slack')}>
              <option value="github">GitHub</option>
              <option value="linear">Linear</option>
              <option value="slack">Slack</option>
            </select>
            <input type="text" aria-label="Authorized repo or channel" placeholder="owner/repo or #channel" value={botTarget} onChange={(e) => setBotTarget(e.target.value)} style={{ flex: 1, minWidth: 160 }} />
            <button type="button" className="btn primary" disabled={!botTarget.trim()} onClick={() => run(() => source.command({ type: 'bot_connector_save', kind: botKind, enabled: true, authorized_targets: [botTarget.trim()], budget_usd: 2.0, token_valid: true }, 'bot_connector_saved', 5000).then(() => setBotTarget('')))}>Enable connector</button>
          </div>
          {connectors.length > 0 && (
            <div className="set-card" style={{ marginTop: 10 }}>
              {connectors.map((c) => (
                <div key={c.kind} className="set-row">
                  <div className="grow"><div>{c.kind} · ${c.budget_usd.toFixed(2)} cap</div><div className="set-desc">{c.authorized_targets.join(', ') || 'No targets'}</div></div>
                </div>
              ))}
            </div>
          )}
          {botTasks.length > 0 && (
            <div className="set-card" style={{ marginTop: 10 }}>
              {botTasks.map((t) => (
                <div key={t.id} className="set-row">
                  <div className="grow"><div>{t.connector}: {t.target} ({t.state})</div><div className="set-desc">{t.untrusted_summary}</div></div>
                  <div className="row" style={{ gap: 6 }}>
                    <button type="button" className="btn outline" onClick={() => run(() => source.command({ type: 'bot_task_action', id: t.id, action: 'replay' }, 'bot_task_updated', 5000))}>Replay</button>
                    <button type="button" className="btn outline danger" onClick={() => run(() => source.command({ type: 'bot_task_action', id: t.id, action: 'stop' }, 'bot_task_updated', 5000))}>Stop</button>
                    {t.state === 'awaiting_write_approval' && (
                      <button type="button" className="btn primary" onClick={() => run(() => source.command({ type: 'bot_task_action', id: t.id, action: 'approve_write' }, 'bot_task_updated', 5000))}>Approve write</button>
                    )}
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>
        <section aria-label="Bot memory">
          <h2>Bot instructions &amp; memory ({botKind})</h2>
          <p className="set-desc">Owner-editable instructions and local Markdown memory. External tasks are kept as data and cannot rewrite instructions. v{botMemory.version} · {botMemory.provenance.length} provenance entries</p>
          <div className="set-card" style={{ display: 'grid', gap: 8 }}>
            <textarea aria-label="Owner instructions" rows={2} placeholder="Owner-only bot instructions" value={botMemory.owner_instructions} onChange={(e) => setBotMemory((m) => ({ ...m, owner_instructions: e.target.value }))} />
            <textarea aria-label="Bot memory markdown" rows={3} placeholder="Local Markdown memory" value={botMemory.memory_markdown} onChange={(e) => setBotMemory((m) => ({ ...m, memory_markdown: e.target.value }))} />
            <div className="row" style={{ gap: 6, flexWrap: 'wrap' }}>
              <button type="button" className="btn outline" onClick={() => source.command({ type: 'bot_memory_save', bot_id: botKind, owner_instructions: botMemory.owner_instructions, memory_markdown: botMemory.memory_markdown, diff_only: true }, 'bot_memory_diff', 5000).then((r) => setBotDiff(Array.isArray(r.diff_lines) ? (r.diff_lines as string[]) : [])).catch((e: Error) => setError(e.message))}>Preview diff</button>
              <button type="button" className="btn primary" onClick={() => run(() => source.command({ type: 'bot_memory_save', bot_id: botKind, owner_instructions: botMemory.owner_instructions, memory_markdown: botMemory.memory_markdown, expected_version: botMemory.version }, 'bot_memory_saved', 5000).then(() => setBotDiff([])))}>Save memory</button>
              <button type="button" className="btn outline" onClick={() => source.command({ type: 'bot_memory_export', bot_id: botKind }, 'bot_memory_exported', 5000).then((r) => setBotExport(typeof r.markdown === 'string' ? r.markdown : '')).catch((e: Error) => setError(e.message))}>Export</button>
              <button type="button" className="btn outline" onClick={() => run(() => source.command({ type: 'bot_memory_clear', bot_id: botKind }, 'bot_memory_cleared', 5000).then(() => { setBotDiff([]); setBotExport(''); }))}>Clear</button>
              <button type="button" className="btn outline danger" onClick={() => run(() => source.command({ type: 'bot_memory_delete', bot_id: botKind }, 'bot_memory_deleted', 5000).then(() => { setBotDiff([]); setBotExport(''); }))}>Delete bot memory</button>
            </div>
            {botDiff.length > 0 && <pre aria-label="Bot memory diff" className="set-desc">{botDiff.join('\n')}</pre>}
            {botExport && <pre aria-label="Bot memory export" className="set-desc">{botExport}</pre>}
          </div>
        </section>
        {(queueFailed || rulesFailed) && <button type="button" className="btn outline" onClick={load}>Retry loading automations</button>}
        {error && <p className="error" role="alert">{error}</p>}
      </div>
    </main>
  );
}
