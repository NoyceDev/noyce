import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Jake } from '../../app-ui/screens/Jake';
import type { Reply, Source } from '../../app-ui/data/source';
import { announceChange } from '../../app-ui/data/changes';
import { JakeAccount, type JakeCloud } from '../../app-ui/data/jake-account';
import { lock } from '../../lib/jake-device.mjs';
import { itemName, type JakeItemRow } from '../../lib/jake-vault.mjs';
import rows from '../../../fixtures/jake/items-v1.json';

// His screen on a phone with every computer off: the real reading, the real sealing and the
// browser's own storage, with an account that is kept here. ?start=stranger is a phone nobody let in,
// ?start=offline one with no network, which has only what it kept.
const start = new URLSearchParams(location.search).get('start') ?? '';
const account = '6f1c0d6e-1111-4222-8333-944455556666', me = 'b'.repeat(32);
const key = { generation: 1, secret: '05'.repeat(32), names: '08'.repeat(32) };
const there = new Map<string, JakeItemRow>();
const inbox = new Map<string, { taken: boolean }>();
let position = 0;
async function put(name: string, value: unknown) {
  const hashed = await itemName(key, name), version = (there.get(hashed)?.version ?? 0) + 1;
  const sealed = await lock(key.secret, `noyce-jake-item-v1|${account}|1|1|${hashed}|${version}|0`, JSON.stringify({ name, value }), crypto.getRandomValues(new Uint8Array(16)));
  there.set(hashed, { name: hashed, version, generation: 1, format: 1, position: position += 1, deleted: false, sealed });
}
const online = <T,>(it: () => T) => (start === 'offline' ? Promise.reject(new Error('no network')) : ready.then(it));
const cloud: JakeCloud = {
  holder: () => online(() => ({ generation: 1, position, swept: 0 })),
  items: (which, most) => online(() => {
    const all = [...there.values()].sort((a, b) => a.position - b.position);
    return ('above' in which ? all.filter((it) => it.position > which.above) : all.filter((it) => it.position < which.below).reverse()).slice(0, most);
  }),
  taken: (ids) => online(() => ids.filter((id) => inbox.get(id)?.taken)),
  send: (_, it) => online(() => { if (!inbox.has(it.id)) inbox.set(it.id, { taken: false }); }),
};
const ready = (async () => {
  if (start === 'offline') return;
  for (const [name, row] of Object.entries(rows)) await put(`row/${name}`, row);
  await put('memory/me', 'Tea, no sugar.');
  await put('said/s1', { text: 'Two things, and NOY-3 waits for you.', at: '2026-12-20T09:10:30Z' });
})();
let jake: JakeAccount | null = null;
const source = {
  kind: 'account', desktop: null, connection: { state: 'offline', reason: 'Your desktop is offline.', onChange: () => () => undefined },
  approvals: () => Promise.resolve([]),
  openJake: () => {
    jake ??= new JakeAccount({ live: () => false, host: () => '', changed: () => announceChange(source, ['jake']), cloud: () => cloud, ownKey: () => Promise.resolve({ owner: account, id: me, keys: start === 'stranger' ? [] : [key], floor: 1, cannot: false, said: null }) });
    return jake.open();
  },
  command: (request: Record<string, unknown>): Promise<Reply> => {
    const off = () => Promise.reject(new Error('Your desktop is offline.'));
    return request.type === 'jake' && jake ? jake.command(request, off) : off();
  },
} as unknown as Source;
Object.assign(window, {
  __inbox: () => inbox.size,
  /** The computer is on again: it takes what waits and writes it down. */
  __takes: async (id: string, text: string) => { for (const it of inbox.values()) it.taken = true; await put(`row/jake_message/${id}`, { id, text, created_at: '2026-12-20 12:01:00+00:00', about: null, error: null }); },
});

function Page() {
  const [bar, setBar] = useState<HTMLElement | null>(null);
  const [settings, setSettings] = useState(false);
  return <div className="app" style={{ display: 'flex', flexDirection: 'column', height: '100dvh' }}><header ref={setBar} style={{ minHeight: 48 }} />{settings && <p>Settings opened</p>}<Jake source={source} bar={bar} onOpenChat={() => undefined} onOpenSettings={() => setSettings(true)} /></div>;
}
createRoot(document.getElementById('root')!).render(<Page />);
