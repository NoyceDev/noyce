import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
globalThis.document ??= { addEventListener() {}, visibilityState: 'visible' };
globalThis.window ??= { addEventListener() {} };
globalThis.matchMedia ??= () => ({ matches: false });

const { supabase } = await import(new URL('../lib/supabase.ts', import.meta.url));
const { AccountSource } = await import(new URL('../app-ui/data/account.ts', import.meta.url));
const { RemoteLink } = await import(new URL('../app-ui/data/remote.ts', import.meta.url));
const { offlineChatStore } = await import(new URL('../app-ui/data/offline-history.ts', import.meta.url));

const sources = [];
function quiet(link) { link.connect = async () => undefined; link.epoch += 1; clearTimeout(link.retry); }

function makeEvent(id, turn, text) {
  return { event_id: id, turn_index: turn, role: 'user', content: text, tool_name: null, created_at: '2026-12-10T00:00:00Z' };
}

test('messages() preserves full conversation when offline history is disabled', async () => {
  supabase.auth.getSession = async () => ({ data: { session: { user: { id: 'u1', user_metadata: {} } } } });
  const origGetChat = offlineChatStore.getChat.bind(offlineChatStore);
  offlineChatStore.getChat = async () => null;
  try {
    const source = new AccountSource();
    sources.push(source);
    quiet(source.link);
    source.link.state = 'ready';
    source.link.desktopId = 'd1';

    const allEvents = [makeEvent('e1', 1, 'first'), makeEvent('e2', 2, 'second')];
    source.link.request = async (req) => {
      if (req.since) {
        return { type: 'chat', session_id: 'c1', delta: true, events: [allEvents[1]], cursor: '2:2' };
      }
      return { type: 'chat', session_id: 'c1', delta: false, events: [allEvents[0]], cursor: '1:1' };
    };

    const first = await source.messages('c1');
    assert.deepEqual(first.map((m) => m.id), ['e1']);

    const second = await source.messages('c1');
    assert.deepEqual(second.map((m) => m.id), ['e1', 'e2']);
  } finally {
    offlineChatStore.getChat = origGetChat;
  }
});

test('messages() does not set delta cursor from a short-limit read', async () => {
  supabase.auth.getSession = async () => ({ data: { session: { user: { id: 'u1', user_metadata: {} } } } });
  const origGetChat = offlineChatStore.getChat.bind(offlineChatStore);
  offlineChatStore.getChat = async () => null;
  try {
    const source = new AccountSource();
    sources.push(source);
    quiet(source.link);
    source.link.state = 'ready';
    source.link.desktopId = 'd1';

    const requests = [];
    source.link.request = async (req) => {
      requests.push(req);
      return { type: 'chat', session_id: 'c1', delta: false, events: [makeEvent('e2', 2, 'second')], cursor: '2:2' };
    };

    await source.messages('c1', undefined, 5);
    await source.messages('c1');
    assert.equal(requests[1].since, undefined);
    assert.equal(requests[1].after_turn, undefined);
  } finally {
    offlineChatStore.getChat = origGetChat;
  }
});

test('RemoteLink clears topic/offline store when forgetDevice runs on revoked request', async () => {
  const cleared = [];
  const origClearScope = offlineChatStore.clearScope.bind(offlineChatStore);
  offlineChatStore.clearScope = async (owner, desktopId) => { cleared.push([owner, desktopId]); };
  let forgotten = 0;
  const fakeSupabase = {
    auth: { getSession: async () => ({ data: { session: { user: { id: 'u1' } } } }) },
    from: (table) => {
      const chain = {
        select: () => chain,
        eq: () => chain,
        order: () => chain,
        limit: () => chain,
        abortSignal: () => chain,
        then: (ok, bad) => Promise.resolve({
          data: table === 'spawnt_desktops'
            ? [{ id: 'd1', name: 'Desk', last_seen_at: new Date().toISOString(), remote_enabled: true }]
            : [{ id: 'r1', state: 'pending', revoked: true, offer: null }],
          error: null,
        }).then(ok, bad),
      };
      return chain;
    },
  };
  try {
    const link = new RemoteLink({
      supabase: fakeSupabase,
      savedDevice: async () => null,
      enrollmentDevice: async () => {
        if (forgotten > 0) throw new Error('stop-loop');
        return { offer: { request_id: 'r1' }, enrollment: { publicHex: 'aa' } };
      },
      forgetDevice: async () => { forgotten += 1; },
      rememberDevice: async () => undefined,
      deviceProof: async () => 'proof',
      createChannel: async () => ({}),
      generateKeyPair: async () => ({}),
      openSocket: () => ({}),
    });
    await assert.rejects(
      link.findOffer('u1', 0),
      /stop-loop/,
    );
    assert.equal(forgotten, 1);
    assert.deepEqual(cleared, [['u1', 'd1']]);
  } finally {
    offlineChatStore.clearScope = origClearScope;
  }
});

after(async () => {
  await new Promise((r) => setTimeout(r, 50));
  for (const source of sources) { source.link.epoch += 1; clearTimeout(source.link.retry); }
  void supabase.auth.stopAutoRefresh();
  setTimeout(() => process.exit(0), 200).unref();
});
