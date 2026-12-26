// Remote on a phone: the chat list, cursors and saved copies belong to one computer, saved copies
// are reported only once stored, and read failures are never shown as empty results.
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
globalThis.document ??= { addEventListener() {}, visibilityState: 'visible' };
globalThis.window ??= { addEventListener() {} };
globalThis.matchMedia ??= () => ({ matches: false });

const { supabase } = await import(new URL('../lib/supabase.ts', import.meta.url));
const { AccountSource } = await import(new URL('../app-ui/data/account.ts', import.meta.url));
const { offlineChatStore } = await import(new URL('../app-ui/data/offline-history.ts', import.meta.url));
const { ReadFailure } = await import(new URL('../app-ui/data/source.ts', import.meta.url));
const { emptyChatListText } = await import(new URL('../app-ui/ui/link-status.ts', import.meta.url));

const sources = [];
function quiet(link) { link.connect = async () => undefined; link.epoch += 1; clearTimeout(link.retry); }
const row = (id, title) => ({ id, title, agent: 'codex', state: 'idle', last_event_at: '2026-12-15T10:00:00Z', project_name: 'p' });

/** A stubbed account and saved-copy store; returns the source and the calls it made. */
function harness({ cached = {}, save } = {}) {
  supabase.auth.getSession = async () => ({ data: { session: { user: { id: 'u1', user_metadata: {} } } } });
  supabase.from = () => {
    const chain = { select: () => chain, eq: () => chain, order: () => chain, limit: () => chain,
      then: (ok, bad) => Promise.resolve({ data: [{ live_snapshot: { sessions: [] }, last_seen_at: new Date().toISOString() }], error: null }).then(ok, bad) };
    return chain;
  };
  const stub = {
    getTopic: async (scope) => (cached[scope.desktopId] ? { data: cached[scope.desktopId], savedAt: '2026-12-15T09:00:00Z' } : null),
    listChats: async () => ({ chats: [], savedAtByChat: {}, newestSavedAt: undefined }),
    saveTopic: async () => undefined,
    pruneDeletedChats: async () => undefined,
    getChat: async () => null,
    saveChat: save || (async () => ({ saved: true, savedAt: '2026-12-15T10:00:00Z' })),
  };
  const original = {};
  for (const [key, fn] of Object.entries(stub)) { original[key] = offlineChatStore[key]; offlineChatStore[key] = fn; }
  const source = new AccountSource();
  sources.push(source);
  quiet(source.link);
  const restore = () => { for (const [key, fn] of Object.entries(original)) offlineChatStore[key] = fn; };
  return { source, restore };
}

test('switching computers drops the previous list and cursor, even with identical chat ids', async () => {
  const { source, restore } = harness({ cached: { dB: [{ id: 'c1', title: 'B saved', agent: 'codex', project: 'p', state: 'idle', lastAt: '2026-12-15T09:00:00Z', subagents: [] }] } });
  try {
    const asked = [];
    source.link.state = 'ready';
    source.link.desktopId = 'dA';
    source.link.request = async (req) => { asked.push({ ...req, host: source.link.desktopId }); return { type: 'sessions', sessions: [row('c1', 'A private title')], cursor: 'A:5', unshared_count: 3 }; };
    const onA = await source.chats();
    assert.deepEqual(onA.map((c) => c.title), ['A private title']);
    assert.deepEqual(source.remoteSharing(), { unshared: 3 });

    // Host B is selected and still connecting: only B's own saved list may show.
    source.link.desktopId = 'dB';
    source.link.state = 'connecting';
    const reconnecting = await source.chats();
    assert.deepEqual(reconnecting.map((c) => c.title), ['B saved']);
    assert.equal(source.remoteSharing(), null, 'A\'s unshared count is not B\'s');

    // B answers: its first request carries no cursor from A, and its delta keeps nothing of A.
    source.link.state = 'ready';
    source.link.request = async (req) => { asked.push({ ...req, host: source.link.desktopId }); return { type: 'sessions', sessions: [row('c2', 'B new')], cursor: 'B:1', delta: true, deleted: [] }; };
    const onB = await source.chats();
    const first = asked.find((r) => r.host === 'dB');
    assert.notEqual(first.since, 'A:5');
    assert.ok(!onB.some((c) => c.title === 'A private title'), JSON.stringify(onB));
  } finally {
    restore();
  }
});

