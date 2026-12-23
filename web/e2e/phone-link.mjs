// The phone's own link code in a process of its own, for `remote-return.spec.ts`: Node reads the
// app's TypeScript as it is, which Playwright's compiler does not. One line in, one line out:
// `pair` and `back` answer with how many ms it took until the desktop answered a question.
import { register } from 'node:module';
import { createInterface } from 'node:readline';

register('../test/ts-resolve-hook.mjs', import.meta.url);
console.info = console.warn = () => undefined;
const [, , directory, line, owner, desktop, delay] = process.argv;
const kept = new Map();
Object.assign(globalThis, {
  localStorage: { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v), removeItem: (k) => kept.delete(k) },
  matchMedia: () => ({ matches: true }),
});
const { RemoteLink } = await import('../app-ui/data/remote.ts');
const { createChannel, generateKeyPair } = await import('../lib/remote-crypto.mjs');
const { deviceProof } = await import('../lib/remote-device.ts');
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// The account's directory, as far from the phone as the relay is.
const from = (table) => {
  const where = new URLSearchParams();
  const read = async () => { await wait(2 * Number(delay)); return { data: await (await fetch(`${directory}/rest/v1/${table}?${where}`)).json(), error: null }; };
  const chain = {
    select: () => chain, abortSignal: () => chain,
    eq: (key, value) => { where.set(key, `eq.${value}`); return chain; },
    insert: async (row) => { await fetch(`${directory}/rest/v1/${table}`, { method: 'POST', body: JSON.stringify(row) }); return { error: null }; },
    then: (ok, bad) => read().then(ok, bad),
  };
  return chain;
};
let saved;
const link = new RemoteLink({
  supabase: { auth: { getSession: async () => ({ data: { session: { user: { id: owner } } } }) }, from },
  savedDevice: async () => saved,
  enrollmentDevice: async () => {
    const id = crypto.randomUUID().replaceAll('-', '');
    return saved ??= { offer: { owner_id: owner, desktop_id: desktop, request_id: id, room: id, key: '', relay: '', protocol_version: 3 }, enrollment: await generateKeyPair() };
  },
  forgetDevice: async () => { saved = undefined; },
  rememberDevice: async (offer, secret) => {
    const bytes = Uint8Array.from(secret.match(/../g), (it) => parseInt(it, 16));
    saved = { offer, proofKey: await crypto.subtle.importKey('raw', bytes, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']) };
    return saved.proofKey;
  },
  deviceProof, createChannel, generateKeyPair,
  openSocket: (url) => { const it = new URL(url); it.host = line; return new WebSocket(it); },
});

/** Until the desktop answers again. */
async function answered() {
  const since = performance.now();
  for (;;) {
    if (link.state === 'ready' && await link.request({ type: 'sessions', page: 1, limit: 5 }, 'sessions', undefined, 1500).then(() => true, () => false)) return Math.round(performance.now() - since);
    if (performance.now() - since > 60_000) return `still ${link.state}: ${link.reason}`;
    await wait(10);
  }
}
for await (const asked of createInterface({ input: process.stdin })) {
  if (asked === 'pair') link.reconnect(); else link.cameBack(60_000);
  process.stdout.write(`${JSON.stringify(await answered())}\n`);
}
process.exit(0);
