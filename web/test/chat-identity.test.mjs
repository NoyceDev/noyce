import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);

const { LocalSource, chatFromRow } = await import('../app-ui/data/local.ts');
const { chatMatches, conversationKey } = await import('../app-ui/data/snapshot-chats.ts');
const { drafts, inWindow } = await import('../app-ui/ui/drafts.ts');

/** The daemon's two desktop lists, as `/api/v1/sessions` and `/api/v1/sessions/hosted` send them. */
function serve(t, { sessions, hosted }) {
  const original = globalThis.fetch;
  t.after(() => { globalThis.fetch = original; });
  globalThis.fetch = async (url) => {
    if (String(url).includes('/hosted')) {
      const rows = hosted();
      return rows ? new Response(JSON.stringify({ sessions: rows })) : new Response('busy', { status: 503 });
    }
    return new Response(JSON.stringify({ sessions: sessions() }));
  };
}

const host = { session_id: 'launch-1', conversation_id: 'launch-1', agent: 'claude-code', repo_path: '/work', started_at: '2026-12-07T09:00:00Z', alias_ids: ['claude-code:abc', 'launch-1'] };
const native = { id: 'claude-code:abc', conversation_id: 'launch-1', agent: 'claude-code', surface: 'cli', managed: true, alias_ids: ['launch-1'], model: 'claude-sonnet-4-5', last_event_at: '2026-12-07T09:00:00Z' };

test('one chat keeps one key from launch to its transcript and through a failed hosted read (#689, #710)', async (t) => {
  let step = 0;
  serve(t, {
    // Launched, no transcript; then the agent's own row; then the hosted read fails.
    sessions: () => (step === 0 ? [] : [native]),
    hosted: () => (step === 2 ? null : [{ ...host, model: 'opus', ...(step === 1 && { native_id: 'claude-code:abc' }) }]),
  });
  const source = new LocalSource();
  const keys = [];
  for (step = 0; step < 3; step += 1) {
    const [chat] = await source.chats();
    keys.push(conversationKey(chat));
    assert.ok(chatMatches(chat, 'launch-1') && (step === 0 || chatMatches(chat, 'claude-code:abc')), `step ${step}`);
  }
  assert.deepEqual(keys, ['launch-1', 'launch-1', 'launch-1']);
});

test('a chat with no transcript yet shows the model the daemon reports for its host (#703)', async (t) => {
  serve(t, { sessions: () => [], hosted: () => [{ ...host, agent: 'codex', model: 'gpt-5.1-codex-max' }] });
  const [chat] = await new LocalSource().chats();
  assert.equal(chat.model, 'gpt-5.1-codex-max');
});

test('a phone row keeps its key while its live host id changes on every resume', () => {
  const first = chatFromRow({ id: 'launch-1', conversation_id: 'launch-1', hosted_id: 'resume-1', agent: 'codex' });
  const later = chatFromRow({ id: 'launch-1', conversation_id: 'launch-1', hosted_id: 'resume-2', agent: 'codex' });
  assert.equal(conversationKey(first), conversationKey(later));
  // An older desktop sends no conversation id: the row id is already the lasting one there.
  assert.equal(conversationKey(chatFromRow({ id: 'launch-1', agent: 'codex' })), 'launch-1');
  assert.ok(chatMatches(later, 'resume-2') && !chatMatches(later, 'resume-1'));
});

test('attached files stay with the unsent message: they move with the chat and go with it', () => {
  const store = new Map();
  globalThis.localStorage = { get length() { return store.size; }, key: (i) => [...store.keys()][i] ?? null, getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) };
  const picture = new File(['x'], 'a.png', { type: 'image/png' });
  drafts.setFiles('launch-1', [picture]);
  drafts.move('launch-1', 'claude-code:abc', '');
  assert.deepEqual(drafts.files('launch-1'), []);
  assert.deepEqual(drafts.files('claude-code:abc'), [picture]);
  drafts.setFiles('other', [picture]);
  drafts.forget({ id: 'claude-code:abc' });
  assert.deepEqual(drafts.files('claude-code:abc'), [], 'a deleted chat keeps none');
  assert.deepEqual(drafts.files('other'), [picture]);
  drafts.clearAll();
  assert.deepEqual(drafts.files('other'), [], 'nor does signing out');
  drafts.setFiles('other', [picture]);
  drafts.setFiles('other', []);
  assert.equal(inWindow.files.size, 0);
  assert.equal(store.size, 0, 'files are never written to storage');
  delete globalThis.localStorage;
});

test('drafts persist per conversation, move with a key change and do not come back after a send', () => {
  const store = new Map();
  globalThis.localStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) };
  drafts.set('launch-1', 'half typed');
  assert.equal(drafts.get('launch-1'), 'half typed', 'read back after a reload');
  drafts.move('launch-1', 'claude-code:abc', 'half typed, more');
  assert.equal(drafts.get('claude-code:abc'), 'half typed, more');
  assert.equal(drafts.get('launch-1'), '', 'the old key keeps no copy');
  drafts.set('claude-code:abc', '');
  assert.equal(drafts.get('claude-code:abc'), '');
  assert.equal(store.size, 0);
  // Storage that throws (private mode) loses nothing on screen and never breaks the box.
  globalThis.localStorage = { getItem: () => { throw new Error('denied'); }, setItem: () => { throw new Error('denied'); }, removeItem: () => { throw new Error('denied'); } };
  assert.doesNotThrow(() => drafts.set('x', 'y'));
  assert.equal(drafts.get('x'), '');
  delete globalThis.localStorage;
});

test('a deleted chat and a sign-out leave no typed text on this device', () => {
  const store = new Map([['other-site', 'keep'], ['noyce-theme', 'dark']]);
  globalThis.localStorage = {
    get length() { return store.size; }, key: (i) => [...store.keys()][i] ?? null,
    getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k),
  };
  drafts.set('launch-1', 'secret plan');
  drafts.set('claude-code:abc', 'more');
  drafts.set('codex:other', 'keep me');
  // Deleted: every id the chat went by.
  drafts.forget(chatFromRow({ id: 'claude-code:abc', conversation_id: 'launch-1', alias_ids: ['launch-1'], agent: 'claude-code' }));
  assert.equal(drafts.get('launch-1'), '');
  assert.equal(drafts.get('claude-code:abc'), '');
  assert.equal(drafts.get('codex:other'), 'keep me');
  // Sign-out: every message draft and unsaved file edit, nothing else.
  store.set('noyce-file-draft:/work:src/a.ts', '{"content":"x"}');
  drafts.clearAll();
  assert.deepEqual([...store.keys()].sort(), ['noyce-theme', 'other-site']);
  delete globalThis.localStorage;
});
