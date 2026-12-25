// Settings > Jake > Computers and phones: where he lives, in which order the others take over, and
// who can read him. The computer that has him decides where he is (the daemon's answer); letting a
// device in and removing it are JakeDevices's, which draws the list.
import { useState, type ReactNode } from 'react';
import { askJake, type JakeMachines, type JakeState } from '../data/jake';
import type { JakeDevice } from '../data/jake-devices';
import type { Source } from '../data/source';
import { JakeDevices } from './JakeDevices';
import { Row, Switch } from './Settings';

const TIP = 'noyce.jake.home-tip';
const seenTip = () => { try { return localStorage.getItem(TIP) === '1'; } catch { return false; } };

export function JakeComputers({ source, machines, stay, onState }: { source: Source; machines: JakeMachines; stay: boolean; onState: (state: JakeState) => void }) {
  const phone = source.kind === 'account';
  const { on, arriving, trouble, list = [] } = machines;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [tipped, setTipped] = useState(seenTip);
  const ask = (op: string, more: Record<string, unknown>) => {
    setBusy(true); setError('');
    void askJake(source, op, more).then(onState, (e: Error) => setError(e.message)).finally(() => setBusy(false));
  };
  const about = (id: string, me: boolean) => {
    if (id === on) return arriving ? 'He is unpacking here.' : 'He lives here now.';
    const at = list.findIndex((it) => it.id === id);
    // With no other computer to go to, he is here.
    if (at < 0) return me && !list.length ? 'He lives here.' : undefined;
    const { away } = list[at];
    if (away) return `Not up to date. ${away}`;
    if (at === 0) return 'His home. He is back here when it is on.';
    return stay ? `Waits. He stays on ${list[0].name}.` : 'Takes over when the ones above it are off.';
  };
  const first = (id: string, name: string) => list.findIndex((it) => it.id === id) > 0 && (
    <button type="button" className="btn sm outline" aria-label={`Put ${name} first`} disabled={busy} onClick={() => ask('first_computer', { computer: id })}>Put first</button>
  );
  // What the list of devices does not have: a computer he can run on, or this one by itself.
  const rest = (listed: string[]): ReactNode => {
    if (list.length) {
      return list.filter((it) => !listed.includes(it.id)).map((it) => (
        <Row key={it.id} title={it.name} desc={<span role="status">{about(it.id, false)}</span>}>{first(it.id, it.name)}</Row>
      ));
    }
    return listed.length === 0 && !machines.taken_off && <Row title={phone ? 'Your computer' : 'This computer'} desc="He lives here." />;
  };
  return (
    <JakeDevices source={source} computers={{
      order: list.map((it) => it.id),
      takenOff: machines.taken_off,
      about: (it: JakeDevice) => about(it.id, it.me),
      first: (it: JakeDevice) => first(it.id, it.name),
      rest,
      after: (computers: number) => <>
        {list.length > 1 && <Row title={`Stay on ${list[0].name}`} desc="He waits while it is off."><Switch label={`Stay on ${list[0].name}`} on={stay} disabled={busy} onChange={(yes) => ask('settings', { settings: { stay: yes } })} /></Row>}
        {Math.max(computers, list.length) > 1 && !tipped && (
          <Row title="Pick a computer that stays on" desc="A desktop, a VM or a laptop that stays plugged in is the best home for him. Put first chooses it. He never moves by himself for this.">
            <button type="button" className="btn sm" onClick={() => { try { localStorage.setItem(TIP, '1'); } catch { /* It is asked again next time. */ } setTipped(true); }}>Got it</button>
          </Row>
        )}
        {trouble && <p className="set-row set-desc" role="status">{trouble}</p>}
        {error && <p className="set-row error small" role="alert">{error}</p>}
      </>,
    }} />
  );
}
