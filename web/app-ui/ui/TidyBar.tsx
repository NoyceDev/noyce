// One quiet line when worktrees are merged and clean, for those who turned that on. It only asks:
// a worktree goes when the person says so, and the computer checks it again right before.
import { useCallback, useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { announceChange, useDataChanged } from '../data/changes';
import { Confirm } from './Confirm';
import { Icon } from './Icon';
import { reason } from './format';
import type { ShowNotice } from './live';

type Offer = { session_id: string; title: string | null; branch: string; base_branch: string; path: string };
type Outcome = { removed: { branch: string }[]; failed: { message: string }[]; message?: string };

const count = (n: number) => `${n} ${n === 1 ? 'worktree' : 'worktrees'}`;

export function TidyBar({ source, onToast }: { source: Source; onToast: ShowNotice }) {
  const api = source.desktop;
  const [offers, setOffers] = useState<Offer[]>([]);
  const [left, setLeft] = useState<string[]>([]);
  const [asking, setAsking] = useState(false);
  const load = useCallback(() => {
    // An older Noyce on the computer does not know the question: then there is no line.
    void api?.get<{ worktrees?: Offer[] }>('tidy/worktrees').then((r) => setOffers(r.worktrees ?? [])).catch(() => undefined);
  }, [api]);
  useEffect(load, [load]);
  useDataChanged(source, ['worktrees', 'settings'], load);
  if (!api || !offers.length) return null;

  const chosen = offers.filter((it) => !left.includes(it.session_id));
  const decide = (choice: { remove?: string[]; keep?: string[] }) => api.post<Outcome>('tidy/worktrees', choice)
    .then((r) => {
      if (r.message) { onToast(r.message); return; }
      if (r.failed.length) onToast(`${count(r.failed.length)} could not be removed. ${r.failed[0].message}`);
      else if (r.removed.length) onToast(`${count(r.removed.length)} removed. The chats are still in the list.`);
      announceChange(source, ['worktrees', 'chats']);
      load();
    })
    .catch((e: Error) => onToast(`The worktrees could not be tidied: ${reason(e, 'the computer did not answer')}. Try again.`))
    .finally(() => setAsking(false));
  return (
    <section className="reopen-bar" aria-label="Worktrees to remove">
      <div className="reopen-line">
        <span className="grow" role="status">{count(offers.length)} {offers.length === 1 ? 'is' : 'are'} merged, with nothing left to commit.</span>
        <button type="button" className="btn sm outline" onClick={() => { setLeft([]); setAsking(true); }}>Review</button>
        <button type="button" className="icon-btn reopen-close" aria-label="Keep them" title="Keep them. Noyce does not offer these again." onClick={() => void decide({ keep: offers.map((it) => it.session_id) })}><Icon name="close" size={16} /></button>
      </div>
      {asking && (
        <Confirm title="Remove merged worktrees?" action={`Remove ${count(chosen.length)}`} busyAction="Removing..." disabled={!chosen.length}
          body="Their folders and branches are deleted from this computer. The commits are already in the branch they were made for, and the chats stay. Files Git ignores, such as build output or a local settings file, go too."
          onCancel={() => setAsking(false)} onConfirm={() => decide({ remove: chosen.map((it) => it.session_id) })}>
          <ul className="reopen-list">
            {offers.map((it) => (
              <li key={it.session_id}>
                <label className="reopen-check" title={it.path}>
                  <input className="control-check" type="checkbox" checked={!left.includes(it.session_id)}
                    onChange={(e) => setLeft((now) => (e.target.checked ? now.filter((id) => id !== it.session_id) : [...now, it.session_id]))} />
                  <span className="grow ellipsis">{it.title || it.branch}</span>
                  <span className="meta ellipsis">{it.branch}, merged into {it.base_branch}</span>
                </label>
              </li>
            ))}
          </ul>
        </Confirm>
      )}
    </section>
  );
}
