import test from 'node:test';
import assert from 'node:assert/strict';
import { answer, answered, ask, follow, keysFrom, listUnder, newCode, NOT_OURS, OLDER_LIST, openFrom, openKey, readCode, sealFor, tag, WRONG_ANSWER } from '../lib/jake-device.mjs';
import { generateKeyPair } from '../lib/remote-crypto.mjs';
import { account, bytes, desk, id, join, key, phone, sealKey, sealList, vault } from './jake-standin.mjs';

// The values the Rust side makes and checks too (crates/core/src/jake): one written description,
// two programs, the same bytes.
const [old, fresh] = [id(desk), id(phone)];
const local = phone.local;

test('a code is shown, read back and refused with one character wrong', async () => {
  assert.equal(await newCode(bytes(join.random)), join.code);
  assert.equal(await readCode(join.code), join.code.replaceAll('-', '').slice(0, 16));
  assert.equal(await readCode(join.code.toLowerCase().replaceAll('-', ' ')), await readCode(join.code));
  // O and 0, I, L and 1 are the same key to a person.
  assert.equal(await readCode(join.code.replace('1', 'l').replace('0', 'o')), await readCode(join.code));
  for (const wrong of [join.code.slice(1), `${join.code}0`, join.code.replace('B', 'C'), '', 'U'.repeat(20)]) assert.equal(await readCode(wrong), null, wrong);
  assert.match(await newCode(), /^([0-9A-HJKMNP-TV-Z]{5}-){3}[0-9A-HJKMNP-TV-Z]{5}$/);
  assert.notEqual(await newCode(), await newCode());
});

test('the tag and the answer are the ones the computer makes', async () => {
  assert.equal(await tag(join.code, account, fresh), join.tag);
  assert.equal(await answer(join.code, account, fresh, old, join.generation), join.answer);
  await assert.rejects(tag('BGNTZ-49EKR-X27CH-P9XA2', account, fresh), /typing mistake/);
});

test('a sealed question and its answer are the bytes the computer makes, and open for nothing else', async () => {
  const numbers = { computer: join.exchange.computer_nonce, phone: join.exchange.phone_nonce };
  for (const side of ['ask', 'reply']) {
    const it = join.exchange[side];
    assert.equal(await sealFor(side, key, account, numbers, it.content, bytes(it.salt)), it.sealed);
    assert.equal(await openFrom(side, key, account, numbers, it.sealed), it.content);
  }
  const asked = join.exchange.ask.sealed;
  assert.notEqual(await sealFor('ask', key, account, numbers, 'x'), await sealFor('ask', key, account, numbers, 'x'));
  // A question is no answer: what a phone sent cannot be sent back to it.
  await assert.rejects(openFrom('reply', key, account, numbers, asked));
  // Other numbers, an older or another key, another account, one changed character, nothing.
  await assert.rejects(openFrom('ask', key, account, { ...numbers, computer: numbers.phone }, asked));
  await assert.rejects(openFrom('ask', key, account, { ...numbers, phone: numbers.computer }, asked));
  await assert.rejects(openFrom('ask', { ...key, generation: 1 }, account, numbers, asked));
  await assert.rejects(openFrom('ask', { ...key, secret: '07'.repeat(32) }, account, numbers, asked));
  await assert.rejects(openFrom('ask', key, '6f1c0d6e-1111-4222-8333-944455556667', numbers, asked));
  await assert.rejects(openFrom('ask', key, account, numbers, asked.replace(/.$/, c => (c === '0' ? '1' : '0'))));
  for (const nothing of ['', '00', 'zz', undefined, null]) await assert.rejects(openFrom('ask', key, account, numbers, nothing));
  // Numbers of another shape could run into each other: none is taken.
  for (const odd of ['', '0123', numbers.computer.toUpperCase(), `${numbers.computer.slice(0, 31)}|`]) {
    await assert.rejects(sealFor('ask', key, account, { ...numbers, computer: odd }, 'x'));
    await assert.rejects(openFrom('ask', key, account, { ...numbers, phone: odd }, asked));
  }
});

test('the key a computer sealed opens for the device it was sealed for and nobody else', async () => {
  const sealed = { generation: vault.sealed_key.generation, sealed: vault.sealed_key.sealed };
  assert.deepEqual(await openKey(local, fresh.id, account, old, sealed), { generation: 2, secret: vault.key.secret, names: vault.key.names });
  const other = { privateKey: bytes(vault.devices[0].private), publicHex: old.key };
  await assert.rejects(openKey(other, fresh.id, account, old, sealed));
  await assert.rejects(openKey(local, 'c'.repeat(32), account, old, sealed));
  await assert.rejects(openKey(local, fresh.id, account, { ...old, key: fresh.key }, sealed));
  await assert.rejects(openKey(local, fresh.id, account, old, { ...sealed, generation: 3 }));
  await assert.rejects(openKey(local, fresh.id, '6f1c0d6e-1111-4222-8333-944455556667', old, sealed));
  const flipped = sealed.sealed.slice(0, -1) + (sealed.sealed.endsWith('0') ? '1' : '0');
  await assert.rejects(openKey(local, fresh.id, account, old, { ...sealed, sealed: flipped }));
  await assert.rejects(openKey(local, fresh.id, account, old, { ...sealed, sealed: 'zz' }));
});