test('an answer from the previous computer that arrives after a switch is dropped', async () => {
  const { source, restore } = harness();
  try {
    source.link.state = 'ready';
    source.link.desktopId = 'dA';
    let releaseA;
    source.link.request = (req) => {
      if (source.link.desktopId === 'dA') return new Promise((r) => { releaseA = () => r({ type: 'sessions', sessions: [row('c1', 'A late')], cursor: 'A:9' }); });
      return Promise.resolve({ type: 'sessions', sessions: [row('c1', 'B chat')], cursor: 'B:2' });
    };
    const slowA = source.chats();
    await new Promise((r) => setTimeout(r, 0));
    source.link.desktopId = 'dB';
    const onB = await source.chats();
    releaseA();
    const late = await slowA;
    assert.deepEqual(onB.map((c) => c.title), ['B chat']);
    assert.deepEqual(late.map((c) => c.title), ['B chat'], 'the late answer for A must not replace B');
    const again = await source.chats();
    assert.ok(!again.some((c) => c.title === 'A late'));
  } finally {
    restore();
  }
});

test('list reads while one is outstanding join it instead of asking the desktop again', async () => {
  const { source, restore } = harness();
  try {
    source.link.state = 'ready';
    source.link.desktopId = 'dA';
    let asked = 0;
    let answer;
    source.link.request = (req) => { if (req.type !== 'sessions') return new Promise(() => {}); asked += 1; return new Promise((r) => { answer = r; }); };
    const reads = [source.chats(), source.chats()];
    await new Promise((r) => setTimeout(r, 0));
    // A write marks the link's in-flight reads stale; the list must still not be asked twice.
    source.link.inflightReads.forEach((entry) => { entry.stale = true; });
    reads.push(source.chats());
    await new Promise((r) => setTimeout(r, 0));
    assert.equal(asked, 1);
    answer({ type: 'sessions', sessions: [row('c1', 'Shared')], cursor: 'A:1' });
    for (const chats of await Promise.all(reads)) assert.deepEqual(chats.map((c) => c.title), ['Shared']);
    source.link.request = async (req) => { if (req.type === 'sessions') asked += 1; return { type: 'sessions', sessions: [], cursor: 'A:2', delta: true, deleted: [] }; };
    await source.chats();
    assert.equal(asked, 2, 'a read after the answer asks again');
  } finally {
    restore();
  }
});

test('a phone with only unshared chats explains how to share one', () => {
  assert.equal(emptyChatListText(0), 'No chats yet. Start one with New chat.');
  assert.match(emptyChatListText(1), /1 chat on your computer is not shown here/);
  assert.match(emptyChatListText(4), /4 chats on your computer are not shown here/);
  assert.match(emptyChatListText(4), /turn on Show on phone in its Overview/);
  assert.match(emptyChatListText(0, true), /Could not load the chat list/);
  assert.doesNotMatch(emptyChatListText(3, true), /No chats yet/);
});

test('a chat list that did not load is not reported as no chats', async () => {
  const { source, restore } = harness();
  try {
    source.link.state = 'ready';
    source.link.desktopId = 'dA';
    source.link.request = async () => { throw new Error('Your desktop did not answer.'); };
    assert.deepEqual(await source.chats(), []);
    assert.deepEqual(source.remoteSharing(), { unshared: 0, failed: true });
    source.link.request = async () => ({ type: 'sessions', sessions: [], cursor: 'A:1', unshared_count: 2 });
    await source.chats();
    assert.deepEqual(source.remoteSharing(), { unshared: 2 });
  } finally {
    restore();
  }
});

async function openChat(save) {
  const { source, restore } = harness({ save });
  source.link.state = 'ready';
  source.link.desktopId = 'dA';
  source.link.request = async () => ({ type: 'chat', session_id: 'c1', delta: false, cursor: '1:1', events: [{ event_id: 'e1', turn_index: 1, role: 'user', content: 'hi', tool_name: null, created_at: '2026-12-15T10:00:00Z' }] });
  return { source, restore };
}

test('a rejected offline save keeps no saved time and says why', async () => {
  const { source, restore } = await openChat(async () => { throw new Error('QuotaExceededError'); });
  try {
    await source.messages('c1');
    await new Promise((r) => setTimeout(r, 0));
    assert.equal(source.dataAsOf('c1'), undefined);
    assert.match(source.offlineSaveProblem('c1'), /could not be saved on this device.*QuotaExceededError/);
  } finally {
    restore();
  }
});

test('storage this browser does not have is reported, not treated as saved', async () => {
  const { source, restore } = await openChat(async () => ({ saved: false, reason: 'unavailable' }));
  try {
    await source.messages('c1');
    await new Promise((r) => setTimeout(r, 0));
    assert.equal(source.dataAsOf('c1'), undefined);
    assert.match(source.offlineSaveProblem('c1'), /cannot store chats/);
  } finally {
    restore();
  }
});

