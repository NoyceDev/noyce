// What a page showed last is there at once when the person comes back, and never outlives its
// computer or its profile.
import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { keep, keptAge, readKept } = await import(new URL('../app-ui/data/kept.ts', import.meta.url));
const { announceChange } = await import(new URL('../app-ui/data/changes.ts', import.meta.url));

test('an answer is kept for its computer, with its age', () => {
  const source = {};
  assert.equal(readKept(source, 'tasks'), undefined);
  assert.equal(keptAge(source, 'tasks'), Infinity);
  keep(source, 'tasks', ['a']);
  assert.deepEqual(readKept(source, 'tasks'), ['a']);
  assert.ok(keptAge(source, 'tasks') < 1000);
  assert.equal(readKept({}, 'tasks'), undefined);
});

test('the answers used last stay', () => {
  const source = {};
  for (let n = 0; n < 80; n++) keep(source, `k${n}`, n);
  keep(source, 'k0', 'again');
  keep(source, 'k80', 80);
  assert.equal(readKept(source, 'k0'), 'again');
  assert.equal(readKept(source, 'k1'), undefined);
  assert.equal(readKept(source, 'k80'), 80);
});

test('a changed setting or a lost connection makes them old, so they show and are read again', () => {
  for (const topic of ['settings', '*']) {
    const source = {};
    keep(source, 'tasks', 1);
    keep(source, 'jake thread', 1);
    announceChange(source, [topic]);
    assert.equal(readKept(source, 'tasks'), 1, topic);
    assert.equal(keptAge(source, 'tasks'), Infinity, topic);
    assert.equal(readKept(source, 'jake thread') === undefined, topic === '*', topic);
  }
});

test('another profile, another computer and signing out forget them; other news does not', () => {
  for (const [topics, stays] of [[['profiles'], false], [['chats', 'automations', 'jake'], true]]) {
    const source = {};
    keep(source, 'tasks', 1);
    announceChange(source, topics);
    assert.equal(readKept(source, 'tasks') === 1, stays, topics.join());
  }
  for (const change of [{ desktopId: 'b' }, { state: 'signed-out' }]) {
    let tell = () => {};
    const connection = { state: 'ready', desktopId: 'a', onChange: (fn) => { tell = fn; return () => {}; } };
    const source = { connection };
    keep(source, 'tasks', 1);
    Object.assign(connection, change);
    tell();
    connection.desktopId = 'a';
    assert.equal(readKept(source, 'tasks'), undefined);
  }
});

test('what was read of Jake is forgotten when anything of his changed, and settings share the shelf of their source', () => {
  const source = {};
  const api = { owner: source };
  keep(source, 'jake thread', 1);
  keep(api, 'setting x', 2);
  announceChange(source, ['jake']);
  assert.equal(readKept(source, 'jake thread'), undefined);
  assert.equal(readKept(source, 'setting x'), 2);
  announceChange(source, ['profiles', 'settings']);
  assert.equal(readKept(api, 'setting x'), undefined);
});
