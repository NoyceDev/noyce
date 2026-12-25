import { createRoot } from 'react-dom/client';
import { JakeDevices } from '../../app-ui/screens/JakeDevices';
import type { Source } from '../../app-ui/data/source';

// Settings > Jake > Who can read him, on a computer that answers like the real one: a new device
// is found by its code, let in with one yes, removed with a new recovery code. With ?start=phone-*
// it is a phone or browser that asks such a computer: what the phone keeps itself comes with the
// view, as data/jake-devices.ts adds it (that file has its own test, web/test/jake-devices-middle).
const GOOD = 'BGNTZ-49EKR-X27CH-P9XA1';
const start = new URLSearchParams(location.search).get('start') ?? 'none';
const requests: Record<string, unknown>[] = [];
(window as unknown as { __requests: typeof requests }).__requests = requests;

const desk = { id: 'a'.repeat(32), name: 'desk', kind: 'computer', me: true };
const far = start.startsWith('phone');
const own = { id: 'c'.repeat(32), name: 'Phone cccc', kind: 'phone', me: false };
let phone: { id: string; account: boolean; state: string; code?: string; until?: string; wrong: null } | undefined = far
  ? { id: own.id, account: true, state: start.slice(6), wrong: null } : undefined;
let state = start === 'ready' || start === 'unsaved' || far ? 'ready' : 'none';
let devices = state === 'ready' ? (far && start !== 'phone-none' ? [desk, own] : [desk]) : [];
let recovery = start === 'unsaved' ? 'unsaved' : state === 'ready' ? 'saved' : 'none';
let codes = 0;

const view = (more: Record<string, unknown> = {}) => ({
  type: 'jake_devices', on: true, asked: !far ? 'here' : phone?.state === 'ready' ? 'key' : 'far', phone, state, me: desk.id, devices, recovery, note: null, account_has_jake: start === 'other',
  ...(state === 'joining' ? { code: 'M1Q7X-2ABCD-EFGH3-JK4N5', until: new Date(Date.now() + 599_000).toISOString(), wrong: null, qr: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path d="M0 0h8v8h-8z" fill="#fff"/><path d="M1 1h2v2h-2z"/></svg>' } : {}),
  ...more,
});
const refuse = (message: string) => Promise.reject(new Error(message));

const source = {
  // A demo source is asked as it is: the phone's own part is in the view above.
  kind: far ? 'account' : 'local',
  demo: far,
  desktop: null,
  command: (request: Record<string, unknown>) => {
    requests.push(request);
    const code = () => `NEW${++codes}-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE`;
    switch (request.op) {
      case 'set_up': state = 'ready'; devices = [desk]; recovery = 'unsaved'; return Promise.resolve(view({ recovery_code: code() }));
      case 'recovery_saved': recovery = 'saved'; return Promise.resolve(view());
      case 'recovery_new': recovery = 'unsaved'; return Promise.resolve(view({ recovery_code: code() }));
      case 'find': return request.code === GOOD ? Promise.resolve(view({ device: { id: 'b'.repeat(32), name: 'flex-pilot-vcn', kind: 'computer' } })) : refuse('This code does not belong to a device that is waiting.');
      case 'approve':
        if (request.code !== GOOD) return refuse('This code does not belong to a device that is waiting.');
        devices = [...devices, { id: 'b'.repeat(32), name: 'flex-pilot-vcn', kind: 'computer', me: false }];
        return Promise.resolve(view({ approved: 'flex-pilot-vcn' }));
      case 'remove': devices = devices.filter((it) => it.id !== request.device); recovery = 'unsaved'; return Promise.resolve(view({ recovery_code: code() }));
      case 'start_over':
        if (request.confirm !== 'start over') return refuse('Type "start over" to delete Jake from your account and begin again.');
        devices = [desk]; recovery = 'unsaved'; return Promise.resolve(view({ recovery_code: code() }));
      case 'join':
        if (phone) phone = { ...phone, state: 'joining', code: 'M1Q7X-2ABCD-EFGH3-JK4N5', until: new Date(Date.now() + 599_000).toISOString() };
        else state = 'joining';
        return Promise.resolve(view());
      case 'cancel':
        if (phone) phone = { id: phone.id, account: true, state: 'none', wrong: null };
        else state = 'none';
        return Promise.resolve(view());
      default: return Promise.resolve(view());
    }
  },
} as unknown as Source;

createRoot(document.getElementById('root')!).render(<JakeDevices source={source} />);
