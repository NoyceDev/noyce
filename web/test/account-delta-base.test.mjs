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

test('a push wakes the app: the link is made again, and the new messages are saved before it says so', async () => {
  supabase.auth.getSession = async () => ({ data: { session: { user: { id: 'u1', user_metadata: {} } } } });
  const kept = {};
  for (const name of ['getTopic', 'saveTopic', 'getChat', 'saveChat', 'pruneDeletedChats']) kept[name] = offlineChatStore[name];
  const saved = [];
  offlineChatStore.getTopic = async () => null;
  offlineChatStore.saveTopic = async () => undefined;
  offlineChatStore.pruneDeletedChats = async () => undefined;
  offlineChatStore.getChat = async () => null;
  offlineChatStore.saveChat = async (_scope, chat, messages) => { saved.push([chat.id, messages.at(-1).text]); return { saved: true, savedAt: new Date().toISOString() }; };
  try {
    const source = new AccountSource();
    sources.push(source);
    quiet(source.link);
    source.link.desktopId = 'd1';
    source.link.state = 'offline';
    let made = 0;
    source.link.connect = async () => { made += 1; source.link.state = 'connecting'; setTimeout(() => { source.link.state = 'ready'; source.link.listeners.forEach((fn) => fn()); }, 20); };
    source.link.request = async (req) => (req.type === 'sessions'
      ? { type: 'sessions', sessions: [{ id: 'c1', agent: 'codex', title: 'Cart', last_activity_at: '2026-12-10T00:00:00Z' }], cursor: '1' }
      : { type: 'chat', session_id: 'c1', events: [makeEvent('e1', 1, 'All tests pass')], cursor: '1:1' });
    await source.wake();
    assert.equal(made, 1);
    assert.deepEqual(saved, [['c1', 'All tests pass']]);
  } finally { Object.assign(offlineChatStore, kept); }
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

test('chat, source, and artifact images stay available offline within their chat and host', async () => {
  const save = offlineChatStore.saveAttachment;
  const get = offlineChatStore.getAttachment;
  const entries = new Map();
  let acknowledge;
  offlineChatStore.saveAttachment = async (scope, chatId, key, payload) => {
    entries.set(JSON.stringify([scope, chatId, key]), payload);
    acknowledge?.();
  };
  offlineChatStore.getAttachment = async (scope, chatId, key) => entries.get(JSON.stringify([scope, chatId, key]));
  try {
    const source = new AccountSource();
    sources.push(source);
    quiet(source.link);
    source.link.state = 'ready';
    source.link.desktopId = 'd-images';
    supabase.auth.getSession = async () => ({ data: { session: { user: { id: 'u-images' } } } });
    const request = { type: 'chat_image', session_id: 'chat', event_id: 'event', index: 1 };
    const image = { type: 'chat_image', event_id: 'event', index: 1, data_url: 'data:image/png;base64,AAAA' };
    const sourceImage = { type: 'repo_file', session_id: 'chat', path: 'source.png', name: 'source.png', kind: 'image', data_url: image.data_url };
    const artifact = { path: 'artifact.png', title: 'Chart', kind: 'image', status: 'referenced', data_url: image.data_url };
    const artifacts = { type: 'artifacts', session_id: 'chat', artifacts: [artifact, { path: 'notes.md', kind: 'markdown', status: 'referenced' }] };
    source.link.request = async (req, _reply, matches) => {
      if (req.type === 'repo_file') return sourceImage;
      if (req.type === 'artifacts') return artifacts;
      assert.equal(matches({ ...image, index: 0 }), false);
      assert.equal(matches(image), true);
      return image;
    };
    const sourceRequest = { type: 'repo_file', session_id: 'chat', path: 'source.png' };
    const artifactRequest = { type: 'artifacts', session_id: 'chat' };
    for (const req of [request, sourceRequest, artifactRequest]) {
      const saved = new Promise((resolve) => { acknowledge = resolve; });
      await source.command(req, req.type);
      await saved;
    }
    source.link.state = 'connecting';
    source.link.request = async () => { throw new Error('Unexpected network request'); };
    assert.deepEqual(await source.command(request, 'chat_image'), image);
    assert.equal((await source.command(sourceRequest, 'repo_file')).data_url, image.data_url);
    assert.deepEqual((await source.command(artifactRequest, 'artifacts')).artifacts, [artifact]);
    await assert.rejects(source.command({ ...request, session_id: 'other-chat' }, 'chat_image'), /Connect to your desktop/);
    source.link.desktopId = 'other-host';
    await assert.rejects(source.command(request, 'chat_image'), /Connect to your desktop/);
  } finally {
    offlineChatStore.saveAttachment = save;
    offlineChatStore.getAttachment = get;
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

// The owner's report: the phone listed a chat's subagents as chats, the desktop did not. A computer
// on an older Noyce sends the subagents of a chat started in Noyce as rows of their own too.
test('chats() never lists a subagent as a chat: the whole list, what changed since, and the saved list', async () => {
  supabase.auth.getSession = async () => ({ data: { session: { user: { id: 'u1', user_metadata: {} } } } });
  const kept = {};
  for (const name of ['getTopic', 'saveTopic', 'getChat', 'saveChat', 'pruneDeletedChats', 'listChats']) kept[name] = offlineChatStore[name];
  let topic = null;
  offlineChatStore.getTopic = async () => topic;
  offlineChatStore.saveTopic = async (_scope, _name, data, cursor) => { topic = { data, cursor, savedAt: '' }; };
  offlineChatStore.pruneDeletedChats = async () => undefined;
  offlineChatStore.getChat = async () => null;
  offlineChatStore.saveChat = async () => ({ saved: true, savedAt: new Date().toISOString() });
  offlineChatStore.listChats = async () => ({ chats: [], savedAtByChat: {} });
  const phone = (state) => {
    const source = new AccountSource();
    sources.push(source);
    quiet(source.link);
    source.link.state = state;
    source.link.desktopId = 'd1';
    source.ownerId = 'u1';
    source.snap = async () => ({});
    return source;
  };
  try {
    const helper = { id: 'claude-code:agent-1', agent: 'claude-code', title: 'Check the redirect URLs', parent_session_id: 'claude-code:native', last_event_at: '2026-12-10T00:00:05Z' };
    // A chat started in Noyce is listed under Noyce's id; its subagent names the agent's own session.
    const chat = { id: 'claude-code-1', agent: 'claude-code', title: 'Fix sign-in', alias_ids: ['claude-code:native'], last_event_at: '2026-12-10T00:00:04Z', subagents: [helper] };
    const listed = (chats) => chats.map((c) => [c.title, c.subagents.map((s) => s.title)]);
    const want = [['Fix sign-in', ['Check the redirect URLs']]];
    const source = phone('ready');
    const asked = [];
    source.link.request = async (req) => {
      if (req.type !== 'sessions') return { type: 'chat', session_id: req.session_id, events: [], cursor: '1:1' };
      asked.push(req.since);
      return req.since
        ? { type: 'sessions', delta: true, deleted: [], sessions: [helper], cursor: '1:2' }
        : { type: 'sessions', sessions: [helper, chat], cursor: '1:1' };
    };
    assert.deepEqual(listed(await source.chats()), want);
    assert.deepEqual(listed(await source.chats()), want);
    assert.deepEqual(asked, [undefined, '1:1'], 'the second read asks only for what changed');
    assert.deepEqual(listed(topic.data), want, 'saved for the next start without it');

    // A list saved while this app still kept such rows: gone when the app starts, before the computer answers.
    const row = (raw, subagents = []) => ({ id: raw.id, title: raw.title, agent: 'claude-code', project: 'p', state: 'idle', lastAt: raw.last_event_at, ...(raw.parent_session_id && { parentSessionId: raw.parent_session_id }), subagents });
    topic = { data: [row(helper), row(chat, [row(helper)])], savedAt: '' };
    assert.deepEqual(listed(await phone('offline').chats()), want);
  } finally { Object.assign(offlineChatStore, kept); }
});

after(async () => {
  await new Promise((r) => setTimeout(r, 50));
  for (const source of sources) { source.link.epoch += 1; clearTimeout(source.link.retry); }
  void supabase.auth.stopAutoRefresh();
  setTimeout(() => process.exit(0), 200).unref();
});

test('messages() sends after_seq from persisted offline lastSeq across reconnect', async () => {
  const prevStorage = globalThis.localStorage;
  const mem = new Map([['noyce-last-link', JSON.stringify({ owner: 'u1', desktopId: 'd1' })]]);
  globalThis.localStorage = {
    getItem: (k) => mem.get(k) ?? null,
    setItem: (k, v) => mem.set(k, v),
    removeItem: (k) => mem.delete(k),
  };
  const origGetChat = offlineChatStore.getChat.bind(offlineChatStore);
  offlineChatStore.getChat = async () => ({
    chat: { id: 'c-seq', title: 'Seq Chat', agent: 'codex', project: 'p', state: 'idle', lastAt: '2026-12-10T00:00:00Z', subagents: [] },
    messages: [{ id: 'e1', role: 'user', text: 'one', tool: null, at: '2026-12-10T00:00:00Z', seq: 11 }],
    hasMoreOnDesktop: false,
    savedAt: '2026-12-10T00:00:00Z',
    lastSeq: 11,
  });
  try {
    const source = new AccountSource();
    sources.push(source);
    quiet(source.link);
    source.link.state = 'ready';
    source.link.desktopId = 'd1';

    const requests = [];
    source.link.request = async (req) => {
      requests.push(req);
      return {
        type: 'chat',
        session_id: 'c-seq',
        delta: true,
        after_seq: 11,
        last_seq: 12,
        events: [{ ...makeEvent('e2', 2, 'two'), seq: 12 }],
        cursor: '9:2',
      };
    };

    const msgs = await source.messages('c-seq');
    assert.equal(requests[0].after_seq, 11);
    assert.deepEqual(msgs.map((m) => [m.id, m.seq]), [['e1', 11], ['e2', 12]]);
  } finally {
    offlineChatStore.getChat = origGetChat;
    globalThis.localStorage = prevStorage;
  }
});

test('chats() returns cached offline sessions immediately at cold boot without blocking on supabase.from', async () => {
  const prevStorage = globalThis.localStorage;
  const mem = new Map([['noyce-last-link', JSON.stringify({ owner: 'u1', desktopId: 'd1' })]]);
  globalThis.localStorage = {
    getItem: (k) => mem.get(k) ?? null,
    setItem: (k, v) => mem.set(k, v),
    removeItem: (k) => mem.delete(k),
  };
  const origGetTopic = offlineChatStore.getTopic.bind(offlineChatStore);
  const origFrom = supabase.from;
  let fromCalled = 0;
  supabase.auth.getSession = async () => ({ data: { session: null } });
  supabase.from = () => {
    fromCalled += 1;
    return origFrom.call(supabase);
  };
  offlineChatStore.getTopic = async (_scope, topic) => (topic === 'sessions'
    ? {
        data: [{ id: 'c-cold', title: 'Cold Cached', agent: 'codex', project: 'p', state: 'running', lastAt: '2026-12-14T00:00:00Z', subagents: [] }],
        cursor: '1:1',
        savedAt: '2026-12-14T00:00:00Z',
      }
    : null);
  try {
    const source = new AccountSource();
    sources.push(source);
    quiet(source.link);
    source.link.state = 'connecting';
    source.link.desktopId = '';

    const chats = await source.chats();
    assert.equal(chats.length, 1);
    assert.equal(chats[0].id, 'c-cold');
    assert.equal(chats[0].state, 'idle');
    assert.equal(fromCalled, 0);
  } finally {
    offlineChatStore.getTopic = origGetTopic;
    supabase.from = origFrom;
    globalThis.localStorage = prevStorage;
  }
});

test('messages() expands tail limit and jumps to latest page when an after_seq delta hits the cap', async () => {
  const prevStorage = globalThis.localStorage;
  const mem = new Map([['noyce-last-link', JSON.stringify({ owner: 'u1', desktopId: 'd1' })]]);
  globalThis.localStorage = {
    getItem: (k) => mem.get(k) ?? null,
    setItem: (k, v) => mem.set(k, v),
    removeItem: (k) => mem.delete(k),
  };
  const origGetChat = offlineChatStore.getChat.bind(offlineChatStore);
  offlineChatStore.getChat = async () => ({
    chat: { id: 'c-stale', title: 'Stale Chat', agent: 'codex', project: 'p', state: 'idle', lastAt: '2026-12-10T00:00:00Z', subagents: [] },
    messages: [{ id: 'e1', role: 'user', text: 'old', tool: null, at: '2026-12-10T00:00:00Z', seq: 1 }],
    hasMoreOnDesktop: false,
    savedAt: '2026-12-10T00:00:00Z',
    lastSeq: 1,
  });
  try {
    const source = new AccountSource();
    sources.push(source);
    quiet(source.link);
    source.link.state = 'ready';
    source.link.desktopId = 'd1';

    const requests = [];
    source.link.request = async (req) => {
      requests.push(req);
      if (req.after_seq !== undefined) {
        return {
          type: 'chat',
          session_id: 'c-stale',
          delta: true,
          after_seq: req.after_seq,
          last_seq: req.limit + 1,
          events: Array.from({ length: req.limit }, (_, i) => ({
            ...makeEvent(`old-${i}`, i + 2, `old ${i}`),
            seq: i + 2,
          })),
          cursor: '10:2',
        };
      }
      return {
        type: 'chat',
        session_id: 'c-stale',
        delta: false,
        last_seq: 999,
        events: [{ ...makeEvent('latest', 999, 'newest message'), seq: 999 }],
        cursor: '999:999',
      };
    };

    // Initial open uses persisted lastSeq: saturated delta triggers immediate full-page reset.
    const msgs = await source.messages('c-stale');
    assert.equal(requests.length, 2);
    assert.equal(requests[0].after_seq, 1);
    assert.equal(requests[0].limit, 150);
    assert.equal(requests[1].after_seq, undefined);
    assert.equal(requests[1].since, undefined);
    assert.equal(requests[1].limit, 150);
    assert.deepEqual(msgs.map((m) => [m.id, m.seq]), [['latest', 999]]);

    // Subsequent tail poll (limit=12) with knownCursor.lastSeq=999 expands limit to CHAT_PAGE (150).
    requests.length = 0;
    source.link.request = async (req) => {
      requests.push(req);
      return {
        type: 'chat',
        session_id: 'c-stale',
        delta: true,
        after_seq: req.after_seq,
        last_seq: 1000,
        events: [{ ...makeEvent('newest-delta', 1000, 'next'), seq: 1000 }],
        cursor: '1000:1000',
      };
    };
    const tail = await source.messages('c-stale', undefined, 12);
    assert.equal(requests.length, 1);
    assert.equal(requests[0].after_seq, 999);
    assert.equal(requests[0].limit, 150);
    assert.deepEqual(tail.map((m) => [m.id, m.seq]), [['latest', 999], ['newest-delta', 1000]]);
  } finally {
    offlineChatStore.getChat = origGetChat;
    globalThis.localStorage = prevStorage;
  }
});
