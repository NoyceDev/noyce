// A phone opens Jake's items and seals messages for him: the same bytes as crates/core/src/jake/vault.rs.
import test from 'node:test';
import assert from 'node:assert/strict';
import { itemName, MAX_MESSAGE, NEWER_KEY, NOT_HIS, OLDER_COPY, openItem, openKept, openMessage, proof, sealMessage, sumOf, TOO_LONG } from '../lib/jake-vault.mjs';
import { account, bytes, join, key, seal, vault } from './jake-standin.mjs';

const next = { generation: 3, secret: '11'.repeat(32), names: key.names };
/** A row as the holder writes it. `inside` is the content; the place can be another one's. */
async function row(name, inside, { with_ = key, version = 1, format = 1, deleted = false, under = name } = {}) {
  const hashed = await itemName(with_, under);
  const at = `noyce-jake-item-v1|${account}|${with_.generation}|${format}|${hashed}|${version}|${deleted ? 1 : 0}`;
  return { name: hashed, version, generation: with_.generation, format, position: version, deleted, sealed: seal(with_.secret, at, deleted ? '' : JSON.stringify(inside)) };
}
const item = (name, value, more) => row(name, { name, value }, more);
const take = (it, seen, { keys = [key], floor = 1 } = {}) => openItem(keys, floor, account, it, seen);

test('names, messages and the proof are the bytes the computer makes', async () => {
  for (const it of vault.items) {
    assert.equal(await itemName(key, it.of), it.name);
    // Written in a format this phone does not know: opened to see that it is his, and not used.
    const read = await take({ ...it, position: 1 });
    assert.deepEqual([read.seen.understood, read.name, read.value, read.deleted], [false, undefined, undefined, undefined]);
  }
  const it = vault.message;
  assert.equal((await sealMessage(key, account, it.id, it.from, it.content, bytes(it.sealed.slice(0, 32)))).sealed, it.sealed);
  assert.equal(await openMessage([key], account, it), it.content);
  await assert.rejects(openMessage([key], account, { ...it, id: it.from }));
  assert.equal(await proof(key, account), join.write_proof.proof);
  await assert.rejects(sealMessage(key, account, it.id, it.from, '\u00fc'.repeat(MAX_MESSAGE / 2 + 1)), { message: TOO_LONG });
});

test('an item opens, is not read twice, and its deletion is one', async () => {
  const one = await item('memory/me', 'Tea, no sugar.');
  const read = await take(one);
  assert.deepEqual([read.name, read.value], ['memory/me', 'Tea, no sugar.']);
  assert.equal(await take(one, read.seen), null);
  assert.deepEqual(await openKept([key], account, one), { name: 'memory/me', value: 'Tea, no sugar.' });
  assert.equal((await take(await item('memory/me', null, { version: 2, deleted: true }), read.seen)).deleted, true);
});

test('an older, swapped, renamed or forged copy is not taken', async () => {
  const [old, now] = [await item('memory/me', 'old'), await item('memory/me', 'new', { version: 2 })];
  const { seen } = await take(now);
  await assert.rejects(take(old, seen), { message: OLDER_COPY });
  await assert.rejects(take(await item('memory/me', 'other', { version: 2 }), seen), { message: OLDER_COPY });
  // The content of another item in this one's place, by the server and by a device that has the key.
  const other = await item('memory/you', 'other', { version: 3 });
  await assert.rejects(take({ ...other, name: now.name }, seen), { message: NOT_HIS });
  await assert.rejects(take(await row('memory/me', { name: 'memory/you', value: 'x' }, { version: 3 }), seen), { message: NOT_HIS });
  // What the row says of itself is part of what is sealed.
  for (const change of [{ version: 3 }, { format: 2 }, { deleted: true, version: 3 }]) await assert.rejects(take({ ...now, ...change }, change.version ? seen : undefined), { message: NOT_HIS });
  for (const broken of [{ sealed: '' }, { sealed: null }, { version: '2' }, { deleted: 'no' }, { name: 'memory/me' }]) await assert.rejects(take({ ...now, ...broken }), { message: NOT_HIS });
});

test('a removed device writes nothing that is read, and reads nothing written later', async () => {
  const keys = [key, next];
  const late = await item('memory/me', 'from the removed one', { version: 5 });
  const after = await item('memory/me', 'after', { with_: next, version: 4 });
  const { seen } = await take(after, undefined, { keys });
  // It still has the old key, and the server helps it.
  await assert.rejects(take(late, seen, { keys }), { message: OLDER_COPY });
  await assert.rejects(take(late, seen, { keys, floor: 3 }), { message: OLDER_COPY });
  // Where nothing was seen before it is known to be there, and not read.
  const unread = await take(late, undefined, { keys, floor: 3 });
  assert.deepEqual([unread.seen.understood, unread.name, unread.value], [false, undefined, undefined]);
  // What was read while that key was in use stays read.
  assert.equal(await take(late, (await take(late, undefined, { keys })).seen, { keys, floor: 3 }), null);
  await assert.rejects(take(after), { message: NEWER_KEY });
  await assert.rejects(openKept([{ ...key, generation: 3 }], account, after));
});

test('what all of it is has the same sum as on a computer, in whatever order it comes', async () => {
  // The same value is in crates/daemon/src/jake/account_tests.rs.
  assert.equal(await sumOf(['b', 'a']), 'fb8e20fc2e4c3f248c60c39bd652f3c1347298bb977b8b4d5903b85055620603');
});
