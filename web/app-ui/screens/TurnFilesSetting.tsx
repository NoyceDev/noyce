// The one switch for the files Noyce keeps of each turn. Turning it off removes them, so it asks.
import { useCallback, useEffect, useState } from 'react';
import type { DesktopApi } from '../data/source';
import { Confirm } from '../ui/Confirm';
import { reason } from '../ui/format';
import { useKept } from '../data/kept';
import { SkInline } from '../ui/Skeleton';
import { Group, Row, Switch } from './Settings';

type Features = Record<string, boolean>;

export function TurnFilesSetting({ api }: { api: DesktopApi }) {
  const [on, setOn] = useKept<boolean | null>(api, 'turn files', null);
  const [asking, setAsking] = useState(false);
  const [error, setError] = useState('');
  const load = useCallback(() => {
    setError('');
    api.get<Features>('settings/features').then((now) => setOn(now.turn_pictures_enabled !== false))
      .catch((e: unknown) => setError(`This setting could not be read: ${reason(e, 'the computer did not answer')}.`));
  }, [api, setOn]);
  useEffect(load, [load]);
  const save = async (next: boolean) => {
    setError('');
    try {
      // Read again: the other switches saved with it may have changed on another page.
      const now = await api.get<Features>('settings/features');
      await api.post('settings/features', { ...now, turn_pictures_enabled: next });
      setOn(next);
    } catch (e) { setError(`Your change was not saved: ${reason(e, 'the computer did not answer')}. Try again.`); }
    setAsking(false);
  };
  return (
    <Group title="Changes per turn">
      <Row title="Keep the files of each turn" desc="In Git projects, Noyce keeps the project's files from before and after each turn in the project's own .git folder for 30 days, so you can see what a turn changed and put files back.">
        {on === null ? (error ? <button type="button" className="btn outline" onClick={load}>Retry</button> : <SkInline w={44} />)
          : <Switch label="Keep the files of each turn" on={on} onChange={(next) => (next ? void save(true) : setAsking(true))} />}
      </Row>
      {error && <p className="error small" role="alert">{error}</p>}
      {asking && (
        <Confirm title="Stop keeping the files of each turn?" action="Turn off and remove" busyAction="Removing..." onCancel={() => setAsking(false)} onConfirm={() => save(false)}
          body="What Noyce kept so far is removed from every project. You can then no longer see what a turn changed, put files back or undo that. Your files, commits and branches stay as they are. Git frees the space in its own clean-up." />
      )}
    </Group>
  );
}
