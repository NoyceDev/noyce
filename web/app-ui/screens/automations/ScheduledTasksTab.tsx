// Automations > Scheduled tasks: tasks the owner writes once and an agent runs on a schedule.
import { EmptyState } from '../../ui/Primitives';
import { Icon } from '../../ui/Icon';
import { useListDetail } from '../../ui/list-detail';
import { type FormEvent, useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import type { Model, Source } from '../../data/source';
import { useDataChanged } from '../../data/changes';
import { Select, SelectOption } from '../../ui/Select';
import { LoadingState, SkRows } from '../../ui/Skeleton';
import { Switch } from '../Settings';
import { openProjectTrust } from '../../ui/ProjectTrust';
import { isRemoteProject } from '../../data/new-chat-place';
import { originOfWorkspace } from '../../data/limits-origin';
import { RunsOnSelect, useSshMachines } from '../../ui/RunsOn';
import {
  type CliProfile, type FieldErrors, type FormState, type Job, type Run, type TerminalCli, TIMEOUTS, type Trust, type When,
  agentLabel, automationAgentOptions, defaultForm, describeSchedule, formFromJob, formatWhen, isPullRequestWhen, lastRunByTask,
  missingSummary, previewNextRun, runActive, runView, skipText, toRequest, trustLine, usesAgentDefaults, validate,
} from './scheduleForm';
import { useTransientNotice } from '../../ui/live';
import { Toast } from '../../ui/Toast';

const WHEN_OPTIONS: [When, string][] = [
  ['every', 'Every'],
  ['daily', 'Every day'],
  ['weekdays', 'Every weekday'],
  ['pr_opened', 'When a pull request opens'],
  ['pr_check_failed', 'When checks fail on a pull request'],
  ['pr_review_requested', 'When someone asks for your review'],
];

const DOCS = 'https://noyce.dev/docs/automations';

export function ScheduledTasksTab({ source, runs, cliProfiles = [], onShowRuns }: { source: Source; runs: Run[]; cliProfiles?: CliProfile[]; onShowRuns: () => void }) {
  const [jobs, setJobs] = useState<Job[] | null>(null);
  const [loadError, setLoadError] = useState('');
  const [editing, setEditing] = useState<'new' | string | null>(null);
  const [form, setForm] = useState<FormState>(defaultForm);
  const [touched, setTouched] = useState<Partial<Record<keyof FieldErrors, boolean>>>({});
  const [busy, setBusy] = useState('');
  const [problem, setProblem] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;
  const [formError, setFormError] = useState('');
  const [githubReady, setGithubReady] = useState(false);
  const [folders, setFolders] = useState<string[]>([]);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [trust, setTrust] = useState<Trust | null>(null);
  // Plain words when Antigravity has no command sandbox where the project is (empty otherwise).
  const [agySandbox, setAgySandbox] = useState('');
  const [plainFolder, setPlainFolder] = useState(false);
  const [models, setModels] = useState<Model[]>([]);
  const [installedClis, setInstalledClis] = useState<TerminalCli[]>([]);
  const [now, setNow] = useState(() => new Date());
  const machines = useSshMachines(source);
  const machine = machines.find((m) => m.id === form.machine) ?? null;
  const repoOrigin = form.machine ? '' : originOfWorkspace(form.repo.trim());
  useEffect(() => {
    let alive = true;
    source.command({ type: 'generic_clis', ...(repoOrigin ? { origin: repoOrigin } : {}) }, 'generic_clis', 5000)
      .then((reply) => {
        if (!alive) return;
        const raw = Array.isArray(reply.clis) ? reply.clis : [];
        setInstalledClis(raw as TerminalCli[]);
      })
      .catch(() => { if (alive) setInstalledClis([]); });
    return () => { alive = false; };
  }, [source, repoOrigin]);
  const agentOptions = useMemo(
    () => automationAgentOptions({ machineAgents: machine ? machine.agents : null, installedClis, cliProfiles, currentAgent: form.agent }),
    [machine, installedClis, cliProfiles, form.agent],
  );

  const load = useCallback(() => {
    setLoadError('');
    source.command({ type: 'automation_jobs_list' }, 'automation_jobs_list', 8000)
      .then((reply) => setJobs(Array.isArray(reply.jobs) ? (reply.jobs as Job[]) : []))
      .catch((e: Error) => setLoadError(e.message || 'the desktop did not answer'));
  }, [source]);
  useEffect(load, [load]);
  // A task saved, paused or deleted in another window or on the phone shows here at once.
  useDataChanged(source, ['automations'], load);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(new Date()), 30_000);
    return () => window.clearInterval(timer);
  }, []);
  useEffect(() => {
    // Pull request triggers poll GitHub with the sign-in Noyce already has (a saved token or gh).
    source.desktop?.get<{ github?: { gh_signed_in?: boolean; token_saved?: boolean } }>('bots/setup')
      .then((setup) => setGithubReady(Boolean(setup.github?.gh_signed_in || setup.github?.token_saved)))
      .catch(() => setGithubReady(false));
    // Scheduled tasks run on this computer: folders on SSH machines are not offered.
    source.projects().then((items) => setFolders(items.filter((p) => !p.archived && !isRemoteProject(p)).map((p) => p.folder))).catch(() => setFolders([]));
    source.models().then(setModels).catch(() => setModels([]));
  }, [source]);

  useEffect(() => {
    // The project's trust setting, so the form can say what a run may do on its own.
    const repo = form.repo.trim();
    // A folder on an SSH machine has no trust setting here to read.
    if (!editing || !repo || form.machine) { setTrust(null); setAgySandbox(''); setPlainFolder(false); return undefined; }
    const timer = window.setTimeout(() => {
      source.command({ type: 'project_trust_get', repo }, 'project_trust', 5000)
        .then((reply) => {
          setTrust(['ask', 'edits', 'full'].includes(String(reply.trust)) ? (reply.trust as Trust) : null);
          setAgySandbox(typeof reply.agy_sandbox === 'string' ? reply.agy_sandbox : '');
          setPlainFolder(reply.plain_folder === true);
        })
        .catch(() => { setTrust(null); setAgySandbox(''); setPlainFolder(false); });
    }, 400);
    // The trust dialog says when a level changes, so the line follows at once.
    const changed = (event: Event) => {
      const detail = (event as CustomEvent<{ folder?: string; level?: string }>).detail;
      if (detail?.folder === repo && ['ask', 'edits', 'full'].includes(String(detail.level))) setTrust(detail.level as Trust);
    };
    window.addEventListener('noyce:project-trust-changed', changed);
    return () => { window.clearTimeout(timer); window.removeEventListener('noyce:project-trust-changed', changed); };
  }, [source, form.repo, form.machine, editing]);
  const line = trustLine(trust, form.agent);
  const customDefaults = usesAgentDefaults(form.agent);
  const isCliProfile = form.agent.startsWith('cli:');

  const live = (jobs ?? []).filter((job) => !job.cancelled);
  const agentModels = useMemo(() => models.filter((m) => m.agent === form.agent), [models, form.agent]);
  const lastRuns = useMemo(() => lastRunByTask(runs), [runs]);
  const errors = validate(form, githubReady);
  const invalid = Object.keys(errors).length > 0;
  const show = (field: keyof FieldErrors) => (touched[field] ? errors[field] : undefined);

  const open = (job?: Job) => {
    setForm(job ? formFromJob(job) : defaultForm());
    setTouched({});
    setFormError('');
    setProblem(''); say('');
    setEditing(job ? job.id : 'new');
  };
  const close = () => { setEditing(null); setFormError(''); };
  const set = <K extends keyof FormState>(key: K, value: FormState[K]) => setForm((f) => ({ ...f, [key]: value }));

  const act = (key: string, request: Record<string, unknown>, reply: string, done: (r: Record<string, unknown>) => string) => {
    if (busy) return;
    setBusy(key);
    setProblem(''); say('');
    source.command(request, reply, 10000)
      .then((r) => { say(done(r)); load(); })
      .catch((e: Error) => setProblem(`${e.message || 'The desktop did not answer'}. Check that Noyce is running, then try again.`))
      .finally(() => setBusy(''));
  };

  const save = (event: FormEvent) => {
    event.preventDefault();
    setTouched({ name: true, repo: true, prompt: true, every: true, time: true, when: true });
    if (invalid || busy) return;
    setBusy('save');
    setFormError('');
    const update = editing && editing !== 'new';
    source.command({ ...toRequest(form, -new Date().getTimezoneOffset()), type: update ? 'automation_job_update' : 'automation_job_create', id: update ? editing : undefined }, update ? 'automation_job_updated' : 'automation_job_created', 10000)
      .then(() => { say(update ? `Saved changes to “${form.name.trim()}”.` : `Saved “${form.name.trim()}”. It runs on its own from now on.`); close(); load(); })
      .catch((e: Error) => setFormError(`Could not save: ${e.message || 'the desktop did not answer'}. ${/folder|name|time|gap|limit|agent|instructions/i.test(e.message) ? 'Change that, then save again.' : 'Check that Noyce is running, then try again.'}`))
      .finally(() => setBusy(''));
  };

  const browse = () => {
    source.chooseFolder().then((folder) => { if (folder) { set('repo', folder); setTouched((t) => ({ ...t, repo: true })); } })
      .catch((e: Error) => setFormError(`Could not open the folder picker: ${e.message}. Type the folder path instead.`));
  };

  // A machine's runs start in its project folder there, as a chat started on it does.
  const pickMachine = (id: string) => {
    const on = machines.find((m) => m.id === id);
    setForm((f) => ({
      ...f,
      machine: id,
      repo: on ? on.folder || '' : (f.machine ? '' : f.repo),
      agent: on && !f.agent.startsWith('cli:') && !on.agents.includes(f.agent) ? (on.agents[0] ?? f.agent) : f.agent,
      model: on && !f.agent.startsWith('cli:') && !on.agents.includes(f.agent) ? '' : f.model,
    }));
  };

  const preview = previewNextRun(form, now);
  const formOpen = editing !== null;
  const formRef = useRef<HTMLDivElement>(null);
  useEffect(() => { if (formOpen) formRef.current?.scrollIntoView({ block: 'start' }); }, [formOpen]);

  const [selectedId, setSelectedId] = useState<string | null>(null);
  const selectedJob = live.find((j) => j.id === selectedId) ?? live[0] ?? null;
  const detail = useListDetail(selectedJob?.id ?? null);
  const activeCount = live.filter((j) => !j.paused).length;
  const nextJob = live.filter((j) => !j.paused && j.trigger_kind === 'interval' && j.next_run_at).sort((a, b) => Date.parse(a.next_run_at) - Date.parse(b.next_run_at))[0];
  const needsApprovalCount = runs.filter((r) => r.status === 'awaiting_approval').length;
  const recentRuns = runs.filter((r) => Date.now() - Date.parse(r.created_at) < 86_400_000);
  const passed24h = recentRuns.filter((r) => runView(r).tone === 'done').length;
  const failed24h = recentRuns.filter((r) => runView(r).tone === 'failed').length;

  return (
    <section className="op-page" aria-labelledby="sched-title">
      <div className="op-spec aligned-360" aria-label="Scheduled tasks summary">
        <div className="op-spec-cell"><span className="op-spec-label">Active tasks</span><span className="op-spec-val">{activeCount} <span className="op-spec-sub">of {live.length} enabled</span></span></div>
        <div className="op-spec-cell"><span className="op-spec-label">Next scheduled run</span><span className="op-spec-val">{nextJob ? formatWhen(new Date(nextJob.next_run_at), now) : '-'} <span className="op-spec-sub">{nextJob ? nextJob.name : 'no upcoming run'}</span></span></div>
        <div className="op-spec-cell"><span className="op-spec-label">Needs approval</span><span className={`op-spec-val${needsApprovalCount > 0 ? ' warn' : ''}`}>{needsApprovalCount} <span className="op-spec-sub">{needsApprovalCount === 1 ? 'run waiting' : 'runs waiting'}</span></span></div>
        <div className="op-spec-cell" style={{ flexFlow: 'row wrap', alignItems: 'center', justifyContent: 'space-between', gap: 12 }}>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 3 }}>
            <span className="op-spec-label">Last 24 hours</span>
            <span className="op-spec-val">{passed24h} <span className="op-spec-sub">passed{failed24h > 0 ? ` · ${failed24h} failed` : ''}</span></span>
          </div>
          {!formOpen && <button type="button" className="btn sm primary" onClick={() => open()}>New task</button>}
        </div>
      </div>

      {problem && <div className="op-attention-bar" role="alert"><span className="op-attention-msg">{problem}</span></div>}
      <Toast of={toast} />

      {formOpen && (
        <div ref={formRef} className="op-form">
        <form className="auto-form" aria-labelledby="sched-form-title" onSubmit={save} noValidate>
          <h3 id="sched-form-title">{editing === 'new' ? 'New scheduled task' : 'Edit scheduled task'}</h3>

          <fieldset className="auto-form-section">
            <legend>What</legend>
            <Field label="Task name" error={show('name')}>
              {(id, described) => <input id={id} aria-describedby={described} aria-invalid={Boolean(show('name'))} type="text" placeholder="Morning test run" value={form.name} onChange={(e) => set('name', e.target.value)} onBlur={() => setTouched((t) => ({ ...t, name: true }))} />}
            </Field>
            <div className="auto-pair">
              <Field label="Agent">
                {(id) => <Select id={id} aria-label="Agent" value={form.agent} onValueChange={(v) => setForm((f) => ({ ...f, agent: v, model: '' }))}>{agentOptions.map(([agentId, label]) => <SelectOption key={agentId} value={agentId}>{label}</SelectOption>)}</Select>}
              </Field>
              {!isCliProfile && (
                <Field label="Model">
                  {(id) => (
                    <Select id={id} aria-label="Model" value={form.model} onValueChange={(v) => set('model', v)}>
                      <SelectOption value="">Default (agent&apos;s own)</SelectOption>
                      {form.model && !agentModels.some((m) => m.id === form.model) && <SelectOption value={form.model}>{form.model}</SelectOption>}
                      {agentModels.map((m) => <SelectOption key={m.id} value={m.id}>{m.name}</SelectOption>)}
                    </Select>
                  )}
                </Field>
              )}
            </div>
            <Field label="What should the agent do?" hint="Write it like a message to the agent. It gets exactly this text each run." error={show('prompt')}>
              {(id, described) => <textarea id={id} aria-describedby={described} aria-invalid={Boolean(show('prompt'))} rows={6} placeholder="Run the tests. If any fail, find the cause and fix it, then summarise what you changed." value={form.prompt} onChange={(e) => set('prompt', e.target.value)} onBlur={() => setTouched((t) => ({ ...t, prompt: true }))} />}
            </Field>
          </fieldset>

          <fieldset className="auto-form-section">
            <legend>Where</legend>
            {(machines.length > 0 || form.machine) && (
              <Field label="Runs on" hint={machine ? `Starts in ${form.repo.trim() || 'the project folder below'} on ${machine.name}, in its own worktree there, or in the folder itself when it is not a Git project. The machine must be on and reachable at run time.` : undefined}>
                {(id) => <RunsOnSelect id={id} machines={machines} value={form.machine} onChange={pickMachine} />}
              </Field>
            )}
            {/* A machine's runs start in its saved folder; a machine saved without one asks for it here. */}
            {(!form.machine || !machine?.folder) && <Field label={machine ? `Project folder on ${machine.name}` : 'Project folder'} hint={machine ? undefined : plainFolder ? 'This folder is not a Git project, so each run works right in it.' : 'Each run works in its own copy of this folder (a Git worktree), so your checkout is not touched.'} error={show('repo')}>
              {(id, described) => (
                <div className="auto-inline">
                  <input id={id} aria-describedby={described} aria-invalid={Boolean(show('repo'))} type="text" placeholder="Full path to a folder" value={form.repo} onChange={(e) => set('repo', e.target.value)} onBlur={() => setTouched((t) => ({ ...t, repo: true }))} />
                  {folders.length > 0 && !form.machine && <Select aria-label="Pick one of your projects" value="" onValueChange={(v) => { if (v) { set('repo', v); setTouched((t) => ({ ...t, repo: true })); } }}><SelectOption value="">Your projects</SelectOption>{folders.map((f) => <SelectOption key={f} value={f}>{f.split(/[\\/]/).filter(Boolean).pop() ?? f}</SelectOption>)}</Select>}
                  {source.kind === 'local' && !form.machine && <button type="button" className="btn outline" onClick={browse}>Browse</button>}
                </div>
              )}
            </Field>}
          </fieldset>

          <fieldset className="auto-form-section">
            <legend>When</legend>
            <div className="auto-when" role="group" aria-label="When it runs">
              <Select aria-label="When it runs" value={form.when} onValueChange={(v) => { set('when', v as When); setTouched((t) => ({ ...t, when: true })); }}>
                {WHEN_OPTIONS.map(([value, label]) => <SelectOption key={value} value={value}>{label}</SelectOption>)}
              </Select>
              {form.when === 'every' && <>
                <input className="auto-number" aria-label="How many" aria-invalid={Boolean(show('every'))} aria-describedby={show('every') ? 'sched-every-error' : undefined} inputMode="numeric" value={form.every} onChange={(e) => set('every', e.target.value)} onBlur={() => setTouched((t) => ({ ...t, every: true }))} />
                <Select aria-label="Minutes or hours" value={form.unit} onValueChange={(v) => set('unit', v as FormState['unit'])}><SelectOption value="minutes">minutes</SelectOption><SelectOption value="hours">hours</SelectOption></Select>
              </>}
              {(form.when === 'daily' || form.when === 'weekdays') && <>
                <span aria-hidden="true">at</span>
                <input className="auto-time" type="time" aria-label="Time of day" aria-invalid={Boolean(show('time'))} aria-describedby={show('time') ? 'sched-time-error' : undefined} value={form.time} onChange={(e) => set('time', e.target.value)} onBlur={() => setTouched((t) => ({ ...t, time: true }))} />
              </>}
            </div>
            {show('every') && <p id="sched-every-error" className="auto-field-error">{show('every')}</p>}
            {show('time') && <p id="sched-time-error" className="auto-field-error">{show('time')}</p>}
            {errors.when && <p className="auto-field-error">{errors.when}</p>}
            {isPullRequestWhen(form.when)
              ? <p className="auto-hint">Noyce checks GitHub every 2 minutes while Noyce is running, using your GitHub sign-in. The project folder needs a GitHub <code>origin</code> remote. Only events from now on count, and each event starts one run.</p>
              : preview && <p className="auto-hint">Next run: <b>{formatWhen(preview, now)}</b>, on this computer&apos;s clock.</p>}
          </fieldset>

          <fieldset className="auto-form-section">
            <legend>What it may do without asking</legend>
            <p className="auto-hint">{plainFolder ? 'Changes are made in the folder itself, with no copy to check first.' : form.machine ? 'In a Git project, changes stay in their own worktree until you merge them. In any other folder they are made right there.' : 'Changes stay in their own worktree until you merge them, so your project is safe either way.'}</p>
            <p className={`auto-trust${line.warn ? ' warn' : ''}`} role="status">
              {line.text}{' '}
              {!customDefaults && source.kind === 'local' && form.repo.trim() && !form.machine && <button type="button" className="link-btn" onClick={() => openProjectTrust(form.repo.trim())}>Change</button>}
            </p>
            {trust === 'full' && form.agent === 'antigravity' && agySandbox && <p className="auto-trust warn" role="note">{agySandbox}</p>}
            <div className="auto-switch-row">
              <div className="grow"><div id="sched-ask-label">Ask me before each run</div><div className="auto-hint">Off: each run starts on its own at its time. On: each run waits in Runs until you approve it.</div></div>
              <Switch on={form.askFirst} label="Ask me before each run" onChange={(on) => set('askFirst', on)} />
            </div>
          </fieldset>

          <details className="auto-more">
            <summary>More options</summary>
            <div className="auto-form-section">
              <Field label="Time limit" hint="A run still going after this long is stopped, including time spent waiting for you.">
                {(id) => <Select id={id} aria-label="Time limit" value={form.timeout} onValueChange={(v) => set('timeout', v)}>{TIMEOUTS.map(([value, label]) => <SelectOption key={value} value={value}>{label}</SelectOption>)}</Select>}
              </Field>
              <div className="auto-field">
                <span className="auto-label">If Noyce was closed or the computer was asleep at the scheduled time</span>
                <div className="auto-choices compact" role="radiogroup" aria-label="If a scheduled time was missed">
                  <label className="auto-choice"><input type="radio" name="sched-missed" checked={form.missed === 'run_once'} onChange={() => set('missed', 'run_once')} /><span><b>Run once when Noyce is back</b><span className="auto-choice-desc">However many times were missed, it runs one time.</span></span></label>
                  <label className="auto-choice"><input type="radio" name="sched-missed" checked={form.missed === 'skip'} onChange={() => set('missed', 'skip')} /><span><b>Skip it</b><span className="auto-choice-desc">Wait for the next scheduled time.</span></span></label>
                </div>
              </div>
              <p className="auto-hint">If the previous run is still going when the next time comes, that time is skipped. The task shows when this happens.</p>
            </div>
          </details>

          {formError && <p role="alert" className="auto-field-error">{formError}</p>}
          <div className="auto-form-footer">
            {invalid && <span className="auto-missing" id="sched-missing">{missingSummary(errors)}</span>}
            <button type="button" data-back className="btn outline" onClick={close}>Cancel</button>
            <button type="submit" className="btn primary" disabled={invalid || busy === 'save'} aria-describedby={invalid ? 'sched-missing' : undefined}>{busy === 'save' ? 'Saving...' : 'Save task'}</button>
          </div>
        </form>
        </div>
      )}

      <LoadingState
        loading={jobs === null && !loadError}
        error={loadError}
        what="your scheduled tasks"
        recovery="Your saved tasks are not lost. Check that Noyce is running, then retry."
        onRetry={load}
        skeleton={<div style={{ padding: '16px 20px' }}><SkRows n={3} icon={false} /></div>}
      />

      {jobs !== null && live.length === 0 && !formOpen && (
        <EmptyState
          size="fill"
          title="No scheduled tasks yet"
          reason="Write a prompt once and an agent runs it on a schedule or when a GitHub check fails. In a Git project each run gets its own worktree."
          action={<button type="button" className="btn primary" onClick={() => open()}>New scheduled task</button>}
        />
      )}

      {live.length > 0 && !formOpen && (
        <div className="op-auto-split op-list-detail" data-open={detail.isOpen || undefined}>
          <div ref={detail.listRef} className="op-auto-left">
            <h2 id="sched-title" className="sr-only">Scheduled tasks</h2>
            <div className="op-tbl-head op-auto-grid" aria-hidden="true">
              <span>Task</span><span>Agent</span><span>Schedule</span><span>Last run</span><span style={{ textAlign: 'right', paddingRight: 6 }}>Control</span>
            </div>
            <ul style={{ listStyle: 'none', margin: 0, padding: 0 }} aria-label="Scheduled tasks">
              {live.map((job) => {
                const last = lastRuns.get(job.id);
                const running = last && runActive(last);
                const pr = job.trigger_kind !== 'interval';
                const skip = skipText(job.last_skip, now);
                const modelLabel = job.model ? (models.find((m) => m.agent === job.agent && m.id === job.model)?.name ?? job.model) : '';
                const lastInfo = last ? runView(last) : null;
                const statusTone = lastInfo?.tone === 'done' ? 'ok' : lastInfo?.tone === 'needs' ? 'warn' : lastInfo?.tone === 'failed' ? 'danger' : running ? 'lime' : 'muted';
                return (
                  <li key={job.id} className="op-tbl-row op-auto-grid" data-selected={selectedJob?.id === job.id || undefined} data-muted={job.paused || undefined} onClick={() => { setSelectedId(job.id); detail.open(job.id); }}>
                    <div style={{ minWidth: 0 }}>
                      <button type="button" className="op-row-title op-row-open ellipsis" aria-pressed={selectedJob?.id === job.id}>{job.name}</button>
                      <div className="op-row-sub ellipsis" title={job.repo}>
                        <span className="op-mono ellipsis">{job.machine_id ? `${job.repo} on ${machines.find((m) => m.id === job.machine_id)?.name ?? 'SSH'}` : job.repo}</span>
                      </div>
                      {skip && <div className="op-row-sub" style={{ color: 'var(--warn)' }}>{skip}</div>}
                    </div>
                    <div style={{ minWidth: 0 }}>
                      <div className="ellipsis">{agentLabel(job.agent, cliProfiles)}</div>
                      {modelLabel && <div className="op-row-sub ellipsis">{modelLabel}</div>}
                    </div>
                    <div style={{ minWidth: 0 }}>
                      <div className="ellipsis">{describeSchedule(job)}</div>
                      <div className="op-row-sub op-num ellipsis">{job.paused ? 'Paused' : pr ? 'Polls GitHub 2m' : `Next: ${formatWhen(new Date(job.next_run_at), now)}`}</div>
                    </div>
                    <div style={{ minWidth: 0 }}>
                      {lastInfo ? (
                        <>
                          <span className={`op-status ${statusTone}`}><span className="op-dot" aria-hidden="true" />{lastInfo.label}</span>
                          <div className="op-row-sub op-num">{last?.finished_at ? formatWhen(new Date(last.finished_at), now) : 'Active'}</div>
                        </>
                      ) : <span className="op-status muted">Never run</span>}
                    </div>
                    <div className="op-ctrl-grid" onClick={(e) => e.stopPropagation()}>
                      {running
                        ? <button type="button" className="btn sm outline" onClick={onShowRuns}>View run</button>
                        : <button type="button" className="btn sm outline" disabled={job.paused || Boolean(busy)} title={job.paused ? 'Turn the task on to use Run now.' : undefined} onClick={() => act(`run-${job.id}`, { type: 'automation_job_run', id: job.id }, 'automation_job_triggered', () => `Started “${job.name}”. Follow it in Runs.`)}>{busy === `run-${job.id}` ? 'Starting...' : 'Run'}</button>}
                      <Switch on={!job.paused} label={job.paused ? `Turn on ${job.name}` : `Turn off ${job.name}`} disabled={Boolean(busy)} onChange={(on) => act(`pause-${job.id}`, { type: 'automation_job_pause', id: job.id, paused: !on }, 'automation_job_updated', () => (on ? `“${job.name}” is on. ${pr ? 'It runs on the next matching event.' : 'It waits for its next time.'}` : `“${job.name}” is off. It will not run until you turn it on.`))} />
                      <button type="button" className="btn sm ghost icon-only" aria-label={`Edit ${job.name}`} title="Edit task" disabled={Boolean(busy)} onClick={() => open(job)}>···</button>
                    </div>
                  </li>
                );
              })}
            </ul>
          </div>

          {selectedJob && (
            <aside className="op-inspector" aria-label="Task details">
              <button ref={detail.backRef} type="button" data-back className="btn ghost op-back" aria-label="Back to the list" onClick={detail.back}><Icon name="back" size={16} />Scheduled tasks</button>
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: 10 }}>
                <div style={{ minWidth: 0 }}>
                  <div className="op-row-title" style={{ fontSize: 15 }}>{selectedJob.name}</div>
                  <div className="op-row-sub">Scheduled task · {selectedJob.paused ? 'Paused' : 'Active'}</div>
                </div>
                <button type="button" className="btn sm outline" disabled={Boolean(busy)} onClick={() => open(selectedJob)}>Edit</button>
              </div>

              <div className="op-insp-card">
                <span className="op-spec-label">Prompt</span>
                <div style={{ fontSize: 12.5, lineHeight: 1.55, color: 'var(--text-2)', whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{selectedJob.prompt}</div>
              </div>

              <div className="op-insp-card">
                <span className="op-spec-label">Execution scope</span>
                <dl className="op-kv">
                  <dt>Workspace</dt><dd className="op-mono">{selectedJob.repo}</dd>
                  <dt>Agent</dt><dd>{agentLabel(selectedJob.agent, cliProfiles)}</dd>
                  <dt>Schedule</dt><dd>{describeSchedule(selectedJob)}</dd>
                  <dt>Works in</dt><dd>{lastRuns.get(selectedJob.id)?.in_folder ? 'The folder itself' : 'Its own Git worktree, or the folder itself when it is not a Git project'}</dd>
                </dl>
              </div>

              <div style={{ marginTop: 'auto', display: 'flex', flexDirection: 'column', gap: 8 }}>
                <div style={{ display: 'flex', gap: 8 }}>
                  <button type="button" className="btn sm outline" style={{ flex: 1 }} disabled={selectedJob.paused || Boolean(busy)} onClick={() => act(`run-${selectedJob.id}`, { type: 'automation_job_run', id: selectedJob.id }, 'automation_job_triggered', () => `Started “${selectedJob.name}”. Follow it in Runs.`)}>Run now</button>
                  <button type="button" className="btn sm ghost" onClick={onShowRuns}>View runs</button>
                </div>
                {confirmDelete === selectedJob.id ? (
                  <div style={{ display: 'flex', alignItems: 'center', gap: 8, paddingTop: 6, borderTop: '1px solid var(--line)' }}>
                    <span className="small faint" style={{ flex: 1 }}>Delete this task?</span>
                    <button type="button" className="btn danger-solid sm" onClick={() => { setConfirmDelete(null); act(`del-${selectedJob.id}`, { type: 'automation_job_cancel', id: selectedJob.id }, 'automation_job_cancelled', () => `Deleted “${selectedJob.name}”. Its past runs stay in Runs.`); }}>Delete</button>
                    <button type="button" className="btn ghost sm" onClick={() => setConfirmDelete(null)}>Keep</button>
                  </div>
                ) : (
                  <button type="button" className="btn sm ghost danger-text" style={{ alignSelf: 'flex-start' }} disabled={Boolean(busy)} onClick={() => setConfirmDelete(selectedJob.id)}>Delete task</button>
                )}
              </div>
            </aside>
          )}
        </div>
      )}
    </section>
  );
}

/** A labelled field with an optional one-line hint and an inline error. */
function Field({ label, hint, error, grow, children }: { label: string; hint?: string; error?: string; grow?: boolean; children: (id: string, describedBy: string | undefined) => React.ReactNode }) {
  const id = useId();
  const described = [hint && `${id}-hint`, error && `${id}-error`].filter(Boolean).join(' ') || undefined;
  return (
    <div className={`auto-field${grow ? ' grow' : ''}`}>
      <label className="auto-label" htmlFor={id}>{label}</label>
      {children(id, described)}
      {hint && <span id={`${id}-hint`} className="auto-hint">{hint}</span>}
      {error && <span id={`${id}-error`} className="auto-field-error">{error}</span>}
    </div>
  );
}
