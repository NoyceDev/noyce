import { useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import type { JakeMachines, JakeState } from '../../app-ui/data/jake';
import { JakeComputers } from '../../app-ui/screens/JakeComputers';
import type { Source } from '../../app-ui/data/source';

// Settings > Jake > Computers and phones, on a computer that answers like the real one
// (crates/daemon/src/jake/devices.rs): a new device is found by its code and let in with one yes.
// A removal first answers who stays, as this device knows them, and removes only what was
// confirmed; one whose answer is lost stays on the list as being removed until the same button
// finishes it. With ?start=phone-* it is a phone or browser that asks such a computer: what the
// phone keeps itself comes with the view, as data/jake-devices.ts adds it (that file has its own
// test, web/test/jake-devices-middle). ?start=two is two computers and a phone, with him on the
// first. ?start=asks and ?start=asks-lost: this computer did not take the key the tablet made.
// ?start=reported: the laptop was reported lost, and another device is taken off.
const GOOD = 'BGNTZ-49EKR-X27CH-P9XA1';
const PENDING = 'Not finished yet. Noyce tries again when it is online.';
const SAME_MOMENT = 'Another of your devices changed Jake\'s devices at the same moment. Look at the list again.';
const start = new URLSearchParams(location.search).get('start') ?? 'none';
const requests: Record<string, unknown>[] = [];
(window as unknown as { __requests: typeof requests }).__requests = requests;

type Renamed = { name: string; kind: string; since: number };
type Device = { id: string; key: string; name: string; kind: string; me: boolean; first_seen: number | null; listed_as: Renamed | null; removing: boolean };
const SEEN = 1_800_000_000;
const device = (letter: string, name: string, kind: string, first_seen: number | null, more: Partial<Device> = {}): Device => (
  { id: letter.repeat(32), key: letter.repeat(64), name, kind, me: false, first_seen, listed_as: null, removing: false, ...more });
const desk = device('a', 'desk', 'computer', SEEN, { me: true });
const far = start.startsWith('phone');
const own = device('c', 'Phone cccc', 'phone', SEEN + 60);
const found = device('b', 'flex-pilot-vcn', 'computer', null);
// Three more, for the question of who stays: a laptop this device has known for long and that the
// list calls something else, a tablet first seen at the same moment as the phone that goes, and
// that phone.
const laptop = device('d', 'Laptop', 'computer', SEEN + 100, { listed_as: { name: 'Lost phone', kind: 'phone', since: SEEN + 900 } });
const lost = device('e', 'Lost phone', 'phone', SEEN + 500);
const tablet = device('f', 'Tablet', 'phone', SEEN + 500);
const asking = start.endsWith('asks') || start === 'asks-lost';
const many = ['three', 'lost', 'again', 'alone', 'reported'].includes(start) || asking;

let phone: { id: string; account: boolean; state: string; code?: string; until?: string; wrong: null } | undefined = far
  ? { id: own.id, account: true, state: start.slice(6), wrong: null } : undefined;
const reads = ['ready', 'unsaved', 'two'].includes(start) || many || far;
let asks = asking ? { id: tablet.id, name: tablet.name, kind: tablet.kind, lost: start === 'asks-lost', first_seen: tablet.first_seen } : null;
let state = asking ? 'cannot' : reads ? 'ready' : ['cannot', 'removed'].includes(start) ? start : 'none';
const vm = device('b', 'flex-pilot-vcn', 'computer', SEEN + 200);
let devices: Device[] = !reads ? [] : many ? [desk, laptop, lost, tablet] : start === 'two' ? [own, vm, desk] : far && start !== 'phone-none' ? [desk, own] : [desk];
// Where he can run, as the computer that has him says.
let list = start === 'two' ? [{ id: desk.id, name: desk.name }, { id: vm.id, name: vm.name }] : [];
let stay = false;
let cleared = false;
const machines = (): JakeMachines => (start === 'removed' && !cleared && state !== 'ready' ? { taken_off: true, list } : list.length ? { me: desk.id, on: desk.id, list } : {});
const him = () => ({ machines: machines(), settings: { stay } }) as unknown as JakeState;
let recovery = start === 'unsaved' ? 'unsaved' : reads ? 'saved' : 'none';
let codes = 0;
// The code a computer made stays in what it answers until the person says that it is saved.
let code: string | null = null;
// A removal the account has not answered yet: who stays, and how often it still fails.
let owed: { device: string; keep: string[]; fails: number } | null = null;
let asked = 0;

const view = (more: Record<string, unknown> = {}) => ({
  type: 'jake_devices', on: true, asked: !far ? 'here' : phone?.state === 'ready' ? 'key' : 'far', phone, state, me: desk.id, generation: 2, recovery, note: null, asks, account_has_jake: ['other', 'cannot', 'removed'].includes(start),
  devices: devices.map(({ id, name, kind, me, first_seen, listed_as }) => ({ id, name, kind, me, first_seen, listed_as, removing: owed ? !owed.keep.includes(id) : false })),
  pending: owed ? PENDING : null,
  alone_since: start === 'alone' ? SEEN + 400 : null,
  ...(code && !far ? { recovery_code: code } : {}),
  ...(state === 'joining' ? { code: 'M1Q7X-2ABCD-EFGH3-JK4N5', until: new Date(Date.now() + 599_000).toISOString(), wrong: null, qr: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path d="M0 0h8v8h-8z" fill="#fff"/><path d="M1 1h2v2h-2z"/></svg>' } : {}),
  ...more,
});
const refuse = (message: string) => Promise.reject(new Error(message));
const fresh = () => { recovery = 'unsaved'; code = `NEW${++codes}-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE`; return far ? { recovery_code: code } : {}; };

/** Who stays when `gone` is removed: the ones this device cannot tell apart from its additions first. */
function confirm(gone: Device) {
  const me = far ? own.id : desk.id;
  const staying = devices.filter((it) => it.id !== gone.id).map(({ id, key, kind, name, first_seen, listed_as }) => (
    { id, key, kind, name, first_seen, since: id !== me && (first_seen ?? Infinity) >= (gone.first_seen ?? 0), renamed: listed_as }));
  staying.sort((a, b) => Number(b.since) - Number(a.since) || (b.first_seen ?? 0) - (a.first_seen ?? 0));
  return { device: { id: gone.id, name: gone.name, kind: gone.kind, me: false }, me, ...(far ? { by: desk.id } : {}), staying, lost: start === 'reported' ? [laptop.id] : [], alone_since: start === 'alone' ? SEEN + 400 : null };
}

function remove(request: Record<string, unknown>) {
  const gone = devices.find((it) => it.id === request.device);
  if (!gone) return refuse('That device is not one of Jake\'s.');
  // The same button again finishes what it began, whatever it is pressed with.
  if (owed?.device === gone.id && owed.fails === 0) {
    devices = devices.filter((it) => owed!.keep.includes(it.id));
    owed = null;
    return Promise.resolve(view({ removed: gone.id, ...fresh() }));
  }
  if (owed?.device === gone.id) { owed.fails -= 1; return Promise.resolve(view()); }
  const keep = request.keep as { id: string; key: string }[] | undefined;
  if (!keep) return Promise.resolve(view({ confirm: confirm(gone) }));
  // Only what was shown is taken: each device with the key it was shown with.
  if (keep.some((it) => devices.find((one) => one.id === it.id)?.key !== it.key)) return refuse('That is not the list of devices this device showed you. Look at it again.');
  // Another device changed the list between the question and the answer: it is asked again.
  if (start === 'again' && asked++ === 0) return Promise.resolve(view({ confirm: confirm(gone), again: SAME_MOMENT }));
  if (start === 'lost') { owed = { device: gone.id, keep: keep.map((it) => it.id), fails: 0 }; return Promise.resolve(view()); }
  devices = devices.filter((it) => keep.some((one) => one.id === it.id));
  if (asks) { asks = null; state = 'ready'; }
  return Promise.resolve(view({ removed: gone.id, ...fresh() }));
}

const source = {
  // A demo source is asked as it is: the phone's own part is in the view above.
  kind: far ? 'account' : 'local',
  demo: far,
  desktop: null,
  command: (request: Record<string, unknown>) => {
    requests.push(request);
    if (request.type === 'jake') {
      if (request.op === 'first_computer') list = [...list].sort((a, b) => Number(b.id === request.computer) - Number(a.id === request.computer));
      if (request.op === 'settings') stay = (request.settings as { stay: boolean }).stay;
      return Promise.resolve(him());
    }
    switch (request.op) {
      case 'set_up': state = 'ready'; devices = [desk]; return Promise.resolve(view(fresh()));
      case 'recovery_saved': recovery = 'saved'; code = null; return Promise.resolve(view());
      case 'recovery_new': return Promise.resolve(view(fresh()));
      case 'find': return request.code === GOOD ? Promise.resolve(view({ device: { id: found.id, name: found.name, kind: found.kind, in: false } })) : refuse('This code does not belong to a device that is waiting.');
      case 'approve':
        if (request.code !== GOOD) return refuse('This code does not belong to a device that is waiting.');
        devices = [...devices, { ...found, first_seen: SEEN + 1000 }];
        return Promise.resolve(view({ approved: found.name }));
      case 'remove': return remove(request);
      case 'trust':
        if (request.device !== asks?.id) return refuse('This is not the question any more. Look again.');
        asks = null; state = 'ready'; return Promise.resolve(view());
      case 'start_over':
        if (request.confirm !== 'start over') return refuse('Type "start over" to delete Jake from your account and begin again.');
        state = 'ready'; devices = [desk]; return Promise.resolve(view(fresh()));
      case 'join':
        if (phone) phone = { ...phone, state: 'joining', code: 'M1Q7X-2ABCD-EFGH3-JK4N5', until: new Date(Date.now() + 599_000).toISOString() };
        else state = 'joining';
        return Promise.resolve(view());
      case 'forget': state = 'none'; cleared = true; window.dispatchEvent(new Event('cleared')); return Promise.resolve(view());
      case 'cancel':
        if (phone) phone = { id: phone.id, account: true, state: 'none', wrong: null };
        else state = 'none';
        return Promise.resolve(view());
      default: return Promise.resolve(view());
    }
  },
} as unknown as Source;

function Screen() {
  const [jake, setJake] = useState(him);
  // The computer says that something of his changed.
  useEffect(() => { const again = () => setJake(him()); window.addEventListener('cleared', again); return () => window.removeEventListener('cleared', again); }, []);
  return <JakeComputers source={source} machines={jake.machines ?? {}} stay={stay} onState={setJake} />;
}
createRoot(document.getElementById('root')!).render(<Screen />);
