import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);

const { mergeSnapshotChats, chatMatches } = await import('../app-ui/data/snapshot-chats.ts');

const chat = (over) => ({ id: 'c1', title: '', agent: 'codex', project: 'p', state: 'idle', lastAt: '2026-12-10T10:00:00Z', subagents: [], ...over });
const name = (agent) => ({ codex: 'Codex' })[agent] || agent;

test('a chat in the snapshot and the saved copy shows once with its saved title and ownership', () => {
  const merged = mergeSnapshotChats([chat({ managed: true })], [chat({ title: 'Fix the login bug', hostedId: 'host-1' })], new Map(), name);
  assert.equal(merged.length, 1);
  assert.equal(merged[0].title, 'Fix the login bug');
  assert.equal(merged[0].hostedId, 'host-1');
  assert.equal(merged[0].managed, true);
});

test('a saved copy keyed by an old native id merges through the alias list', () => {
  const merged = mergeSnapshotChats([chat({ id: 'conv', aliasIds: ['native-old'] })], [chat({ id: 'native-old', title: 'Saved title' })], new Map(), name);
  assert.equal(merged.length, 1);
  assert.equal(merged[0].id, 'conv');
  assert.equal(merged[0].title, 'Saved title');
});

test('ownership survives from the saved copy when the snapshot is silent', () => {
  const merged = mergeSnapshotChats([chat()], [chat({ title: 'T', managed: true })], new Map(), name);
  assert.equal(merged[0].managed, true);
});

test('a snapshot chat with no saved copy uses a title seen over the live link, then the agent name', () => {
  const seen = mergeSnapshotChats([chat()], [], new Map([['c1', 'Real title']]), name);
  assert.equal(seen[0].title, 'Real title');
  const unseen = mergeSnapshotChats([chat()], [], new Map(), name);
  assert.equal(unseen[0].title, 'Codex chat');
});

test('a title the snapshot carries is kept', () => {
  assert.equal(mergeSnapshotChats([chat({ title: 'From snapshot' })], [], new Map(), name)[0].title, 'From snapshot');
});

test('repeated snapshot ids collapse and saved-only chats stay', () => {
  const merged = mergeSnapshotChats([chat(), chat()], [chat({ id: 'old', title: 'Old chat' })], new Map(), name);
  assert.deepEqual(merged.map((c) => c.id), ['old', 'c1']);
});

test('a chat is found by its id, its host id or any alias', () => {
  const c = chat({ id: 'root', hostedId: 'host', aliasIds: ['native-2'] });
  assert.ok(chatMatches(c, 'root') && chatMatches(c, 'host') && chatMatches(c, 'native-2'));
  assert.ok(!chatMatches(c, 'other'));
});
