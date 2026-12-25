// A phone in a process of its own, for `jake-account.spec.ts`: the phone's own code for Jake's
// devices (app-ui/data/jake-devices.ts with lib/jake-device.mjs), the account's real client
// against the test's own account, and the phone's own link to a computer. Node reads the app's
// TypeScript as it is, which Playwright's compiler does not. One line of JSON in, one out:
// `{op, more}` is asked as the screen asks it and answers `{ok: view}` or `{error: message}`.
// `pair` connects to the computer, `kept` says what the phone keeps, without any key.
// For Jake himself: `jake` asks as the app does (sealed with his key when the phone has it),
// `plain` sends a request in the open as any device that Remote let in can, `raw` seals with the
// key the phone holds without looking for a newer one, `replay` sends the last sealed request
// once more, and `timed` says how long one request takes.
import { register } from 'node:module';
import { createInterface } from 'node:readline';

register('../test/ts-resolve-hook.mjs', import.meta.url);
console.info = console.warn = () => undefined;
const { PHONE_DIRECTORY: directory, PHONE_RELAY: relay, PHONE_OWNER: owner, PHONE_DESKTOP: desktop, PHONE_ACCOUNT: account, PHONE_KEY: key, PHONE_TOKEN: token } = process.env;
// Before anything of the app is loaded: the account this phone is signed in to is the test's own.
Object.assign(process.env, { NEXT_PUBLIC_SUPABASE_URL: account, NEXT_PUBLIC_SUPABASE_PUBLISHABLE_KEY: key });

// What a browser has and Node has not. The store copies what it keeps, as IndexedDB does.
const [local, records] = [new Map(), new Map()];
const later = (run) => setTimeout(run, 0);
const indexedDB = { open() {
  const opened = { result: {
    close() {}, createObjectStore() {},
    transaction() {
      const tx = { objectStore: () => ({
        get: (name) => ({ result: structuredClone(records.get(name)) }),
        put: (value, name) => { records.set(name, structuredClone(value)); return { result: name }; },
      }) };
      later(() => tx.oncomplete?.());
      return tx;
    },
  } };
  later(() => opened.onsuccess?.());
  return opened;
} };
Object.assign(globalThis, {
  localStorage: { getItem: (k) => local.get(k) ?? null, setItem: (k, v) => local.set(k, v), removeItem: (k) => local.delete(k) },
  matchMedia: () => ({ matches: true }),
  indexedDB,
});

const { RemoteLink } = await import('../app-ui/data/remote.ts');
const { createChannel, generateKeyPair } = await import('../lib/remote-crypto.mjs');
const { deviceProof } = await import('../lib/remote-device.ts');
const { supabase } = await import('../lib/supabase.ts');
const { jakeDevices } = await import('../app-ui/data/jake-devices.ts');
const { JakeSealed } = await import('../app-ui/data/jake-sealed.ts');
const { numberOf, openAnswer, openWith, sealRequest } = await import('../lib/jake-remote.mjs');
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// The account's list of computers is a stand-in, as in phone-link.mjs. Jake's tables are not:
// those go through the account's own client above.
const from = (table) => {
  const where = new URLSearchParams();
  const chain = {
    select: () => chain, abortSignal: () => chain,
    eq: (name, value) => { where.set(name, `eq.${value}`); return chain; },
    insert: async (row) => { await fetch(`${directory}/rest/v1/${table}`, { method: 'POST', body: JSON.stringify(row) }); return { error: null }; },
    then: (ok, bad) => fetch(`${directory}/rest/v1/${table}?${where}`).then(async (it) => ({ data: await it.json(), error: null })).then(ok, bad),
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
  openSocket: (url) => { const it = new URL(url); it.host = relay; return new WebSocket(it); },
});
const source = { kind: 'account', demo: false, command: (request, reply, timeout = 30_000) => link.request(request, reply, undefined, timeout) };
// This phone's keys for notifications, made as lib/push-key.ts makes them: one for every chat,
// and for what Jake writes one for each key of his.
const random = (bytes) => Array.from(crypto.getRandomValues(new Uint8Array(bytes)), (it) => it.toString(16).padStart(2, '0')).join('');
const chats = { kid: random(16), key: random(32) };
const own = new Map();
// Notifications are allowed on this phone from its first `push` on, so the requests before it can be counted.
let notifies = false;
// As the account source wires it: what is Jake's goes sealed when this phone has his key.
const sealedJake = new JakeSealed({ host: () => link.desktopId, pushKey: async (madeFor) => (notifies && madeFor ? own.get(madeFor) ?? own.set(madeFor, random(32)).get(madeFor) : null) });
link.jake = (value, type, ms, raw) => sealedJake.ask(value, type, ms, raw);
// Every request that goes out is counted, to see what one message to him costs.
let sent = 0;
const send = link.dispatch.bind(link);
link.dispatch = (...it) => { sent += 1; return send(...it); };

