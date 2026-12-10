import assert from 'node:assert/strict';
import test, { after } from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
globalThis.document ??= { addEventListener() {}, visibilityState: 'visible' };
globalThis.window ??= { addEventListener() {} };
const { supabase } = await import(new URL('../lib/supabase.ts', import.meta.url));
const { AccountSource } = await import(new URL('../app-ui/data/account.ts', import.meta.url));

const sources = [];
// The link under test is driven by hand; its own connect loop would keep the process alive.
function quiet(link) { link.connect = async () => undefined; link.epoch += 1; clearTimeout(link.retry); }
function stubDirectory(counts) {
  supabase.auth.getSession = async () => ({ data: { session: { user: { id: 'u1', user_metadata: {} } } } });
  supabase.from = (name) => {
    const chain = { select: () => chain, eq: () => chain, order: () => chain, limit: () => chain, then: (ok, bad) => { counts[name] = (counts[name] || 0) + 1; return Promise.resolve({ data: [{ live_snapshot: { sessions: [] }, last_seen_at: new Date().toISOString() }], error: null }).then(ok, bad); } };
    return chain;
  };
}

test('a refresh while the link is down reads the directory once, not once per list', async () => {
  const counts = {};
  stubDirectory(counts);
  const source = new AccountSource();
  sources.push(source);
  quiet(source.link);
  await Promise.allSettled([source.chats(), source.limits(), source.today(), source.projects()]);
  assert.equal(counts.spawnt_desktops, 1);
});

test('opening a chat sends its request at once instead of after the account lookup', async () => {
  const counts = {};
  stubDirectory(counts);
  const pending = [];
  supabase.auth.getSession = () => new Promise((r) => { pending.push(r); });
  const source = new AccountSource();
  sources.push(source);
  quiet(source.link);
  source.link.state = 'ready';
  source.link.desktopId = 'd1';
  const asked = [];
  source.link.request = (value) => { asked.push(value.type); return new Promise(() => {}); };
  void source.messages('c1');
  assert.deepEqual(asked, ['chat']);
  for (const release of pending) release({ data: { session: null } });
});

after(async () => {
  // The link retries on its own; stop it so the test process can exit.
  await new Promise((r) => setTimeout(r, 50));
  for (const source of sources) { source.link.epoch += 1; clearTimeout(source.link.retry); }
  void supabase.auth.stopAutoRefresh();
  // The account client keeps its own timers alive; the results are already reported by now.
  setTimeout(() => process.exit(0), 200).unref();
});
