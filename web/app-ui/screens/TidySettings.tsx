// What Noyce tidies in the chat list by itself. All of it is off until it is turned on here.
import { useCallback, useEffect, useState } from 'react';
import { createPortal } from 'react-dom';
import type { DesktopApi } from '../data/source';
import { useKept } from '../data/kept';
import { SkInline } from '../ui/Skeleton';
import { reason } from '../ui/format';

import { Group, Row, Segmented, Switch } from './Settings';
import { WorktreeReview } from './WorktreeReview';

type Tidy = { archive_after_days: number | null; offer_worktrees: boolean };
const DAYS = [3, 7, 14, 30];

export function TidySettings({ api }: { api: DesktopApi }) {
  const [value, setValue] = useKept<Tidy | null>(api, 'tidy settings', null);
  const [error, setError] = useState('');
  const [reviewing, setReviewing] = useState(false);
  const load = useCallback(() => {
    setError('');
    api.get<Tidy>('settings/tidy').then(setValue).catch((e: Error) => setError(`These settings could not be read: ${reason(e, 'the computer did not answer')}.`));
  }, [api, setValue]);
  useEffect(load, [load]);
  const save = async (change: Partial<Tidy>) => {
    if (!value) return;
    const before = value;
    setError('');
    setValue({ ...value, ...change });
    await api.post<Tidy>('settings/tidy', { ...value, ...change }).then(setValue)
      .catch((e: Error) => { setValue(before); setError(`Your change was not saved: ${reason(e, 'the computer did not answer')}. Try again.`); });
  };
  const waits = error ? <button type="button" className="btn outline" onClick={load}>Retry</button> : <SkInline w={44} />;
  const days = value?.archive_after_days ?? 7;
  const steps = [...new Set([...DAYS, days])].sort((a, b) => a - b).map((n): [string, string] => [String(n), `${n} ${n === 1 ? 'day' : 'days'}`]);
  return (
    <Group title="Tidy chat list">
      <Row title="Archive finished chats" desc="Moves chats nobody used for a while to Archived. Never one that is pinned, snoozed, running or waiting for you, has a message in its queue, or has unfinished work in a worktree. A chat comes back when it is used again.">
        {value ? <Switch label="Archive finished chats" on={value.archive_after_days !== null} onChange={(on) => save({ archive_after_days: on ? days : null })} /> : waits}
      </Row>
      {value && value.archive_after_days !== null && (
        <Row title="Archive after" desc="Time since the chat was last used.">
          <Segmented label="Archive after" value={String(days)} options={steps} onChange={(n) => save({ archive_after_days: Number(n) })} />
        </Row>
      )}
      <Row title="Offer to remove merged worktrees" desc="Looks once an hour for worktrees Noyce made on this computer that are merged and have no uncommitted changes. Noyce asks before it removes any.">
        {value ? <Switch label="Offer to remove merged worktrees" on={value.offer_worktrees} onChange={(on) => save({ offer_worktrees: on })} /> : waits}
      </Row>
      <Row title="Worktrees on this computer" desc="See what every old worktree holds, and delete the ones you choose, merged or not.">
        <button type="button" className="btn outline" onClick={() => setReviewing(true)}>Review</button>
      </Row>
      {reviewing && createPortal(<WorktreeReview api={api} onClose={() => setReviewing(false)} />, document.body)}
      {error && <p className="error small" role="alert">{error}</p>}
    </Group>
  );
}