// An account that holds what the two devices write, and that a test can make lie.
function cloud() {
  const rows = new Map();
  const sealed = [];
  const lists = [];
  return {
    rows, sealed, listed: lists,
    list: async row => { rows.set(row.id, { ...row }); },
    unlist: async id => { rows.delete(id); },
    device: async id => (rows.has(id) ? { ...rows.get(id) } : null),
    keys: async to => sealed.filter(it => it.recipient === to),
    lists: async () => lists,
  };
}
const me = { ...fresh, kind: 'phone', name: 'Pixel' };
async function waiting() {
  const account_ = cloud();
  account_.rows.set(old.id, { ...old, kind: 'desktop', name: 'desk' });
  await ask(account_, account, me, join.code);
  return account_;
}
const letIn = (account_, by = old.id, said = join.answer) => {
  Object.assign(account_.rows.get(fresh.id), { answer: said, answered_by: by, answered_generation: join.generation });
  account_.sealed.push({ recipient: fresh.id, sender: by, generation: 2, sealed: vault.sealed_key.sealed });
};

test('a waiting phone takes the key only from what answers with its code', async () => {
  const account_ = await waiting();
  assert.equal(account_.rows.get(fresh.id).tag, join.tag);
  assert.equal(await answered(account_, account, me, local, join.code), null);
  letIn(account_);
  const got = await answered(account_, account, me, local, join.code);
  assert.deepEqual(got, { approver: old, keys: [{ generation: 2, secret: vault.key.secret, names: vault.key.names }] });
});

test('an answer made without the code, for another key or by a swapped device is refused', async () => {
  const refused = async change => {
    const account_ = await waiting();
    letIn(account_);
    change(account_);
    await assert.rejects(answered(account_, account, me, local, join.code), { message: WRONG_ANSWER });
  };
  // Something that is signed in but never saw the code.
  await refused(it => { it.rows.get(fresh.id).answer = join.tag; });
  // The account swaps the key of the device that answered, or says another device did.
  await refused(it => { it.rows.get(old.id).key = fresh.key; });
  await refused(it => { it.rows.set('c'.repeat(32), { id: 'c'.repeat(32), key: old.key }); it.rows.get(fresh.id).answered_by = 'c'.repeat(32); });
  await refused(it => { it.rows.delete(old.id); });
  // Another generation than the one that was answered, and a key that is not the one sealed.
  await refused(it => { it.rows.get(fresh.id).answered_generation = 3; });
  await refused(it => { it.sealed[0].sealed = it.sealed[0].sealed.replace(/.$/, c => (c === '0' ? '1' : '0')); });

  // The account swaps this device's own key: that is not this device, so nothing is taken.
  const swapped = await waiting();
  letIn(swapped);
  swapped.rows.get(fresh.id).key = old.key;
  assert.equal(await answered(swapped, account, me, local, join.code), null);
  // The key is held back: there is nothing yet, and keys from somebody else do not count.
  const held = await waiting();
  letIn(held);
  held.sealed[0].sender = 'c'.repeat(32);
  assert.equal(await answered(held, account, me, local, join.code), null);
});

test('later keys are taken only from the device that let this one in', async () => {
  const account_ = await waiting();
  letIn(account_);
  // A key somebody else sealed is not looked at; one from the approver that does not open is said.
  account_.sealed.push({ recipient: fresh.id, sender: 'c'.repeat(32), generation: 3, sealed: vault.sealed_key.sealed });
  assert.deepEqual((await keysFrom(account_, account, fresh.id, local, old)).map(it => it.generation), [2]);
  account_.sealed.push({ recipient: fresh.id, sender: old.id, generation: 3, sealed: vault.sealed_key.sealed });
  await assert.rejects(keysFrom(account_, account, fresh.id, local, old));
});

