import { createRoot } from 'react-dom/client';
import { JakeDevices } from '../../app-ui/screens/JakeDevices';
import { LostDevice, WaitingHere } from '../../app-ui/screens/LostDevice';
import type { Source } from '../../app-ui/data/source';

// "Lost a device?" with an account that answers like the real one. ?start= says where it stands:
// fresh, down (the account does not answer), twins (two computers of one name), after (a step was
// taken: a device waits, one still has Jake's key), jake (below Jake's own list), old (no step yet).
// ?far=1 is a phone or browser.
const params = new URLSearchParams(location.search);
const start = params.get('start') ?? 'fresh';
const far = params.has('far');
const id = (letter: string) => letter.repeat(32);
const sent: Record<string, unknown>[] = [];
Object.assign(window, { __sent: sent });

const me = { id: id('a'), name: 'desk', kind: 'computer', me: true };
const laptop = { id: id('b'), name: start === 'twins' ? 'desktop' : 'laptop', kind: 'computer', me: false };
const phone = { id: id('c'), name: 'Phone cccc', kind: 'phone', me: false };
let jakes = [me, laptop, phone];
let down = start === 'down';
let left = start === 'after' ? [{ id: laptop.id, name: laptop.name }] : [];
let step = start === 'after' ? 1 : 0;
let readJake = start === 'after';
let owed: { name: string; message: string } | null = null;
let asking = start === 'after' ? [{ computer: id('e'), computer_name: 'tower', id: id('f'), name: 'Phone 0f0f', code: 'CDXHP-WZ2BM' }] : [];
Object.assign(window, { __back: () => { down = false; } });

const view = () => ({
  type: 'lost_device', signed_in: true, set_up: start !== 'old', offline: down, step, name: step ? laptop.name : null, at: step ? '2026-12-26T10:00:00Z' : null, me: id('1'),
  computers: [
    { id: id('1'), name: 'desk', last_seen_at: new Date().toISOString() },
    { id: id('2'), name: laptop.name, last_seen_at: new Date(Date.now() - 7_200_000).toISOString() },
    ...(start === 'twins' ? [{ id: id('3'), name: 'desktop', last_seen_at: new Date(Date.now() - 86_400_000).toISOString() }] : []),
  ],
  owed, jake_left: left, asking, read_jake: readJake,
});
const jake = (more: Record<string, unknown> = {}) => ({ type: 'jake_devices', on: true, asked: 'here', state: 'ready', me: me.id, devices: jakes, recovery: 'saved', note: null, ...more });

const source = {
  kind: far ? 'account' : 'local', demo: true, connection: undefined,
  desktop: {
    get: async () => view(),
    post: async (_path: string, body: Record<string, unknown>) => {
      sent.push(body);
      if (body.type === 'vouch') { asking = []; return view(); }
      if (down) { owed = { name: String(body.name), message: 'Your account could not be reached. This is done as soon as it can be.' }; return { ...view(), done: false }; }
      owed = null; step += 1; readJake ||= Boolean(body.jake);
      left = jakes.filter((it) => it.id === body.jake).map(({ id: its, name }) => ({ id: its, name }));
      return { ...view(), done: true };
    },
  },
  command: async (request: Record<string, unknown>) => {
    if (request.op !== 'look') sent.push(request);
    if (request.op === 'remove') {
      const gone = jakes.find((it) => it.id === request.device)!;
      if (!request.keep) return jake({ confirm: { device: gone, me: me.id, alone_since: null, staying: jakes.filter((it) => it !== gone).map((it) => ({ ...it, key: `${it.id}${it.id}`, first_seen: 1_790_000_000, since: false, renamed: null })) } });
      jakes = jakes.filter((it) => it !== gone); left = [];
      return jake({ removed: gone.id, recovery_code: 'NEW1-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE' });
    }
    return jake();
  },
} as unknown as Source;

const acted = (body: Record<string, unknown>) => { sent.push(body); };
createRoot(document.getElementById('root')!).render(start === 'jake' ? <JakeDevices source={source} /> : (
  <>
    {start === 'after' && <WaitingHere waiting={[{ id: id('9'), name: 'Phone 9999', code: 'M1Q7X-2ABCD' }]} unchecked busy={false} onAct={acted} />}
    <LostDevice source={source} />
  </>
));
