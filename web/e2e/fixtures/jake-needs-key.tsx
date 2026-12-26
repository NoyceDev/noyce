import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { DemoJake } from '../../app-ui/data/demo-jake';
import { NEEDS_KEY } from '../../app-ui/data/jake-sealed';
import type { Source } from '../../app-ui/data/source';
import { Jake } from '../../app-ui/screens/Jake';
import { JakeSettings } from '../../app-ui/screens/JakeSettings';

// Jake on a phone that Remote let in, once he is in the account. Without his key the computer
// answers nothing of him (crates/daemon/src/jake/sealed.rs) and data/jake-sealed.ts says the one
// sentence, here as the source's answer. His devices are asked as before: there the phone shows
// its code. `__letIn()` is a computer that typed that code: from then on he is read.
// ?start=computer is his settings on a computer that has his key.
const computer = new URLSearchParams(location.search).get('start') === 'computer';
const requests: Record<string, unknown>[] = [];
let key = computer;
let joining = false;
Object.assign(window, { __requests: requests, __letIn: () => { key = true; } });

const jake = new DemoJake();
const desk = { id: 'a'.repeat(32), name: 'desk', kind: 'computer', me: computer, first_seen: 1_800_000_000, listed_as: null, removing: false };
const own = { id: 'c'.repeat(32), name: 'Phone cccc', kind: 'phone', me: false, first_seen: 1_800_000_060, listed_as: null, removing: false };
const devices = () => {
  const code = joining && !key ? { code: 'M1Q7X-2ABCD-EFGH3-JK4N5', until: new Date(Date.now() + 599_000).toISOString() } : {};
  const phone = computer ? undefined : { id: own.id, account: true, state: key ? 'ready' : joining ? 'joining' : 'none', wrong: null, ...code };
  return {
    type: 'jake_devices', on: true, asked: computer ? 'here' : key ? 'key' : 'far', phone, state: 'ready', me: desk.id, generation: 2, recovery: 'saved', note: null,
    account_has_jake: false, devices: key && !computer ? [desk, own] : [desk], pending: null, alone_since: null,
  };
};
const source = {
  // A demo source is asked as it is: what the phone keeps itself comes with the view.
  kind: computer ? 'local' : 'account',
  demo: !computer,
  desktop: null,
  approvals: () => Promise.resolve([]),
  projects: () => Promise.resolve([]),
  models: () => Promise.resolve([]),
  command: (request: Record<string, unknown>) => {
    requests.push(request);
    if (request.type === 'jake') {
      if (!key) return Promise.reject(new Error(NEEDS_KEY));
      const said = jake.command(request, 'This is a demo.') as Record<string, unknown>;
      return Promise.resolve(request.op === 'state' ? { ...said, keyed: true } : said);
    }
    if (request.op === 'join') joining = true;
    if (request.op === 'cancel') joining = false;
    return Promise.resolve(devices());
  },
} as unknown as Source;

function Page() {
  const [bar, setBar] = useState<HTMLElement | null>(null);
  const [settings, setSettings] = useState(computer);
  return (
    <div className="app" style={{ display: 'flex', flexDirection: 'column', height: '100dvh' }}>
      <header ref={setBar} style={{ minHeight: 48 }} />
      {settings
        ? <main className="set-content" aria-label={'Jake\u2019s settings'} style={{ overflow: 'auto' }}><JakeSettings source={source} connected={{}} onOpen={() => undefined} onMeet={() => undefined} />{!computer && <button type="button" className="btn outline" onClick={() => setSettings(false)}>Back to Jake</button>}</main>
        : <Jake source={source} bar={bar} onOpenChat={() => undefined} onOpenSettings={() => setSettings(true)} />}
    </div>
  );
}
createRoot(document.getElementById('root')!).render(<Page />);