test('the list of devices opens with the key it was sealed with, and an older one is refused', async () => {
  const account_ = cloud();
  const listed = { version: join.list.version, generation: key.generation, format: join.list.format, sealed: join.list.sealed };
  // The current list, and next to it the last one of the key before.
  account_.listed.push(listed, null);
  const first = await listUnder(account_, account, key);
  assert.deepEqual(first.devices, [old, fresh]);
  assert.deepEqual([first.seen.version, first.seen.generation, first.seen.digest.length], [1, 2, 64]);
  // The one it has seen says nothing new. A key of another generation has no list here.
  assert.equal(await listUnder(account_, account, key, first.seen), null);
  assert.equal(await listUnder(account_, account, { ...key, generation: 3 }), null);
  // The account brings back a list from before, or another one under the same number.
  await assert.rejects(listUnder(account_, account, key, { ...first.seen, version: 2 }), { message: OLDER_LIST });
  await assert.rejects(listUnder(account_, account, key, { ...first.seen, digest: '0'.repeat(64) }), { message: OLDER_LIST });
  // A list nobody with Jake's key wrote: changed, renumbered, sealed with another key, or no list.
  const shown = async change => { account_.listed[0] = { ...listed, ...change }; return listUnder(account_, account, key); };
  await assert.rejects(shown({ sealed: listed.sealed.replace(/.$/, c => (c === '0' ? '1' : '0')) }), { message: NOT_OURS });
  await assert.rejects(shown({ version: 2 }), { message: NOT_OURS });
  await assert.rejects(shown({ format: 2 }), { message: NOT_OURS });
  await assert.rejects(shown({ sealed: 'zz' }), { message: NOT_OURS });
  await assert.rejects(shown({ version: 0 }), { message: NOT_OURS });
  await assert.rejects(shown(sealList({ ...key, secret: '07'.repeat(32) }, 1, [old, fresh])), { message: NOT_OURS });
  assert.deepEqual((await shown(sealList(key, 5, [old]))).devices, [old]);
  // Twice the same device, and a key that is none.
  await assert.rejects(shown(sealList(key, 5, [old, old])), { message: NOT_OURS });
  await assert.rejects(shown(sealList(key, 5, [{ ...old, key: 'zz' }])), { message: NOT_OURS });
});

test('a newer key is taken from a device the sealed list names, and from nobody else', async () => {
  const next = { generation: 3, secret: '11'.repeat(32), names: key.names };
  const pair = await generateKeyPair();
  const laptop = { id: 'c'.repeat(32), key: pair.publicHex, local: pair };
  const stranger = { ...laptop, id: 'd'.repeat(32) };
  const me = fresh;
  const kept = { keys: [key], approver: old };
  const generations = async (account_, has = kept) => (await follow(account_, account, me, local, has)).keys?.map(it => it.generation);

  // Before it took a list, the device that let it in is the only one it knows.
  const early = cloud();
  early.sealed.push(await sealKey(laptop, phone, next));
  assert.deepEqual(await generations(early), [2]);
  early.sealed.push(await sealKey(desk, phone, next));
  assert.deepEqual(await generations(early), [2, 3]);

  // The list under the key it has names the laptop: the next key may come from there. This is the
  // removal another computer made, which leaves the last list of the old key in the account.
  const account_ = cloud();
  account_.listed.push(null, sealList(key, 4, [old, fresh, laptop]));
  account_.sealed.push(await sealKey(stranger, phone, next));
  const before = await follow(account_, account, me, local, kept);
  assert.deepEqual([before.keys.length, before.members.length, before.seen.version], [1, 3, 4]);
  account_.sealed.push(await sealKey(laptop, phone, next));
  const after = await follow(account_, account, me, local, kept);
  assert.deepEqual(after.keys, [key, next]);
  // Two removals while it was off: each key comes from a device of the list under the one before.
  const last = { generation: 4, secret: '12'.repeat(32), names: key.names };
  account_.listed[0] = sealList(last, 9, [fresh, laptop]);
  account_.listed[1] = sealList(next, 8, [fresh, laptop]);
  account_.sealed.push(await sealKey(laptop, phone, last));
  assert.deepEqual(await generations(account_, after), [2, 3, 4]);
  // A key that is said to come from a listed device and was sealed by another one does not open.
  const forged = cloud();
  forged.listed.push(sealList(key, 4, [old, fresh]));
  forged.sealed.push({ ...await sealKey(stranger, phone, next), sender: old.id });
  assert.deepEqual(await generations(forged), [2]);

  // A list that leaves this device out: it was removed. A new device takes nothing from such a
  // list, which may be from before it was let in.
  const gone = cloud();
  gone.listed.push(null, sealList(key, 5, [old, laptop]));
  gone.sealed.push(await sealKey(laptop, phone, next));
  assert.deepEqual(await follow(gone, account, me, local, { ...kept, members: before.members, seen: before.seen }), { removed: true });
  assert.deepEqual(await generations(gone), [2]);
  // The account shows an older list again to bring a removed device back: nothing is taken.
  gone.listed[1] = sealList(key, 3, [old, fresh, stranger]);
  await assert.rejects(follow(gone, account, me, local, { ...kept, members: before.members, seen: before.seen }), { message: OLDER_LIST });
});
