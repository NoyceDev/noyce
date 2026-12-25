// Every worktree Noyce made on this computer that nothing uses, and deleting the ones a person
// chooses, merged or not. Nothing is chosen beforehand, and unfinished work is named before it goes.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { DesktopApi } from '../data/source';
import { Confirm } from '../ui/Confirm';
import { EmptyState } from '../ui/Primitives';
import { Icon } from '../ui/Icon';
import { LoadingState, SkRows } from '../ui/Skeleton';
import { useFocusTrap } from '../ui/focus-trap';
import { bytes, reason } from '../ui/format';
import { type WorktreeRow, deletion, holds, lossOf } from '../ui/worktree-review';

type Outcome = { removed: { session_id: string; branch: string; commit?: string }[]; failed: { message: string }[]; message?: string };

export function WorktreeReview({ api, onClose }: { api: DesktopApi; onClose: () => void }) {
  const [rows, setRows] = useState<WorktreeRow[] | null>(null);
  const [error, setError] = useState('');
  const [sizes, setSizes] = useState<Record<string, number>>({});
  const [chosen, setChosen] = useState<string[]>([]);
  const [asking, setAsking] = useState(false);
  const [said, setSaid] = useState<string[]>([]);
  const dialog = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useFocusTrap(dialog, !asking);

  const load = useCallback(() => {
    setError('');
    setRows(null);
    setChosen([]);
    api.get<{ worktrees: WorktreeRow[] }>('tidy/worktrees/all').then((r) => setRows(r.worktrees))
      .catch((e: Error) => setError(`The worktrees could not be listed: ${reason(e, 'the computer did not answer')}.`));
  }, [api]);
  useEffect(load, [load]);
  // Sizes come after the list, one at a time; one that takes too long is left out.
  useEffect(() => {
    let open = true;
    void (async () => {
      for (const row of rows ?? []) {
        if (!open) return;
        if (row.asleep || !row.exists) continue;
        const size = await api.get<{ bytes: number | null }>(`tidy/worktrees/${encodeURIComponent(row.session_id)}/size`).catch(() => null);
        if (open && size?.bytes != null) setSizes((now) => ({ ...now, [row.session_id]: size.bytes! }));
      }
    })();
    return () => { open = false; };
  }, [api, rows]);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    dialog.current?.focus();
    // Captured and stopped, so Escape closes this and not Settings beneath it. The confirmation
    // on top is asked first: it says so by being open.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || document.querySelector('.modal.confirm')) return;
      e.stopPropagation();
      close.current();
    };
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('keydown', onKey, true);
      if (before && before.isConnected) before.focus({ preventScroll: true });
    };
  }, []);

  const picked = (rows ?? []).filter((row) => chosen.includes(row.session_id));
  const safe = (rows ?? []).filter((row) => row.safe).map((row) => row.session_id);
  const ask = deletion(picked);
  const remove = () => api.post<Outcome>('tidy/worktrees', { delete: picked.map((row) => row.seen) })
    .then((r) => {
      setSaid([
        ...r.removed.map((it) => `${it.branch} deleted.${it.commit ? ` Its last commit was ${it.commit.slice(0, 12)}.` : ''}`),
        ...r.failed.map((it) => it.message),
        ...(r.message ? [r.message] : []),
      ]);
      load();
    })
    .catch((e: Error) => setSaid([`The worktrees could not be deleted: ${reason(e, 'the computer did not answer')}. Try again.`]))
    .finally(() => setAsking(false));

  return (
    <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div ref={dialog} className="modal browser" role="dialog" aria-modal="true" aria-labelledby="worktree-review-title" tabIndex={-1}>
        <header className="diff-head"><h2 id="worktree-review-title" className="grow">Worktrees on this computer</h2><button type="button" className="icon-btn" aria-label="Close" onClick={onClose}><Icon name="close" size={16} /></button></header>
        <div className="browser-list">
          <p className="label">Worktrees in use are not listed. A branch that was merged by squashing counts as not merged.</p>
          <div role="status">{said.map((text) => <p key={text} className="small worktree-said">{text}</p>)}</div>
          <LoadingState loading={!rows && !error} error={error} what="the worktrees" onRetry={load} compact skeleton={<SkRows n={5} />} />
          {rows?.length === 0 && <EmptyState size="inline" title="No worktrees to delete." />}
          {safe.length > 0 && <button type="button" className="btn sm outline" onClick={() => setChosen((now) => [...new Set([...now, ...safe])])}>Select those with nothing to lose</button>}
          <ul className="worktree-rows">
            {rows?.map((row) => (
              <li key={row.session_id}>
                <label className="worktree-row" title={row.path}>
                  <input className="control-check" type="checkbox" disabled={!row.seen} checked={chosen.includes(row.session_id)}
                    onChange={(e) => setChosen((now) => (e.target.checked ? [...now, row.session_id] : now.filter((id) => id !== row.session_id)))} />
                  <span className="grow">
                    <span className="worktree-name">{row.title || row.branch}</span>
                    <span className="small worktree-holds">{holds(row)}</span>
                    <span className="small worktree-holds">{row.worker ? 'Worker, ' : ''}{row.branch}{sizes[row.session_id] === undefined ? '' : `, ${bytes(sizes[row.session_id])}`}</span>
                  </span>
                </label>
              </li>
            ))}
          </ul>
        </div>
        <footer className="confirm-actions">
          <button type="button" className="btn outline lg" onClick={onClose}>Close</button>
          <button type="button" className="btn outline lg" disabled={!picked.length} onClick={() => setAsking(true)}>{picked.length ? `Delete ${picked.length}...` : 'Delete...'}</button>
        </footer>
      </div>
      {asking && (
        <Confirm title={ask.title} body={ask.body} action={ask.action} busyAction="Deleting..." onCancel={() => setAsking(false)} onConfirm={remove}>
          {ask.lost.length > 0 && (
            <ul className="worktree-rows worktree-lost" aria-label="Lost for good">
              {ask.lost.map((row) => <li key={row.session_id}><b>{row.title || row.branch}</b>: {lossOf(row)}</li>)}
            </ul>
          )}
        </Confirm>
      )}
    </div>
  );
}
