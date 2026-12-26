// Proofs of the review of Jake's devices of 2026-12-25, turned around. Each test was written to
// show one finding and passed while that finding stood. Now each says what was promised, and
// passes only with the fix: a key is followed one generation at a time, through the closing list
// that the removal wrote once, and the account takes nothing of Jake's without the proof of the
// current key.
//
// The account here follows the rules of the migrations (accountOf in jake-standin.mjs). Whoever
// attacks does only what any signed-in device may ask it, with what a removed device still has.
// The last test is the limit that stays, and is named as that.
import test from 'node:test';
import assert from 'node:assert/strict';
import { follow } from '../lib/jake-device.mjs';
import { account, accountOf, another, desk, id, key, member, phone, proofOf, sealClosed, sealKey, sealList } from './jake-standin.mjs';

const followed = (account_, kept) => follow(account_, account, id(phone), phone.local, kept);
const shown = it => JSON.stringify([it.generation, it.proof, it.roster, [...it.ended], it.sealed, [...it.rows.keys()]]);

/** A phone that took the list of three devices, and a desk that then removed the third one. */
async function removed() {
  const lost = await another('Lost phone', 'phone');
  const account_ = accountOf();
  await account_.first(desk, key);
  const listed = [desk];
  for (const it of [phone, lost]) {
    await account_.list(member(it));
    listed.push(it);
    await account_.letIn(proofOf(key), desk, it, [key], [...listed]);
  }
  const kept = await followed(account_, { keys: [key], approver: id(desk) });
  assert.deepEqual([kept.keys.length, kept.members.length, kept.seen.version], [1, 3, 3]);
  // The removal, as a computer does it: one call, which starts the next key, writes the closing
  // list of the one that ends and clears away every other row. The phone is off and sees nothing.
  const real = { generation: key.generation + 1, secret: '11'.repeat(32), names: key.names };
  await account_.remove(proofOf(key), desk, key, real, [desk, phone]);
  // What the removed device makes with the key it kept: the keys after the real one.
  const theirs = [1, 2].map(step => ({ generation: real.generation + step, secret: `2${step}`.repeat(32), names: key.names }));
  return { account_, kept, lost, real, theirs };
}

test('a removed device that is still signed in writes nothing, and a phone takes the real key only', async () => {
  const { account_, kept, lost, real, theirs } = await removed();
  const before = shown(account_);
  // It has the key that ended, and so the proof of that key and no other. The account takes no
  // key, no list and no removal from it: not with that proof, not with one of a key it made up,
  // and not without one.
  for (const proof of [proofOf(key), proofOf(theirs[0]), proofOf({ ...real, secret: key.secret }), '', undefined]) {
    await assert.rejects(account_.remove(proof, lost, real, theirs[0], [desk, phone, lost]), /not_proven/);
    await assert.rejects(account_.letIn(proof, lost, phone, [theirs[0]], [desk, phone, lost]), /not_proven/);
  }
  assert.equal(shown(account_), before);
  const after = await followed(account_, kept);
  assert.deepEqual(after.keys, [key, real]);
  assert.deepEqual(after.members.map(id), [id(desk), id(phone)]);
  assert.equal(after.cannot, false);
});

test('a removed device cannot push the closing list out, and a phone that was off stops at the real key', async () => {
  const { account_, kept, lost, real, theirs } = await removed();
  // What it may still do as a signed-in device: list itself as one that waits. A removal by a
  // device of the person's would be the only thing that writes a closing list, and it is written
  // once: nothing replaces the one of the key the phone has.
  await account_.list(member(lost));
  const closing = JSON.stringify(await account_.closed(key.generation));
  await assert.rejects(account_.remove(proofOf(key), lost, key, theirs[0], [desk, phone, lost]), /not_proven/);
  assert.equal(JSON.stringify(await account_.closed(key.generation)), closing);

  // A server that helps it: it calls the removed device's newest key current, shows that device's
  // keys for the phone and a list under them, and closing lists for the generations that device
  // has a key of. It has no key of the real generation, so no closing list of it.
  account_.sealed.push(await sealKey(lost, phone, theirs[0]), await sealKey(lost, phone, theirs[1]), { ...await sealKey(lost, phone, theirs[0]), sender: desk.id });
  account_.ended.set(theirs[0].generation, sealClosed(theirs[0], [desk, phone, lost]));
  for (const closed of [undefined, sealClosed(theirs[0], [desk, phone, lost]), sealClosed(key, [desk, phone, lost]), sealList(real, 1, [desk, phone, lost])]) {
    if (closed) account_.ended.set(real.generation, { ...closed, generation: real.generation });
    Object.assign(account_, { generation: theirs[1].generation, roster: sealList(theirs[1], 1, [desk, phone]) });
    const after = await followed(account_, kept);
    // The phone goes as far as the person's own devices lead it, and no step further.
    assert.deepEqual(after.keys, [key, real]);
    assert.deepEqual([after.cannot, after.removed], [true, undefined]);
    // It keeps the list it had: nothing a removed device wrote is shown as Jake's devices.
    assert.deepEqual(after.members.map(it => it.name), ['Desk', 'Phone', 'Lost phone']);
  }
});

test('the limit that stays: a server that swaps the closing list for one the removed device made', async () => {
  const { account_, kept, lost, theirs } = await removed();
  // This is not something a signed-in device can do. The server itself throws away the closing
  // list the removal wrote, and puts one in its place that the removed device sealed with the key
  // that ended, which it still has. A phone that was off cannot tell the two apart. It ends only
  // with a chain of who let whom in, signed with the devices' own keys, which this step does not
  // have (see the head of crates/core/src/jake/roster.rs and docs/remote-threat-model.md).
  const forged = { ...theirs[0], generation: key.generation + 1 };
  account_.ended.set(key.generation, sealClosed(key, [desk, phone, lost]));
  account_.sealed = [await sealKey(lost, phone, forged)];
  account_.roster = sealList(forged, 1, [desk, phone, lost]);
  const after = await followed(account_, kept);
  assert.deepEqual(after.keys, [key, forged]);
});
