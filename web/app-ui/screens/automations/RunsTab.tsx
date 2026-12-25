import { ResumeOnReset } from '../../ui/ResumeOnReset';
// Automations > Runs: every run from scheduled tasks and bots, the ones that need you first.
import { useState } from 'react';
import type { Source } from '../../data/source';
import { LoadingState, SkRows } from '../../ui/Skeleton';
import { EmptyState } from '../../ui/Primitives';
import { type CliProfile, type Run, agentLabel, canResumeOnLimit, formatWhen, runActive, runView, sortRuns, startedBy } from './scheduleForm';

type Review = { loading: boolean; error?: string; files: string[]; exists: boolean; result?: { ok: boolean; text: string } };

/** File paths a unified diff touches. */
export function changedFiles(diff: string): string[] {
  const files = new Set<string>();
  for (const line of diff.split('\n')) {
    const match = /^diff --git a\/(.+?) b\/(.+)$/.exec(line);
    if (match) files.add(match[2]);
  }
  return [...files];
}

const duration = (from?: string | null, to?: string | null) => {
  if (!from || !to) return '';
  const minutes = Math.max(0, Math.round((new Date(to).getTime() - new Date(from).getTime()) / 60_000));
  return minutes < 1 ? 'under a minute' : minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
};

export function RunsTab({ source, runs, cliProfiles = [], error, onRetry, onChanged, onShowTasks }: { source: Source; runs: Run[] | null; cliProfiles?: CliProfile[]; error: string; onRetry: () => void; onChanged: (run?: Run) => void; onShowTasks: () => void }) {
  const [busy, setBusy] = useState('');
  const [problem, setProblem] = useState<{ id: string; text: string; ok?: boolean } | null>(null);
  const [reviews, setReviews] = useState<Record<string, Review>>({});
  const [confirm, setConfirm] = useState<{ id: string; action: 'merge' | 'discard' } | null>(null);
  const now = new Date();

  const act = (run: Run, key: string, request: Record<string, unknown>, reply: string, after?: (r: Record<string, unknown>) => void) => {
    if (busy) return;
    setBusy(`${key}-${run.id}`);
    setProblem(null);
    source.command(request, reply, 90000)
      .then((r) => { after?.(r); onChanged(r.run as Run | undefined); })
      .catch((e: Error) => setProblem({ id: run.id, text: `${e.message || 'The desktop did not answer'}. Check that Noyce is running, then try again.` }))
      .finally(() => setBusy(''));
  };

  const review = (run: Run) => {
    if (reviews[run.id] && !reviews[run.id].loading && !reviews[run.id].result) { setReviews((all) => { const next = { ...all }; delete next[run.id]; return next; }); return; }
    setReviews((all) => ({ ...all, [run.id]: { loading: true, files: [], exists: true } }));
    Promise.all([
      source.command({ type: 'worktree_status', session_id: run.session_id }, 'worktree_status', 15000)
        // Merged or discarded already: its record is gone. Any other answer is a failed read.
        .catch((e: Error) => { if (/has no worktree/.test(e.message)) return null; throw e; }),
      source.command({ type: 'session_changes', session_id: run.session_id }, 'session_changes', 15000),
    ]).then(([status, changes]) => {
      const wt = status?.worktree as { exists?: boolean } | undefined;
      setReviews((all) => ({ ...all, [run.id]: { loading: false, files: changedFiles(String(changes.diff ?? '')), exists: status !== null && wt?.exists !== false } }));
    }).catch((e: Error) => setReviews((all) => ({ ...all, [run.id]: { loading: false, files: [], exists: true, error: `Could not load the changes: ${e.message || 'the desktop did not answer'}. Open the chat to see them.` } })));
  };

  const worktree = (run: Run, action: 'merge' | 'discard') => {
    setConfirm(null);
    act(run, action, { type: action === 'merge' ? 'worktree_merge' : 'worktree_discard', session_id: run.session_id }, 'worktree_action_ack', (r) => {
      const text = typeof r.message === 'string' && r.message ? r.message : action === 'merge' ? 'Merged into your project.' : 'Discarded. The changes are deleted.';
      setReviews((all) => ({ ...all, [run.id]: { loading: false, files: [], exists: false, result: { ok: true, text } } }));
    });
  };

  const list = runs ? sortRuns(runs) : [];
  return (
    <section className="auto-tab" aria-labelledby="runs-title">
      <div className="auto-tab-head">
        <div>
          <h2 id="runs-title">Runs</h2>
          <p className="set-desc">Every run from your scheduled tasks and bots, newest first. Runs that need you are at the top.</p>
        </div>
      </div>
      <LoadingState loading={runs === null && !error} error={runs === null ? error : ''} what="runs" onRetry={onRetry} skeleton={<SkRows n={3} icon={false} />} />
      {runs !== null && error && <p className="auto-notice error" role="alert">Could not refresh runs: {error}. What you see may be out of date. <button type="button" className="link-btn" onClick={onRetry}>Retry</button></p>}
      {runs !== null && list.length === 0 && <EmptyState title="No runs yet" reason="When a scheduled task or a bot starts work, it shows here with its result."
        action={<button type="button" className="btn outline" onClick={onShowTasks}>Open scheduled tasks</button>} />}
      {list.length > 0 && (
        <ul className="auto-list" aria-label="Runs">
          {list.map((run) => {
            const view = runView(run);
            const ended = !runActive(run);
            const rv = reviews[run.id];
            const working = busy.endsWith(run.id);
            return (
              <li key={run.id} className={`auto-item run ${view.tone}`}>
                <div className="auto-item-main">
                  <div className="auto-item-title"><b>{run.name}</b><span className={`auto-pill ${view.tone}`}>{view.label}</span></div>
                  <div className="auto-item-meta">
                    <span>{startedBy(run)}</span>
                    <span>{agentLabel(run.agent, cliProfiles)}</span>
                    <span>Started {formatWhen(new Date(run.started_at || run.created_at), now)}</span>
                    {run.finished_at && <span>Ended {formatWhen(new Date(run.finished_at), now)}{duration(run.started_at || run.created_at, run.finished_at) && ` (${duration(run.started_at || run.created_at, run.finished_at)})`}</span>}
                  </div>
                  {run.output && <p className="auto-run-detail">{run.output}</p>}
                  <p className={`auto-run-detail${view.tone === 'failed' ? ' error' : ''}`}>{view.detail}</p>
                  {problem?.id === run.id && <p className={problem.ok ? 'faint small' : 'auto-field-error'} role={problem.ok ? 'status' : 'alert'}>{problem.text}</p>}
                </div>
                <div className="auto-item-actions">
                  {run.status === 'awaiting_approval' && <>
                    <button type="button" className="btn primary sm" disabled={Boolean(busy)} onClick={() => act(run, 'start', { type: 'automation_run_action', id: run.id, action: 'start' }, 'automation_run_updated')}>Approve and start</button>
                    <button type="button" className="btn outline sm" disabled={Boolean(busy)} onClick={() => act(run, 'stop', { type: 'automation_run_action', id: run.id, action: 'stop' }, 'automation_run_updated')}>Decline</button>
                  </>}
                  {run.launched && (!run.agent.startsWith('cli:') || run.machine_id) && <a className="btn outline sm" href={`#/chat/${encodeURIComponent(run.session_id)}`}>Open chat</a>}
                  {!ended && run.status !== 'awaiting_approval' && <button type="button" className="btn ghost sm" disabled={Boolean(busy) || run.status === 'stopping'} onClick={() => act(run, 'stop', { type: 'automation_run_action', id: run.id, action: 'stop' }, 'automation_run_updated')}>{working && busy.startsWith('stop') ? 'Stopping...' : 'Stop run'}</button>}
                  {ended && run.launched && run.source === 'job' && !rv?.result && <button type="button" className="btn outline sm" aria-expanded={Boolean(rv)} onClick={() => review(run)}>{rv ? 'Hide changes' : 'Review changes'}</button>}
                </div>
                {run.session_id && <ResumeOnReset key={run.session_id} source={source} sessionId={run.session_id} offer={run.limit_hit && !ended} />}
                {rv && (
                  <div className="auto-review">
                    {rv.loading && <p className="faint small">Loading the changes...</p>}
                    {rv.error && <p className="auto-field-error">{rv.error}</p>}
                    {rv.result && <p role="status" className="small">{rv.result.text}</p>}
                    {!rv.loading && !rv.error && !rv.result && (!rv.exists
                      ? <p className="faint small">This run&apos;s worktree is gone: its changes were already merged or discarded.</p>
                      : rv.files.length === 0
                        ? <p className="faint small">The agent did not change any files. Discard removes the empty worktree.</p>
                        : <>
                          <p className="small">{rv.files.length === 1 ? '1 file changed' : `${rv.files.length} files changed`} in this run&apos;s worktree. Open the chat to read the full diff.</p>
                          <ul className="auto-files">{rv.files.slice(0, 12).map((f) => <li key={f}><code>{f}</code></li>)}{rv.files.length > 12 && <li className="faint small">and {rv.files.length - 12} more</li>}</ul>
                        </>)}
                    {!rv.loading && !rv.error && !rv.result && rv.exists && (
                      confirm?.id === run.id
                        ? <div className="auto-confirm" role="group" aria-label="Confirm">
                          <span className="small">{confirm.action === 'merge' ? 'Merge these changes into your project folder? The worktree is removed afterwards.' : 'Discard this run’s changes? This cannot be undone.'}</span>
                          <button type="button" className={`btn sm ${confirm.action === 'merge' ? 'primary' : 'danger-solid'}`} disabled={Boolean(busy)} onClick={() => worktree(run, confirm.action)}>{working ? 'Working...' : confirm.action === 'merge' ? 'Merge' : 'Discard'}</button>
                          <button type="button" className="btn ghost sm" onClick={() => setConfirm(null)}>Cancel</button>
                        </div>
                        : <div className="auto-review-actions">
                          {rv.files.length > 0 && <button type="button" className="btn outline sm" onClick={() => setConfirm({ id: run.id, action: 'merge' })}>Merge into project</button>}
                          <button type="button" className="btn ghost sm danger-text" onClick={() => setConfirm({ id: run.id, action: 'discard' })}>Discard</button>
                        </div>
                    )}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
