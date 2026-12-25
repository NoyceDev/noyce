// Proofs of the review of Jake's devices of 2026-12-25. Each test shows one finding and passes
// while that finding stands. When the finding is fixed its test fails: turn the last assertions
// around then, so the test says what was promised, and keep it.
//
// The account here follows the rules of the migrations. Whoever attacks does only what any
// signed-in device may ask it.
import test from 'node:test';
import assert from 'node:assert/strict';
import { follow } from '../lib/jake-device.mjs';
import { generateKeyPair } from '../lib/remote-crypto.mjs';
import { account, desk, id, key, phone, sealKey, sealList } from './jake-standin.mjs';

/**
 * The account as a phone reads it: the sealed keys, the current list, and the list from before the
 * last removal. `write` is noyce_jake_put_roster. `remove` is noyce_jake_remove: the list that was
 * current becomes the one from before, and the one that was there is gone.
 */
function honest() {
  const sealed = [];
  let [current, before] = [null, null];
  return {
    sealed,
    keys: async to => sealed.filter(it => it.recipient === to),
    lists: async () => [current, before],
    write: row => { current = row; },
    remove: row => { [current, before] = [row, current]; },
  };
}

/** A phone that took the list of three devices, and a desk that then removed the third one. */
async function removed() {
  const pair = await generateKeyPair();
  const lost = { id: 'c'.repeat(32), key: pair.publicHex, local: pair };
  const [old, me] = [id(desk), id(phone)];
  const cloud = honest();
  cloud.write(sealList(key, 4, [old, me, id(lost)]));
  const kept = await follow(cloud, account, me, phone.local, { keys: [key], approver: old });
  assert.deepEqual([kept.keys.length, kept.members.length, kept.seen.version], [1, 3, 4]);
  // The removal, as a computer does it: the list without the device under the old key, then the
  // next key with its first list. The phone is off and sees neither.
  const real = { generation: key.generation + 1, secret: '11'.repeat(32), names: key.names };
  cloud.write(sealList(key, 5, [old, me]));
  cloud.remove(sealList(real, 6, [old, me]));
  cloud.sealed.push(await sealKey(desk, phone, real));
  // What the removed device makes with the key it kept: the keys after the real one.
  const theirs = [1, 2].map(step => ({ generation: real.generation + step, secret: `2${step}`.repeat(32), names: key.names }));
  return { cloud, kept, lost, old, me, real, theirs };
}

test('a phone that reads the last list under its key takes nothing from the removed device', async () => {
  const { cloud, kept, lost, old, me, real, theirs } = await removed();
  // The removed device starts the next key for the phone and writes a list under it. The last
  // list under the phone's key is still in the account.
  cloud.sealed.push(await sealKey(lost, phone, theirs[0]));
  cloud.write(sealList(theirs[0], 7, [old, me]));
  const after = await follow(cloud, account, me, phone.local, kept);
  assert.deepEqual(after.keys, [key, real]);
  assert.deepEqual(after.members, [old, me]);
  // A computer in the same place takes that key: see
  // a_removed_device_that_is_still_signed_in_gives_a_computer_a_key_of_its_own_making in
  // crates/daemon/src/jake/devices_review_tests.rs. The two sides do not check the same.
});

test('a removed device pushes the last list out of the account, and a phone that was off takes its key', async () => {
  const { cloud, kept, lost, old, me, real, theirs } = await removed();
  // The account keeps one list from before. The removed device is still signed in: it lists
  // itself, removes itself with the next key started, and does that once more. Both lists a
  // device of the person's wrote are gone from what the account shows.
  cloud.sealed.push(await sealKey(lost, phone, theirs[0]), await sealKey(lost, phone, theirs[1]));
  cloud.remove(sealList(theirs[0], 7, [old, me, id(lost)]));
  cloud.remove(sealList(theirs[1], 8, [old, me]));
  const shown = (await cloud.lists()).map(it => [it.version, it.generation]);
  assert.deepEqual(shown, [[8, theirs[1].generation], [7, theirs[0].generation]]);

  const after = await follow(cloud, account, me, phone.local, kept);
  // The phone's newest key is one the removed device made, and its list looks as it should.
  assert.deepEqual(after.keys, [key, real, ...theirs]);
  assert.deepEqual(after.members, [old, me]);
  assert.equal(after.removed, undefined);
});
