// Settings > Jake > Projects ready: copies of the projects used last on the computers he works on,
// so he can begin there right away. What is shown is about the computer this window looks at.
import { useCallback, useEffect, useState } from 'react';
import { Icon } from '../ui/Icon';
import { useDataChanged } from '../data/changes';
import { askJake } from '../data/jake';
import type { Source } from '../data/source';
import { AskButton } from '../ui/Confirm';
import { bytes } from '../ui/format';
import { Group, Row, Switch } from './Settings';

type Ready = {
  type: string; computer: string; several: boolean; on: boolean; /** He is here, or comes here next. */ here: boolean; bytes: number;
  copies: { name: string; remote: string; folder: string; note: string | null }[];
  missing: { name: string; remote: string; why: string; /** Trying again does not help. */ large: boolean }[];
  doing: string | null; waits: string | null;
};

export function JakeProjects({ source }: { source: Source }) {
  const [ready, setReady] = useState<Ready | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  // A desktop from before this does not know the question: then there is nothing to show.
  const load = useCallback(() => { askJake<Ready>(source, 'projects').then((it) => { if (it.type === 'jake_projects') setReady(it); }, () => undefined); }, [source]);
  useEffect(load, [load]);
  useDataChanged(source, ['jake'], load);
  const ask = (what: string, more: Record<string, unknown> = {}) => {
    setBusy(true); setError('');
    return askJake<Ready>(source, 'projects_set', { do: what, ...more }).then(setReady, (e: Error) => setError(e.message)).finally(() => setBusy(false));
  };
  // With one computer there is nothing to be ready for.
  if (!ready || (!ready.several && !ready.copies.length)) return null;

  const { computer, on, here, copies, missing, doing, waits } = ready;
  const count = copies.length === 1 ? '1 project' : `${copies.length} projects`;
  const now = !on ? 'Off.' : waits || (doing ? `Copying ${doing}.` : !here && !copies.length ? 'Nothing to do here: Jake is on another computer.' : copies.length || missing.length ? '' : 'Your recent projects are all here.');
  const again = (name: string, remote: string) => <button type="button" className="btn sm outline" aria-label={`Retry ${name}`} disabled={busy} onClick={() => void ask('again', { remote })}>Retry</button>;
  return (
    <Group title="Projects ready">
      <Row title={`Copy recent projects to ${computer}`} desc={<>Up to 5, so Jake can start on them when he works there. Your own folders are not changed. <span role="status">{now}</span></>}>
        <Switch label={`Copy recent projects to ${computer}`} on={on} disabled={busy} onChange={(yes) => void ask(yes ? 'on' : 'off')} />
      </Row>
      {copies.length > 0 && (
        <Row title={`${count}, about ${bytes(ready.bytes)}`} desc={copies.map((it) => it.name).join(', ')}>
          <AskButton className="icon-btn danger" aria-label="Remove these copies" tip="Remove these copies" disabled={busy} title="Remove these copies?" action="Remove"
            body={`The copies on ${computer} are deleted, and no new ones are made there until you turn this on again. A copy with work that is nowhere else stays. Your own folders are not changed.`}
            onConfirm={() => ask('remove')}><Icon name="trash" size={15} /></AskButton>
        </Row>
      )}
      {copies.filter((it) => it.note).map((it) => <Row key={it.folder} title={on ? `${it.name} is not up to date` : `${it.name} was kept`} desc={<>{it.note}<br />{it.folder}</>}>{on && again(it.name, it.remote)}</Row>)}
      {missing.map((it) => <Row key={it.remote} title={`${it.name} is not ready`} desc={it.why}>{!it.large && again(it.name, it.remote)}</Row>)}
      {error && <p className="set-row error" role="alert">{error}</p>}
    </Group>
  );
}
