// Settings > Jake > Computers: where he can run. One of them has him; when it is off he goes on
// on the next, with everything he knows.
import { useCallback, useEffect, useState } from 'react';
import { askJake, type JakeComputer, type JakeMachines, type JakeState } from '../data/jake';
import type { Source } from '../data/source';
import { Confirm } from '../ui/Confirm';
import { Icon } from '../ui/Icon';
import { Group, Row, Switch } from './Settings';

type Found = { id: string; name: string; remote: boolean; online: boolean };
type Asked = { title: string; body: string; action: string; danger?: boolean; op: string; more: Record<string, unknown> };

export function JakeComputers({ source, phone, machines, stay, onState }: { source: Source; phone: boolean; machines: JakeMachines; stay: boolean; onState: (state: JakeState) => void }) {
  const { me, on, asks, trouble, arriving, joining, list = [], waiting = [] } = machines;
  const [found, setFound] = useState<{ computers: Found[]; remote: boolean } | null>(null);
  const [adding, setAdding] = useState(false);
  const [asked, setAsked] = useState<Asked | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const look = useCallback(() => {
    setFound(null); setError('');
    askJake<{ computers: Found[]; remote: boolean }>(source, 'computers').then(setFound, (e: Error) => setError(e.message));
  }, [source]);
  useEffect(() => { if (adding) look(); }, [adding, look]);
  const ask = (op: string, more: Record<string, unknown>) => {
    setBusy(true); setError('');
    return askJake(source, op, more).then((state) => { onState(state); setAdding(false); }, (e: Error) => setError(e.message)).finally(() => setBusy(false));
  };
  const about = (it: JakeComputer) => {
    if (joining) return it.id === me ? 'Waiting for him. Until then what he knows here stays.' : 'Jake is there now.';
    if (it.id === on) return arriving ? 'He is unpacking here.' : 'Jake is here now.';
    return it.away ? `Not up to date. ${it.away}` : 'Has all he knows, and takes over when the others are off.';
  };
  const several = list.length > 1;
  return (
    <Group title="Computers">
      {asks && (
        <Row title={`${asks.name} wants to share Jake`} desc={phone ? `Say yes at the computer.` : 'He then runs on either one. What he knows here is replaced by what he knows there.'}>
          {!phone && <>
            <button type="button" className="btn sm" disabled={busy} onClick={() => void ask('allow_computer', { on: false, code: asks.code })}>Not now</button>
            <button type="button" className="btn sm primary" disabled={busy} onClick={() => setAsked({ title: `Share Jake with ${asks.name}?`, body: 'What Jake knows on this computer is replaced. A copy is kept in Noyce\u2019s folder. Mail and calendar accounts come over too.', action: 'Share', op: 'allow_computer', more: { on: true, code: asks.code } })}>Share</button>
          </>}
        </Row>
      )}
      {(several || waiting.length > 0) && list.map((it, at) => (
        <Row key={it.id} title={it.id === me ? `${it.name} (this computer)` : it.name} desc={<span role="status">{about(it)}</span>}>
          {at > 0 && !joining && <button type="button" className="btn sm outline" aria-label={`Put ${it.name} first`} disabled={busy} onClick={() => void ask('first_computer', { computer: it.id })}>Put first</button>}
          {several && (!joining || it.id === me) && <button type="button" className="icon-btn" aria-label={`Remove ${it.name}`} title="Remove" disabled={busy} onClick={() => setAsked({
            title: `Take Jake off ${it.name}?`, danger: true, action: 'Take off', op: 'remove_computer', more: { computer: it.id },
            body: joining ? 'He stays as he was here. Take this computer off the list on the other one too.' : 'He forgets everything there: messages, lists, reminders and sign-ins. On your other computers nothing changes.',
          })}><Icon name="close" size={15} /></button>}
        </Row>
      ))}
      {waiting.map((it) => (
        <Row key={it.id} title={it.name} desc={<span role="status">{it.away ?? `Say yes there: Settings, Jake, Computers.`}</span>}>
          <button type="button" className="icon-btn" aria-label={`Stop adding ${it.name}`} title="Stop adding" disabled={busy} onClick={() => void ask('remove_computer', { computer: it.id })}><Icon name="close" size={15} /></button>
        </Row>
      ))}
      {several && !joining && <Row title={`Stay on ${list[0].name}`} desc="He waits while it is off."><Switch label={`Stay on ${list[0].name}`} on={stay} disabled={busy} onChange={(yes) => void ask('settings', { settings: { stay: yes } })} /></Row>}
      {trouble && <p className="set-row set-desc" role="status">{trouble}</p>}
      {adding ? (
        <Row title={found || error ? (found?.remote === false ? 'Remote is off here' : found?.computers.length ? 'Your other computers' : error ? 'Could not look' : 'No other computer yet') : 'Looking'} desc={<span role={error ? 'alert' : 'status'}>{error || (!found ? 'For your other computers.' : !found.remote ? 'Jake\u2019s computers talk through it, encrypted. Turn it on in Devices and phone.' : 'Any computer where you are signed in to Noyce with the same account.')}</span>}>
          {(error || found) && <button type="button" className="btn sm outline" onClick={look}>Look again</button>}
          <button type="button" className="btn sm" onClick={() => { setAdding(false); setError(''); }}>Close</button>
        </Row>
      ) : (
        <Row title={several ? 'Add another' : 'When this one is off'} desc={error ? <span role="alert">{error}</span> : phone ? 'Added at your computer.' : 'Jake can go on from another computer of yours.'}>
          {!phone && <button type="button" className="btn sm outline" aria-label="Add a computer" onClick={() => setAdding(true)}><Icon name="computer" size={14} />Add</button>}
        </Row>
      )}
      {adding && found && (found.remote ? found.computers : []).map((it) => (
        <Row key={it.id} title={it.name} desc={!it.remote ? 'Turn on Remote there first.' : it.online ? 'Online' : 'Off right now. It is asked when it is back.'}>
          <button type="button" className="btn sm outline" aria-label={`Add ${it.name}`} disabled={busy || !it.remote} onClick={() => void ask('add_computer', { computer: it.id })}>Add</button>
        </Row>
      ))}
      {asked && <Confirm tone={asked.danger ? 'danger' : 'primary'} title={asked.title} body={asked.body} action={asked.action} onCancel={() => setAsked(null)} onConfirm={async () => { await ask(asked.op, asked.more); setAsked(null); }} />}
    </Group>
  );
}
