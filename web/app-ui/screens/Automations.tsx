// Automations: scheduled tasks, bots, and the runs they start.
import { onRovingKey } from '../ui/roving';
import { useCallback, useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import { useKept } from '../data/kept';
import { BotsTab } from './automations/BotsTab';
import { RunsTab } from './automations/RunsTab';
import { ScheduledTasksTab } from './automations/ScheduledTasksTab';
import { type CliProfile, type Run, runView } from './automations/scheduleForm';

type Tab = 'tasks' | 'bots' | 'runs';
const TABS: [Tab, string][] = [['tasks', 'Scheduled tasks'], ['bots', 'Bots'], ['runs', 'Runs']];

export function Automations({ source }: { source: Source }) {
  const [tab, setTab] = useState<Tab>('tasks');
  const [runs, setRuns] = useKept<Run[] | null>(source, 'automation runs', null);
  const [runsError, setRunsError] = useState('');
  const [cliProfiles, setCliProfiles] = useKept<CliProfile[]>(source, 'cli profiles', []);

  useEffect(() => {
    let alive = true;
    source.command({ type: 'generic_clis' }, 'generic_clis', 5000)
      .then((reply) => {
        if (alive && Array.isArray(reply.profiles)) setCliProfiles(reply.profiles as CliProfile[]);
      })
      .catch(() => {});
    return () => { alive = false; };
  }, [source, setCliProfiles]);

  const refresh = useCallback(() => source.command({ type: 'automation_runs_list' }, 'automation_runs_list', 8000)
    .then((reply) => { setRuns(Array.isArray(reply.runs) ? (reply.runs as Run[]) : []); setRunsError(''); })
    .catch((e: Error) => setRunsError(e.message || 'the desktop did not answer')), [source, setRuns]);
  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => { if (!document.hidden) void refresh(); }, 3000);
    return () => window.clearInterval(timer);
  }, [refresh]);
  useDataChanged(source, ['automations', 'bots'], () => void refresh());
  // A run the desktop just changed shows at once rather than at the next refresh.
  const changed = (run?: Run) => {
    if (run?.id) setRuns((all) => (all ?? []).some((item) => item.id === run.id) ? (all ?? []).map((item) => (item.id === run.id ? run : item)) : [...(all ?? []), run]);
    void refresh();
  };
  const needsYou = (runs ?? []).filter((run) => runView(run).tone === 'needs').length;
  const awaiting = (runs ?? []).find((run) => run.status === 'awaiting_approval') ?? null;
  const [approving, setApproving] = useState(false);
  const decideAwaiting = (action: 'start' | 'stop') => {
    if (!awaiting || approving) return;
    setApproving(true);
    source.command({ type: 'automation_run_action', id: awaiting.id, action }, 'automation_run_updated', 90000)
      .then((r) => changed(r.run as Run | undefined))
      .catch((e: Error) => setRunsError(e.message || 'the desktop did not answer'))
      .finally(() => setApproving(false));
  };

  return (
    <main className="panel page" aria-labelledby="auto-title">
      <div className="op-page automation-page">
        <header className="op-toolbar">
          <h1 id="auto-title">Automations</h1>
          <div className="op-seg" role="tablist" aria-label="Automations" onKeyDown={(e) => onRovingKey(e, (i) => setTab(TABS[i][0]))}>
            {TABS.map(([id, label]) => (
              <button key={id} type="button" role="tab" id={`auto-tab-${id}`} aria-selected={tab === id} aria-controls={`auto-panel-${id}`} tabIndex={tab === id ? 0 : -1} className="op-seg-btn" onClick={() => setTab(id)}>
                {label}
                {id === 'runs' && needsYou > 0 && <span className="op-count warn" aria-label={`${needsYou} need you`}>{needsYou}</span>}
              </button>
            ))}
          </div>
          <span className="op-toolbar-spacer" />
          <span className="op-toolbar-meta">Let agents work without you starting each chat.</span>
        </header>
        {awaiting && (
          <div className="op-attention-bar" role="status">
            <span className="op-status warn"><span className="op-dot" aria-hidden="true" /></span>
            <span className="op-attention-msg"><strong>Awaiting approval:</strong> {awaiting.name}</span>
            <div className="op-attention-actions">
              <button type="button" className="btn sm outline" onClick={() => setTab('runs')}>Inspect</button>
              <button type="button" className="btn sm ghost" disabled={approving} onClick={() => decideAwaiting('stop')}>Decline</button>
              <button type="button" className="btn sm warn-solid" disabled={approving} onClick={() => decideAwaiting('start')}>Approve and start</button>
            </div>
          </div>
        )}
        <div className="op-scroll" role="tabpanel" id={`auto-panel-${tab}`} aria-labelledby={`auto-tab-${tab}`}>
          {tab === 'tasks' && <ScheduledTasksTab source={source} runs={runs ?? []} cliProfiles={cliProfiles} onShowRuns={() => setTab('runs')} />}
          {tab === 'bots' && <BotsTab source={source} onShowRuns={() => setTab('runs')} />}
          {tab === 'runs' && <RunsTab source={source} runs={runs} cliProfiles={cliProfiles} error={runsError} onRetry={() => void refresh()} onChanged={changed} onShowTasks={() => setTab('tasks')} />}
        </div>
      </div>
    </main>
  );
}
