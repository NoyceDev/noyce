// Automations: chats waiting to continue after a limit resets, and spending rules.
import { Select, SelectOption } from '../ui/Select';
import { type FormEvent, useCallback, useEffect, useState } from 'react';
import type { DesktopApi, Source } from '../data/source';
import { LoadError, LoadingState, SkRows } from '../ui/Skeleton';

type Resume = { session_id: string; agent: string; eligible_after?: string; runs_completed: number; max_runs: number };
type Rule = { id: string; agent?: string | null; max_spend_usd?: number | null; max_turns?: number | null; action: string };
type WorkerRun = { id: string; source_id: string; name: string; repo: string; agent: string; prompt: string; session_id: string; launched: boolean; status: string; error: string | null; created_at: string };

type AutoJob = { id: string; name: string; repo: string; trigger_kind: string; interval_minutes: number; timezone_offset_minutes: number; paused: boolean; cancelled: boolean; next_run_at: string };
type BotConnector = { kind: 'github' | 'linear' | 'slack'; enabled: boolean; authorized_targets: string[]; budget_usd: number; token_valid: boolean; repo?: string; agent?: string; instructions?: string };
type BotTask = { id: string; event_id: string; connector: string; target: string; branch: string; untrusted_summary: string; state: string; spent_usd: number; write_approved: boolean; session_id?: string; run_id?: string; last_error?: string };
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
  const [view, setView] = useState<'overview' | 'jobs' | 'runs' | 'inbox' | 'rules' | 'memory'>('overview');
  const [runs, setRuns] = useState<WorkerRun[]>([]);
  const [runsFailed, setRunsFailed] = useState(false);
  const [workerAgent, setWorkerAgent] = useState('codex');
  const [botRepo, setBotRepo] = useState('');
  const [botInstructions, setBotInstructions] = useState('');
  const [botBudget, setBotBudget] = useState('2');
  const [botTaskText, setBotTaskText] = useState('');
  const [creating, setCreating] = useState(false);
  const [jobsFailed, setJobsFailed] = useState(false);
  const [connectionsFailed, setConnectionsFailed] = useState(false);
  const [memoryFailed, setMemoryFailed] = useState(false);
  const [pending, setPending] = useState(false);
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
    source.command({ type: 'automation_jobs_list' }, 'automation_jobs_list', 5000).then((r) => { setJobs(Array.isArray(r.jobs) ? (r.jobs as AutoJob[]) : []); setJobsFailed(false); }).catch(() => setJobsFailed(true));
    source.command({ type: 'bot_connectors_list' }, 'bot_connectors_list', 5000).then((r) => {
      setConnectionsFailed(false);
      setConnectors(Array.isArray(r.connectors) ? (r.connectors as BotConnector[]) : []);
      setBotTasks(Array.isArray(r.tasks) ? (r.tasks as BotTask[]) : []);
    }).catch(() => setConnectionsFailed(true));
    setMemoryFailed(false);
    source.command({ type: 'bot_memory_get', bot_id: botKind }, 'bot_memory', 5000).then((r) => {
      setBotMemory({
        version: typeof r.version === 'number' ? r.version : 0,
        owner_instructions: typeof r.owner_instructions === 'string' ? r.owner_instructions : '',
        memory_markdown: typeof r.memory_markdown === 'string' ? r.memory_markdown : '',
        retention_days: typeof r.retention_days === 'number' ? r.retention_days : 30,
        provenance: Array.isArray(r.provenance) ? (r.provenance as BotMemoryState['provenance']) : [],
      });
    }).catch(() => setMemoryFailed(true));
  }, [api, source, botKind]);
  useEffect(load, [load]);
  useEffect(() => {
    const configured = connectors.find((item) => item.kind === botKind);
    setBotRepo(configured?.repo ?? ''); setBotInstructions(configured?.instructions ?? '');
    setBotBudget(String(configured?.budget_usd ?? 2));
    setBotTarget(configured?.authorized_targets[0] ?? '');
  }, [botKind, connectors]);
  useEffect(() => {
    let alive = true;
    const refresh = () => source.command({ type: 'automation_runs_list' }, 'automation_runs_list', 5000)
      .then((reply) => { if (alive) { setRuns(Array.isArray(reply.runs) ? reply.runs as WorkerRun[] : []); setRunsFailed(false); } })
      .catch(() => { if (alive) setRunsFailed(true); });
    void refresh();
    const timer = window.setInterval(() => { if (!document.hidden) void refresh(); }, 2000);
    return () => { alive = false; window.clearInterval(timer); };
  }, [source]);
  const activeRun = (id: string) => runs.some((item) => item.source_id === id && !['completed', 'failed', 'stopped'].includes(item.status));

  const run = (fn: () => Promise<unknown>) => {
    setError('');
    if (pending) return;
    setPending(true);
    fn().then(load).catch((e: Error) => setError(e.message || 'That did not work.')).finally(() => setPending(false));
  };

  const addRule = (e: FormEvent) => {
    e.preventDefault();
    if (!Number.isFinite(Number(spend)) || Number(spend) < 1) return;
    run(() => api.post('rules', { id: `rule-${Date.now()}`, project_id: null, agent: agent || null, max_spend_usd: Number(spend), max_turns: null, action }).then(() => setSpend('')));
  };

  const addJob = (e: FormEvent) => {
    e.preventDefault();
    if (!jobName.trim() || !jobRepo.trim() || !jobPrompt.trim()) return;
    if (!Number.isInteger(Number(jobInterval)) || Number(jobInterval) < 5 || Number(jobInterval) > 10080) { setError('Choose an interval between 5 and 10080 minutes.'); return; }
    run(() => source.command({
      type: 'automation_job_create',
      name: jobName.trim(),
      agent: workerAgent,
      repo: jobRepo.trim(),
      trigger_kind: jobTrigger,
      interval_minutes: Number(jobInterval) || 60,
      timezone_offset_minutes: -new Date().getTimezoneOffset(),
      prompt: jobPrompt.trim(),
    }, 'automation_job_created', 5000).then(() => { setJobName(''); setJobPrompt(''); setCreating(false); }));
  };

  return (
    <main className="panel page" aria-labelledby="auto-title">
      <div className="page-inner automation-page">
        <div className="page-head"><div><h1 id="auto-title">Automations</h1><p className="set-desc">Give repeatable work a home. Choose a task, configure its trigger, and review what happens.</p></div></div>
        <nav className="automation-nav" aria-label="Automation sections">
          {([['overview', 'Start here'], ['jobs', 'Recurring tasks'], ['runs', 'Runs & results'], ['inbox', 'Event inbox'], ['rules', 'Limits & recovery'], ['memory', 'Instructions & memory']] as const).map(([id, label]) => <button key={id} type="button" className="btn" aria-pressed={view === id} onClick={() => { setView(id); setError(''); }}>{label}</button>)}
        </nav>
        {view === 'overview' && <section className="automation-start" aria-labelledby="automation-start-title">
          <h2 id="automation-start-title">What would you like to automate?</h2>
          <div className="automation-choices">
            <article><h3>Repeat a project task</h3><p>Choose a project, agent, and prompt. Review each due run, then follow its chat and results.</p><span className="automation-capability">Runs in an isolated agent workspace after approval</span><button type="button" className="btn primary" onClick={() => { setView('jobs'); setCreating(true); }}>Create a recurring task</button></article>
            <article><h3>Handle incoming requests</h3><p>Give a bot a task, or review incoming repository and channel requests in a separate agent session.</p><span className="automation-capability">Local bot workers · optional external event integration</span><button type="button" className="btn" onClick={() => setView('inbox')}>Explore event inbox</button></article>
            <article><h3>Recover from agent limits</h3><p>See chats waiting for a limit reset, or set a spending threshold.</p><span className="automation-capability">Available on this computer</span><button type="button" className="btn" onClick={() => setView('rules')}>Manage limits & recovery</button></article>
          </div>
          <div className="automation-explainer"><h3>How these fit together</h3><ol><li><b>Task:</b> the prompt and project you want an agent to work on.</li><li><b>Trigger:</b> an interval or event that requests the task.</li><li><b>Review:</b> approve supported requests and inspect the associated agent chat.</li></ol><p className="set-desc">Each approved run gets its own agent chat, terminal, and isolated branch. Open Runs & results to review progress and output.</p></div>
        </section>}

        {view === 'runs' && <section aria-label="Automation runs"><h2>Runs &amp; results</h2><p className="set-desc">Review a task before starting it. Once launched, open its chat to see output, approvals, changes, and the agent terminal.</p>
          {runsFailed && <p className="error" role="alert">Could not refresh runs. Previously loaded results may be out of date.</p>}
          {!runsFailed && runs.length === 0 && <p className="automation-empty">No runs yet. Choose Run now on a recurring task, or create a bot task.</p>}
          {runs.slice().reverse().map((item) => <article key={item.id} className="automation-run"><div className="page-head"><h3>{item.name}</h3><span className="automation-capability">{{ awaiting_approval: 'Needs your approval', queued: 'Queued', launching: 'Starting agent', waiting_for_agent: 'Waiting for agent readiness', running: 'Agent working', completed: 'Finished · review result', failed: 'Needs attention', stopping: 'Stop requested · awaiting confirmation', stopped: 'Stopped' }[item.status] ?? item.status}</span></div><p className="set-desc">{item.agent} · {item.repo} · {new Date(item.created_at).toLocaleString()}</p><details><summary className="btn control-disclosure">Review task instructions</summary><pre className="automation-prompt">{item.prompt}</pre></details>
            {item.error && <p className="error" role="status">{item.error}</p>}
            <div className="row-actions">{item.status === 'awaiting_approval' && <button type="button" className="btn primary" disabled={pending} onClick={() => run(() => source.command({ type: 'automation_run_action', id: item.id, action: 'start' }, 'automation_run_updated'))}>Approve &amp; start</button>}
              {item.launched && <a className="btn" href={`#/chat/${encodeURIComponent(item.session_id)}`}>Open agent chat &amp; terminal</a>}
              {!['completed', 'failed', 'stopped'].includes(item.status) && <button type="button" className="btn outline" disabled={pending} onClick={() => run(() => source.command({ type: 'automation_run_action', id: item.id, action: 'stop' }, 'automation_run_updated'))}>{item.status === 'awaiting_approval' ? 'Decline' : 'Stop run'}</button>}
            </div></article>)}
        </section>}
        {view === 'rules' && <>
        <section aria-label="Continue after a limit">
          <h2>Continue after a limit resets</h2>
          <LoadingState
            loading={queue === null}
            error={queueFailed ? 'the desktop did not answer' : ''}
            what="the resume queue"
            onRetry={load}
            skeleton={<SkRows n={2} icon={false} />}
          />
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
          <LoadingState
            loading={rules === null}
            error={rulesFailed ? 'the desktop did not answer' : ''}
            what="spending rules"
            onRetry={load}
            skeleton={<SkRows n={2} icon={false} />}
          />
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
            <label>Agent<Select aria-label="Agent" id="rule-agent" value={agent} onValueChange={setAgent}>{AGENTS.map(([v, t]) => <SelectOption key={v} value={v}>{t}</SelectOption>)}</Select></label>
            <label>Spend limit in dollars<span className="money-input">$<input id="rule-spend" type="number" min="1" step="1" placeholder="25" value={spend} onChange={(e) => setSpend(e.target.value)} /></span></label>
            <label>Then<Select aria-label="Then" id="rule-action" value={action} onValueChange={setAction}><SelectOption value="Warn">Warn me</SelectOption><SelectOption value="HardStop">Stop the chat</SelectOption></Select></label>
            <button type="submit" className="btn primary" disabled={!spend}>Add rule</button>
          </form>
        </section>

        </>}
        {view === 'jobs' && <>
        <section aria-label="Scheduled prompts and repo triggers">
          <div className="page-head"><h2>Recurring tasks</h2><button type="button" className="btn primary" onClick={() => setCreating((value) => !value)}>{creating ? 'Close setup' : 'New task'}</button></div>
          <p className="set-desc">Due intervals create a run for your review. Approve & start launches the selected agent in an isolated worktree, sends the task, and tracks its result. Repository event triggers require an external event integration.</p>
          <LoadingState
            loading={jobs === null}
            error={jobsFailed ? 'the desktop did not answer' : ''}
            what="recurring tasks"
            recovery="Your saved tasks have not been removed. Check that Gnomcode is running, then retry."
            onRetry={load}
            skeleton={<SkRows n={3} icon={false} />}
          />
          {!jobsFailed && jobs?.filter((j) => !j.cancelled).length === 0 && <p className="automation-empty">No recurring tasks yet. Choose New task to save a project, prompt, and trigger.</p>}
          {jobs && jobs.filter((j) => !j.cancelled).length > 0 && (
            <div className="set-card" style={{ marginTop: 12 }}>
              {jobs.filter((j) => !j.cancelled).map((j) => (
                <div key={j.id} className="set-row">
                  <div className="grow">
                    <div>{j.name}</div>
                    <div className="set-desc">{j.repo} · {j.trigger_kind === 'interval' ? `Every ${j.interval_minutes} minutes` : j.trigger_kind === 'pr_check_failed' ? 'When a PR check fails' : 'When a PR opens'} · Next trigger: {new Date(j.next_run_at).toLocaleString()} (UTC{j.timezone_offset_minutes >= 0 ? `+${j.timezone_offset_minutes / 60}` : j.timezone_offset_minutes / 60}) {j.paused ? '· Paused' : ''}</div>
                  </div>
                  <div className="row" style={{ gap: 'var(--s2)' }}>
                    <button type="button" className="btn" disabled={pending || activeRun(j.id)} onClick={() => run(() => source.command({ type: 'automation_job_run', id: j.id }, 'automation_job_triggered', 5000).then(() => setView('runs')))}>Run now</button>
                    <button type="button" className="btn outline" onClick={() => run(() => source.command({ type: 'automation_job_pause', id: j.id, paused: !j.paused }, 'automation_job_updated', 5000))}>{j.paused ? 'Resume' : 'Pause'}</button>
                    <button type="button" className="btn outline danger" onClick={() => run(() => source.command({ type: 'automation_job_cancel', id: j.id }, 'automation_job_cancelled', 5000))}>Cancel</button>
                  </div>
                </div>
              ))}
            </div>
          )}
          <form className="automation-form" aria-label="Create recurring task" onSubmit={addJob} hidden={!creating}>
            <h3>Set up a recurring task</h3>
            <label>Agent<Select aria-label="Task agent" value={workerAgent} onValueChange={setWorkerAgent}>{AGENTS.filter(([id]) => id).map(([id, label]) => <SelectOption key={id} value={id}>{label}</SelectOption>)}</Select></label>
            <label>Task name<input type="text" aria-label="Schedule name" placeholder="Check project health" required value={jobName} onChange={(e) => setJobName(e.target.value)} /></label>
            <label>Project folder<div className="row"><input type="text" aria-label="Repository path" placeholder="Full path to your project" required value={jobRepo} onChange={(e) => setJobRepo(e.target.value)} /><button type="button" className="btn" onClick={() => { void source.chooseFolder().then((folder) => { if (folder) setJobRepo(folder); }).catch((e: Error) => setError(e.message)); }}>Browse</button></div></label>
            <label>When should it be requested?<Select aria-label="Trigger type" value={jobTrigger} onValueChange={setJobTrigger}>
              <SelectOption value="interval">Interval</SelectOption>
              <SelectOption value="pr_check_failed">PR check failed</SelectOption>
              <SelectOption value="pr_opened">PR opened</SelectOption>
            </Select></label>
            <label>Interval in minutes<input type="number" aria-label="Interval minutes" min="5" max="10080" value={jobInterval} onChange={(e) => setJobInterval(e.target.value)} required /></label>
            <label>What should the agent do?<textarea aria-label="Maintenance prompt" rows={4} placeholder="Run the project checks. Summarize failures and propose fixes." required value={jobPrompt} onChange={(e) => setJobPrompt(e.target.value)} /></label><p className="set-desc">Each run asks for approval before starting. Native agent permission prompts still apply. Changes stay in an isolated worktree until you review them.</p>
            <button type="submit" className="btn primary" disabled={pending || !jobName.trim() || !jobRepo.trim() || !jobPrompt.trim()}>Save recurring task</button>
          </form>
        </section>

        </>}
        {view === 'inbox' && <>
        <section aria-label="Connector inbox">
          {connectionsFailed && <LoadError what="connections or incoming tasks" onRetry={load} />}
          {!connectionsFailed && botTasks.length === 0 && <p className="automation-empty">No bot tasks yet. Configure a worker, then give it a task below.</p>}
          <h2>Event inbox</h2>
          <p className="set-desc">Configure a local worker, then give it a task. Each approved task runs in its own agent chat and worktree. Automatic GitHub, Linear, or Slack event delivery needs a separately authenticated integration; this form does not connect an account.</p>
          <form className="automation-form" aria-label="Configure bot worker" onSubmit={(event) => { event.preventDefault(); run(() => source.command({ type: 'bot_connector_save', kind: botKind, enabled: true, authorized_targets: [...new Set([...(connectors.find((item) => item.kind === botKind)?.authorized_targets ?? []), botTarget.trim()])], budget_usd: Number(botBudget), token_valid: connectors.find((item) => item.kind === botKind)?.token_valid ?? false, repo: botRepo.trim(), agent: workerAgent, instructions: botInstructions.trim() }, 'bot_connector_saved')); }}>
            <h3>Set up a bot worker</h3><label>Source<Select aria-label="Connector kind" value={botKind} onValueChange={(nextValue) => setBotKind(nextValue as typeof botKind)}><SelectOption value="github">GitHub</SelectOption><SelectOption value="linear">Linear</SelectOption><SelectOption value="slack">Slack</SelectOption></Select></label>
            <label>Allowed repository or channel<input aria-label="Authorized repo or channel" placeholder="owner/repo or #channel" required value={botTarget} onChange={(event) => setBotTarget(event.target.value)} /></label>
            <label>Local project folder<input aria-label="Bot project folder" placeholder="Full path to a local Git project" required value={botRepo} onChange={(event) => setBotRepo(event.target.value)} /></label>
            <label>Agent<Select aria-label="Bot agent" value={workerAgent} onValueChange={setWorkerAgent}>{AGENTS.filter(([id]) => id).map(([id, label]) => <SelectOption key={id} value={id}>{label}</SelectOption>)}</Select></label>
            <label>Owner instructions<textarea aria-label="Bot task instructions" rows={3} required value={botInstructions} onChange={(event) => setBotInstructions(event.target.value)} placeholder="Investigate the requested change, run checks, and summarize the result. Do not publish changes." /></label>
            <label>Observed spending threshold (API equivalent, USD)<input aria-label="Bot spending threshold" type="number" min="0.01" step="0.01" required value={botBudget} onChange={(event) => setBotBudget(event.target.value)} /></label><p className="set-desc">Stops when observed usage reaches the threshold. Missing or delayed provider usage can cause overshoot; this is not a provider billing cap.</p>
            <button type="submit" className="btn primary" disabled={pending}>Save bot worker</button>
          </form>
          <form className="automation-form" aria-label="Create bot task" onSubmit={(event) => { event.preventDefault(); run(() => source.command({ type: 'bot_task_create', connector: botKind, target: botTarget.trim(), event_id: `manual-${crypto.randomUUID()}`, text: botTaskText.trim() }, 'bot_event_staged').then(() => { setBotTaskText(''); setView('runs'); })); }}><h3>Give this bot a task</h3><label>Task<textarea aria-label="New bot task" required rows={3} value={botTaskText} onChange={(event) => setBotTaskText(event.target.value)} placeholder="Describe the work you want this bot to investigate." /></label><button type="submit" className="btn" disabled={pending || !botTarget.trim()}>Create task for review</button></form>
          {connectors.length > 0 && (
            <div className="set-card" style={{ marginTop: 10 }}>
              {connectors.map((c) => (
                <div key={c.kind} className="set-row">
                  <div className="grow"><div>{c.kind} · ${c.budget_usd.toFixed(2)} cap · {c.repo && c.instructions ? 'Worker configured' : 'Worker setup required'} · {c.token_valid ? 'External intake configured' : 'External intake not connected'}</div><div className="set-desc">{c.authorized_targets.join(', ') || 'No targets'}</div></div>
                </div>
              ))}
            </div>
          )}
          {botTasks.length > 0 && (
            <div className="set-card" style={{ marginTop: 10 }}>
              {botTasks.map((t) => (
                <div key={t.id} className="set-row">
                  <div className="grow"><div>{t.connector}: {t.target} ({t.state})</div><div className="set-desc">{t.untrusted_summary}</div>{t.last_error && <p className="error">{t.last_error}</p>}</div>
                  <div className="row" style={{ gap: 'var(--s2)' }}>
                    <button type="button" className="btn outline" disabled={Boolean(t.run_id)} onClick={() => run(() => source.command({ type: 'bot_task_action', id: t.id, action: 'replay' }, 'bot_task_updated', 5000))}>Reset unbound task</button>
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
        </>}
        {view === 'memory' && <>
        <section aria-label="Bot memory">
          <p className="set-desc">Advanced configuration for incoming event tasks. These instructions do not start a bot or replace instructions in an existing agent chat.</p>
          <label>Connector<Select aria-label="Memory connector" value={botKind} onValueChange={(nextValue) => setBotKind(nextValue as typeof botKind)}><SelectOption value="github">GitHub</SelectOption><SelectOption value="linear">Linear</SelectOption><SelectOption value="slack">Slack</SelectOption></Select></label>
          {memoryFailed && <p role="alert" className="error">Could not load memory. Retry before editing.</p>}
          <h2>Bot instructions &amp; memory ({botKind})</h2>
          <p className="set-desc">Owner-editable instructions and local Markdown memory. External tasks are kept as data and cannot rewrite instructions. v{botMemory.version} · {botMemory.provenance.length} provenance entries</p>
          <div className="set-card" aria-disabled={memoryFailed} style={{ display: 'grid', gap: 8 }}>
            <textarea aria-label="Owner instructions" disabled={memoryFailed} rows={2} placeholder="Owner-only bot instructions" value={botMemory.owner_instructions} onChange={(e) => setBotMemory((m) => ({ ...m, owner_instructions: e.target.value }))} />
            <textarea aria-label="Bot memory markdown" disabled={memoryFailed} rows={3} placeholder="Local Markdown memory" value={botMemory.memory_markdown} onChange={(e) => setBotMemory((m) => ({ ...m, memory_markdown: e.target.value }))} />
            <div className="row" style={{ gap: 'var(--s2)', flexWrap: 'wrap' }}>
              <button type="button" className="btn outline" onClick={() => source.command({ type: 'bot_memory_save', bot_id: botKind, owner_instructions: botMemory.owner_instructions, memory_markdown: botMemory.memory_markdown, diff_only: true }, 'bot_memory_diff', 5000).then((r) => setBotDiff(Array.isArray(r.diff_lines) ? (r.diff_lines as string[]) : [])).catch((e: Error) => setError(e.message))}>Preview diff</button>
              <button type="button" className="btn primary" disabled={memoryFailed || pending} onClick={() => run(() => source.command({ type: 'bot_memory_save', bot_id: botKind, owner_instructions: botMemory.owner_instructions, memory_markdown: botMemory.memory_markdown, expected_version: botMemory.version }, 'bot_memory_saved', 5000).then(() => setBotDiff([])))}>Save memory</button>
              <button type="button" className="btn outline" onClick={() => source.command({ type: 'bot_memory_export', bot_id: botKind }, 'bot_memory_exported', 5000).then((r) => setBotExport(typeof r.markdown === 'string' ? r.markdown : '')).catch((e: Error) => setError(e.message))}>Export</button>
              <button type="button" className="btn outline" onClick={() => run(() => source.command({ type: 'bot_memory_clear', bot_id: botKind }, 'bot_memory_cleared', 5000).then(() => { setBotDiff([]); setBotExport(''); }))}>Clear</button>
              <button type="button" className="btn outline danger" onClick={() => run(() => source.command({ type: 'bot_memory_delete', bot_id: botKind }, 'bot_memory_deleted', 5000).then(() => { setBotDiff([]); setBotExport(''); }))}>Delete bot memory</button>
            </div>
            {botDiff.length > 0 && <pre aria-label="Bot memory diff" className="set-desc">{botDiff.join('\n')}</pre>}
            {botExport && <pre aria-label="Bot memory export" className="set-desc">{botExport}</pre>}
          </div>
        </section>
        </>}
        {(queueFailed || rulesFailed || jobsFailed || connectionsFailed || memoryFailed || runsFailed) && <button type="button" className="btn outline" onClick={load}>Retry loading automations</button>}
        {error && <p className="error" role="alert">{error}</p>}
      </div>
    </main>
  );
}