/** As the app asks him. */
async function jake(more) {
  const from = sent;
  const reply = await link.request({ type: 'jake', ...more }, 'jake', undefined, 30_000);
  return { reply, sent: sent - from };
}
/** The median time of one request, of `n`. */
async function timed({ n, request }) {
  const from = sent;
  const took = [];
  for (let i = 0; i < n; i += 1) {
    const start = performance.now();
    await link.request(request, request.type, undefined, 30_000);
    took.push(performance.now() - start);
  }
  return { median: took.sort((a, b) => a - b)[Math.floor(n / 2)], sent: sent - from };
}
// A device that keeps the key it has and asks with it, whatever the account says meanwhile.
let session, last;
async function raw({ request, fresh }) {
  const mine = records.get('jake');
  const key = mine?.keys.at(-1);
  if (!key) throw new Error('This phone has no key of his.');
  if (fresh || !session) {
    const opened = await send({ type: 'jake', op: 'open' }, 'jake');
    session = { id: opened.session, prefix: crypto.randomUUID().replaceAll('-', '').slice(0, 16), count: 0 };
  }
  const numbers = { computer: session.id, phone: numberOf(session.prefix, session.count += 1) };
  last = await sealRequest(key, mine.offer.owner_id, numbers, request);
  return openAnswer(key, mine.offer.owner_id, numbers, await send(last, 'jake'));
}
/** As the app does on every connection once notifications are allowed: the key for every chat's notifications. */
async function push() {
  notifies = true;
  return link.request({ type: 'push_key', ...chats }, 'push_key', undefined, 30_000);
}
/** What is inside a request of this phone that the computer kept as it came: only his key opens it. */
async function inside({ computer, phone, sealed }) {
  const mine = records.get('jake');
  return JSON.parse(await openWith('ask', mine.keys.at(-1), mine.offer.owner_id, { computer, phone }, sealed));
}
const ops = {
  pair: () => paired(), kept: async () => kept(), jake, timed, raw, push, inside,
  // This phone's keys for notifications, for the test to look for on the computer.
  keys: async () => ({ chats: chats.key, own: [...own.values()] }),
  plain: (request) => send(request, request.type),
  replay: () => send(last, 'jake'),
};

/** Until the computer answers. */
async function paired() {
  const signedIn = await supabase.auth.setSession({ access_token: token, refresh_token: 'none' });
  if (signedIn.error) throw new Error('the phone could not sign in to the test account');
  link.reconnect();
  for (const end = Date.now() + 60_000; Date.now() < end; await wait(20)) {
    if (link.state === 'ready' && await link.request({ type: 'sessions', page: 1, limit: 5 }, 'sessions', undefined, 1500).then(() => true, () => false)) return true;
  }
  throw new Error(`the phone is still ${link.state}: ${link.reason}`);
}
/** What the phone keeps, by number and id only. */
function kept() {
  const it = records.get('jake');
  return it ? { id: it.id, generations: it.keys.map((one) => one.generation), members: (it.members ?? []).map((one) => one.id), known: Object.keys(it.known ?? {}), alone_since: it.alone_since ?? null, joining: Boolean(it.code) } : null;
}

for await (const asked of createInterface({ input: process.stdin })) {
  const { op, more } = JSON.parse(asked);
  const done = ops[op] ? ops[op](more) : jakeDevices(source, op, more);
  process.stdout.write(`${JSON.stringify(await done.then((ok) => ({ ok }), (error) => ({ error: String(error?.message ?? error), refusal: error?.reply?.code })))}\n`);
}
process.exit(0);
