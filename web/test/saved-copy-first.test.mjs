// The phone shows the copy it saved while the computer answers, and never what an agent was doing
// when that copy was made.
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

supabase.auth.getSession = async () => ({ data: { session: { user: { id: 'u1', user_metadata: {} } } } });
const kept = {};
for (const name of ['getTopic', 'getChat', 'listChats']) kept[name] = offlineChatStore[name];
const sources = [];
after(() => {
  Object.assign(offlineChatStore, kept);
  for (const source of sources) { source.link.epoch += 1; clearTimeout(source.link.retry); }
  void supabase.auth.stopAutoRefresh();
  setTimeout(() => process.exit(0), 200).unref();
});

async function phone(request) {
  const source = new AccountSource();
  sources.push(source);
  source.link.connect = async () => undefined;
  source.link.epoch += 1;
  clearTimeout(source.link.retry);
  source.link.state = 'ready';
  source.link.desktopId = 'd1';
  source.ownerId = 'u1';
  source.link.request = request;
  return source;
}
const message = (id) => ({ id, role: 'assistant', text: id, tool: null, at: '2026-12-25T10:00:00Z' });

test('the saved copy is there before the computer answers, over a live link', async () => {
  const source = await phone(() => new Promise(() => undefined));
  offlineChatStore.getChat = async (scope, id) => (scope.desktopId === 'd1' && id === 'c1' ? { messages: [message('old')], savedAt: '', hasMoreOnDesktop: true } : null);
  assert.deepEqual((await source.savedMessages('c1')).map((m) => m.id), ['old']);
  assert.equal(await source.savedMessages('c2'), null);
});

test('a copy read while another computer is chosen is dropped', async () => {
  const source = await phone(async () => ({}));
  let answer;
  offlineChatStore.getChat = () => new Promise((resolve) => { answer = resolve; });
  const reading = source.savedMessages('c1');
  while (!answer) await new Promise((resolve) => { setImmediate(resolve); });
  source.link.desktopId = 'd2';
  answer({ messages: [message('old')], savedAt: '', hasMoreOnDesktop: false });
  assert.equal(await reading, null);
});

test('a saved list says nobody is working or waiting, also while a live computer does not answer', async () => {
  const source = await phone(async () => { throw new Error('no answer'); });
  const saved = ['running', 'waiting', 'idle'].map((state) => ({ id: state, title: state, agent: 'codex', project: 'p', state, lastAt: '', subagents: [] }));
  offlineChatStore.getTopic = async () => ({ data: saved, savedAt: '' });
  source.snap = async () => ({});
  assert.deepEqual((await source.chats()).map((c) => [c.title, c.state]), [['running', 'idle'], ['waiting', 'idle'], ['idle', 'idle']]);
});
