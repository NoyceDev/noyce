// The chats read most recently are kept in memory, and never outlive their computer, their profile
// or their deletion.
import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { keepRecent, recentMessages } = await import(new URL('../app-ui/data/recent-chats.ts', import.meta.url));
const { announceChange } = await import(new URL('../app-ui/data/changes.ts', import.meta.url));

const page = (n, from = 0) => Array.from({ length: n }, (_, i) => ({ id: `m${from + i}`, role: 'assistant', text: 'x', tool: null, at: '' }));

test('the last page of a chat is kept, also when its listed id moves to the agent\'s own', () => {
  const source = {};
  keepRecent(source, { id: 'host-1', conversationId: 'c1' }, page(400));
  assert.equal(recentMessages(source, { id: 'claude-1', conversationId: 'c1' }).length, 150);
  assert.equal(recentMessages(source, { id: 'claude-1', conversationId: 'c1' }).at(-1).id, 'm399');
  assert.equal(recentMessages(source, { id: 'other' }), null);
  assert.equal(recentMessages({}, { id: 'host-1', conversationId: 'c1' }), null);
});

test('about 20 chats are kept, the ones read last', () => {
  const source = {};
  for (let n = 0; n < 20; n++) keepRecent(source, { id: `c${n}` }, page(1));
  keepRecent(source, { id: 'c0' }, page(2));
  keepRecent(source, { id: 'c20' }, page(1));
  assert.equal(recentMessages(source, { id: 'c0' }).length, 2);
  assert.equal(recentMessages(source, { id: 'c1' }), null);
  assert.ok(recentMessages(source, { id: 'c20' }));
});

test('a deleted chat, another profile and a lost connection clear them; other news does not', () => {
  for (const [topics, deleted, stays] of [[['chats'], ['c1'], false], [['profiles'], [], false], [['*'], [], false], [['messages', 'chats'], [], true]]) {
    const source = {};
    keepRecent(source, { id: 'c1' }, page(1));
    announceChange(source, topics, deleted);
    assert.equal(Boolean(recentMessages(source, { id: 'c1' })), stays, topics.join());
  }
});

test('another computer or signing out drops them; a link that only drops and returns does not', () => {
  let changed;
  const connection = { state: 'ready', desktopId: 'a', onChange: (fn) => { changed = fn; return () => undefined; } };
  const source = { connection };
  const set = (next) => { Object.assign(connection, next); changed(); };
  keepRecent(source, { id: 'c1' }, page(1));
  set({ state: 'connecting' });
  assert.ok(recentMessages(source, { id: 'c1' }));
  connection.desktopId = 'b';
  assert.equal(recentMessages(source, { id: 'c1' }), null, 'before the change is even announced');
  changed();
  set({ desktopId: 'a' });
  assert.equal(recentMessages(source, { id: 'c1' }), null);
  keepRecent(source, { id: 'c1' }, page(1));
  set({ state: 'signed-out' });
  assert.equal(recentMessages(source, { id: 'c1' }), null);
});