test('a delayed save sets the saved time only once it is stored', async () => {
  let finish;
  const { source, restore } = await openChat(() => new Promise((r) => { finish = () => r({ saved: true, savedAt: '2026-12-15T10:05:00Z' }); }));
  try {
    await source.messages('c1');
    await new Promise((r) => setTimeout(r, 0));
    assert.equal(source.dataAsOf('c1'), undefined, 'not saved yet');
    finish();
    await new Promise((r) => setTimeout(r, 0));
    assert.equal(source.dataAsOf('c1'), '2026-12-15T10:05:00Z');
    assert.equal(source.offlineSaveProblem('c1'), undefined);
  } finally {
    restore();
  }
});

test('a failed background save stays marked and is retried on the next sync', async () => {
  let calls = 0;
  // Other tests' background syncs may still be running: count only this computer's saves.
  const { source, restore } = harness({ save: async (scope) => {
    if (scope.desktopId !== 'dRetry') return { saved: true, savedAt: '2026-12-15T10:00:00Z' };
    calls += 1;
    if (calls === 1) throw new Error('disk full');
    return { saved: true, savedAt: '2026-12-15T10:06:00Z' };
  } });
  try {
    source.link.state = 'ready';
    source.link.desktopId = 'dRetry';
    source.link.request = async (req) => req.type === 'sessions'
      ? { type: 'sessions', sessions: [row('c1', 'One')], cursor: 'A:1' }
      : { type: 'chat', session_id: 'c1', delta: false, events: [] };
    await source.chats();
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(calls, 1);
    assert.match(source.offlineSaveProblem('c1'), /disk full/);
    await source.chats();
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(calls, 2, 'the failed chat is saved again');
    assert.equal(source.dataAsOf('c1'), '2026-12-15T10:06:00Z');
    assert.equal(source.offlineSaveProblem('c1'), undefined);
  } finally {
    restore();
  }
});

test('changes that cannot be read after a good read fail instead of showing no changes', async () => {
  const { source, restore } = harness();
  try {
    source.link.state = 'ready';
    source.link.desktopId = 'dA';
    source.link.request = async () => ({ type: 'changes', session_id: 'c1', diff: 'diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n' });
    const good = await source.changes('c1');
    assert.equal(good.length, 1);
    source.link.request = async () => { throw new Error('Your desktop did not answer. Check that it is awake.'); };
    await assert.rejects(source.changes('c1'), (error) => error instanceof ReadFailure && /did not answer/.test(error.message));
    source.link.state = 'offline';
    await assert.rejects(source.changes('c1'), (error) => error instanceof ReadFailure && /Connect to your computer/.test(error.message));
  } finally {
    restore();
  }
});

after(async () => {
  await new Promise((r) => setTimeout(r, 50));
  for (const source of sources) { source.link.epoch += 1; clearTimeout(source.link.retry); }
  void supabase.auth.stopAutoRefresh();
  setTimeout(() => process.exit(0), 200).unref();
});

test('phone Insights and Limits read the desktop over the link and never show a missing reading as zero', async () => {
  const { source, restore } = harness();
  try {
    source.link.state = 'ready';
    source.link.desktopId = 'dA';
    const asked = [];
    source.link.request = async (req) => {
      asked.push(req.type);
      if (req.type === 'insights') return { type: 'insights', timeline: { total_tokens: 1234, providers: [] }, roi_by_provider: [], activity_heatmap: { days: [], stats: { active_days: 3, current_streak: 1 } }, projects: [] };
      if (req.type === 'provider_usage') return { type: 'provider_usage', providers: [{ provider: 'codex', display_name: 'Codex', plan: null, windows: [], headline_window: null, enable_hint: null }] };
      throw new Error('unexpected');
    };
    const live = await source.insights('30d');
    assert.equal(live.tokens, 1234);
    assert.equal(live.activeDays, 3);
    assert.deepEqual((await source.limits()).map((p) => p.provider), ['codex']);
    assert.ok(asked.includes('insights') && asked.includes('provider_usage'));

    // All computers together, or the one that was chosen; a snapshot cannot stand for that one.
    const requests = [];
    source.link.request = async (req) => { requests.push(req); throw new Error('That computer is off.'); };
    await assert.rejects(source.insights('7d', 'vm'), /That computer is off/);
    assert.deepEqual(requests, [{ type: 'insights', range: '7d', everywhere: true, computer: 'vm' }]);

    // The desktop does not answer and publishes no usage: say so, never 0 tokens.
    source.link.request = async () => { throw new Error('Your desktop did not answer.'); };
    await assert.rejects(source.insights('30d'), /not available/);
    await assert.rejects(source.today(), /not available/);
  } finally {
    restore();
  }
});
