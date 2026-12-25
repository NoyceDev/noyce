// A phone in a process of its own, for `lost-device-account.spec.ts`: the phone's own code as it
// is (its link to a computer, its pairings, Jake's devices and the lost-device step) with the
// account's real client, against the test's own account. One line of JSON in, one out:
// `{op, more}` is answered with `{ok}` or `{error}`.
import { register } from 'node:module';
import { createInterface } from 'node:readline';

register('../test/ts-resolve-hook.mjs', import.meta.url);
console.info = console.warn = () => undefined;
const { PHONE_ACCOUNT: account, PHONE_KEY: key } = process.env;
if (!/^http:\/\/127\.0\.0\.1:\d+$/.test(account ?? '')) throw new Error('only against an account on this computer');
// Before anything of the app is loaded: the account this phone is signed in to is the test's own.
Object.assign(process.env, { NEXT_PUBLIC_SUPABASE_URL: account, NEXT_PUBLIC_SUPABASE_PUBLISHABLE_KEY: key });

// What a browser has and Node has not. The store copies what it keeps, as IndexedDB does.
const [local, records] = [new Map(), new Map()];
const answer = (result) => { const request = { result }; setTimeout(() => request.onsuccess?.()); return request; };
const indexedDB = { open: () => answer({
  close() {}, createObjectStore() {},
  transaction() {
    const tx = { objectStore: () => ({
      get: (name) => answer(structuredClone(records.get(name))),
      put: (value, name) => { records.set(name, structuredClone(value)); return answer(name); },
      delete: (name) => { records.delete(name); return answer(undefined); },
    }) };
    setTimeout(() => tx.oncomplete?.(), 1);
    return tx;
  },
}) };
Object.assign(globalThis, {
  localStorage: { getItem: (k) => local.get(k) ?? null, setItem: (k, v) => local.set(k, String(v)), removeItem: (k) => local.delete(k) },
  matchMedia: () => ({ matches: true }),
  document: Object.assign(new EventTarget(), { hidden: false, visibilityState: 'visible' }),
  window: Object.assign(new EventTarget(), { setInterval, clearInterval, location: new URL(account) }),
  indexedDB,
});

const { RemoteLink } = await import('../app-ui/data/remote.ts');
const { supabase } = await import('../lib/supabase.ts');
const { jakeDevices } = await import('../app-ui/data/jake-devices.ts');
const { letInFrom, lostView, removeEverywhere } = await import('../app-ui/data/lost-device.ts');
const link = new RemoteLink();
let started = false;
const source = { kind: 'account', demo: false, desktop: null, connection: link, command: (request, reply, timeout = 20_000) => link.request(request, reply, undefined, timeout) };
const wait = (ms) => new Promise((resolve) => { setTimeout(resolve, ms); });
/** Whether the computer answers a question, not only that a line is open. */
const answers = async () => link.state === 'ready' && await link.request({ type: 'sessions', page: 1, limit: 5 }, 'sessions', undefined, 1500).then(() => true, () => false);
const state = async () => ({ state: link.state, reason: link.reason, desktop: link.desktopId, lost: link.hosts.filter((it) => it.lost).map((it) => it.id), signedIn: Boolean((await supabase.auth.getSession()).data.session), jake: records.get('jake')?.keys.map((it) => it.generation) ?? [] });

const ops = {
  async sign({ access_token, refresh_token }) {
    const { error } = await supabase.auth.setSession({ access_token, refresh_token });
    if (error) throw error;
  },
  /** Goes to a computer, or to the one it picks itself, and says where it stands after at most `ms`. */
  async go({ desktop, ms = 20_000, until = 'ready' }) {
    // As the app does it, which is also where it listens for being signed out.
    if (!started) { started = true; if (desktop) localStorage.setItem('noyce-active-host', desktop); link.start(); }
    else if (desktop && desktop !== link.desktopId) link.selectHost(desktop); else link.reconnect();
    return ops.wait({ ms, until });
  },
  async wait({ ms = 20_000, until = 'ready' }) {
    const since = performance.now();
    for (;;) {
      const there = until === 'ready' ? await answers() : until === 'closed' ? !await answers() : until === 'code' ? /: [0-9A-Z]{5}-[0-9A-Z]{5}$/.test(link.reason) : link.state === until;
      if (there || performance.now() - since > ms) return { there, ms: Math.round(performance.now() - since), ...await state() };
      await wait(50);
    }
  },
  state,
  jake: ({ op, ...more }) => jakeDevices(source, op, more),
  view: () => lostView(source),
  lose: (it) => removeEverywhere(source, it),
  letIn: (it) => letInFrom(source, it),
};
for await (const asked of createInterface({ input: process.stdin })) {
  const { op, more } = JSON.parse(asked);
  process.stdout.write(`${JSON.stringify(await ops[op](more ?? {}).then((ok) => ({ ok }), (error) => ({ error: String(error?.message ?? error) })))}\n`);
}
process.exit(0);
