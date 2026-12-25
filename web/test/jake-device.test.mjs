import test from 'node:test';
import assert from 'node:assert/strict';
import { answer, answered, ask, deviceId, follow, inherit, keysFrom, listUnder, newCode, NOT_OURS, OLDER_LIST, openFrom, openKey, openNote, OTHER_KEY, readCode, sealFor, staying, tag, take, WRONG_ANSWER } from '../lib/jake-device.mjs';
import { account, accountOf, another, bytes, desk, id, join, key, member, oldDesk, oldPhone, phone, proofOf, sealClosed, sealKey, sealList, sealNote, vault } from './jake-standin.mjs';

// The values the Rust side makes and checks too (crates/core/src/jake): one written description,
// two programs, the same bytes. They were sealed under the ids of vault-v1.json.
const [old, fresh] = [id(oldDesk), id(oldPhone)];
const local = phone.local;
const NOW = 1_800_000_500;
const flipped = sealed => sealed.replace(/.$/, c => (c === '0' ? '1' : '0'));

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

test('the id of a device is made from its key, as the computer and the account make it', async () => {
  assert.deepEqual([await deviceId(oldDesk.key), await deviceId(oldPhone.key)], join.ids);
  assert.deepEqual([desk.id, phone.id], join.ids);
  assert.notEqual(await deviceId(oldDesk.key), await deviceId(oldPhone.key));
  assert.match(await deviceId((await another('x')).key), /^[0-9a-f]{32}$/);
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
  await assert.rejects(openFrom('ask', key, account, numbers, flipped(asked)));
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
  await assert.rejects(openKey(local, fresh.id, account, old, { ...sealed, sealed: flipped(sealed.sealed) }));
  await assert.rejects(openKey(local, fresh.id, account, old, { ...sealed, sealed: 'zz' }));
});

test('what a device hands the one it lets in opens for that one alone', async () => {
  // The checked-in note is one the Rust side opens and makes again byte for byte.
  const handed = await openNote(local, phone.id, account, id(desk), join.note.sealed);
  assert.deepEqual(handed, JSON.parse(join.note.content));
  await assert.rejects(openNote(desk.local, phone.id, account, id(desk), join.note.sealed));
  await assert.rejects(openNote(local, phone.id, account, id(phone), join.note.sealed));
  await assert.rejects(openNote(local, phone.id, account, { ...id(desk), id: 'c'.repeat(32) }, join.note.sealed));
  await assert.rejects(openNote(local, desk.id, account, id(desk), join.note.sealed));
  await assert.rejects(openNote(local, phone.id, '6f1c0d6e-1111-4222-8333-944455556667', id(desk), join.note.sealed));
  await assert.rejects(openNote(local, phone.id, account, id(desk), flipped(join.note.sealed)));
  for (const nothing of ['', 'zz', null, undefined]) await assert.rejects(openNote(local, phone.id, account, id(desk), nothing));
  // Jake's key sealed for the same device is no note.
  await assert.rejects(openNote(local, phone.id, account, id(desk), (await sealKey(desk, phone, key)).sealed));

  // What is taken from it: every device under the id of its key, with when it was first seen.
  const known = await inherit({}, handed);
  assert.deepEqual(Object.keys(known), join.ids);
  assert.deepEqual(known[desk.id], { key: desk.key, kind: 'computer', name: 'Desk', first_seen: 1_800_000_000 });
  // What this device knows itself stays.
  const mine = { [desk.id]: { key: desk.key, kind: 'computer', name: 'My desk', first_seen: 5 } };
  assert.deepEqual((await inherit(mine, handed))[desk.id], mine[desk.id]);
  // Not a note: another key under an id, no name, a kind that is none, no time, too many, no object.
  const one = { ...handed[desk.id] };
  await assert.rejects(inherit({}, { [phone.id]: one }), { message: OTHER_KEY });
  for (const wrong of [{ name: '' }, { name: 'x'.repeat(81) }, { name: 'a\nb' }, { kind: 'toaster' }, { first_seen: '1' }, { key: 'zz' }]) {
    await assert.rejects(inherit({}, { [desk.id]: { ...one, ...wrong } }), { message: NOT_OURS }, JSON.stringify(wrong));
  }
  for (const wrong of [null, [], 'x', Object.fromEntries(Array.from({ length: 33 }, (_, at) => [`${at}`, one]))]) await assert.rejects(inherit({}, wrong), { message: NOT_OURS });
});

const me = member(phone);
const kindOf = it => ({ ...id(it), kind: it.kind, name: it.name });
/** An account with the desk, and the phone listed in it with its code. */
async function waiting() {
  const account_ = accountOf();
  await account_.first(desk, key);
  await ask(account_, account, me, join.code);
  return account_;
}
/** The desk lets the phone in, with the answer its code makes and what the desk knows. */
async function letIn(account_, more = {}) {
  const said = await answer(join.code, account, me, id(desk), key.generation);
  const known = { [desk.id]: { key: desk.key, kind: 'computer', name: 'Desk', first_seen: 100 }, [phone.id]: { key: phone.key, kind: 'phone', name: 'Phone', first_seen: 200 } };
  await account_.letIn(proofOf(key), desk, phone, [key], [desk, phone], { answer: said, memory: await sealNote(desk, phone, known), ...more });
  return known;
}

test('a waiting phone takes the key and what the computer knows only from what answers with its code', async () => {
  const account_ = await waiting();
  assert.equal(account_.rows.get(phone.id).tag, await tag(join.code, account, me));
  assert.equal(await answered(account_, account, me, local, join.code, NOW), null);
  const known = await letIn(account_);
  assert.deepEqual(await answered(account_, account, me, local, join.code, NOW), { approver: id(desk), keys: [key], known, alone_since: null });

  // Without what the computer knows, or with something only the account could have written
  // there, the phone knows the others only from now on, and says since when.
  for (const memory of [null, await sealNote(await another('x'), phone, known), flipped(await sealNote(desk, phone, known)), await sealNote(desk, phone, { [desk.id]: { ...known[phone.id] } })]) {
    const alone = await waiting();
    await letIn(alone, { memory });
    assert.deepEqual(await answered(alone, account, me, local, join.code, NOW), { approver: id(desk), keys: [key], known: {}, alone_since: NOW });
  }
});

test('a phone whose waiting row was cleared away lists itself again with the same code', async () => {
  const account_ = await waiting();
  // A removal clears away every row that only waits.
  account_.rows.delete(phone.id);
  assert.equal(await answered(account_, account, me, local, join.code, NOW), null);
  assert.deepEqual(account_.rows.get(phone.id), { ...me, tag: await tag(join.code, account, me) });
  // A device is listed under the id of its key and no other, and a code is shown only when it is.
  await assert.rejects(ask(accountOf(), account, { ...me, id: 'c'.repeat(32) }, join.code), /not_its_key/);
});

test('an answer made without the code, for another key or by a swapped device is refused', async () => {
  const refused = async change => {
    const account_ = await waiting();
    await letIn(account_);
    await change(account_);
    await assert.rejects(answered(account_, account, me, local, join.code, NOW), { message: WRONG_ANSWER });
  };
  const other = await another('theirs');
  // Something that is signed in but never saw the code.
  await refused(it => { it.rows.get(phone.id).answer = join.tag; });
  // The account swaps the key of the device that answered, or says another device did.
  await refused(it => { it.rows.get(desk.id).key = phone.key; });
  await refused(it => { it.rows.set(other.id, kindOf(other)); it.rows.get(phone.id).answered_by = other.id; });
  await refused(it => { it.rows.set('c'.repeat(32), { ...kindOf(desk), id: 'c'.repeat(32) }); it.rows.get(phone.id).answered_by = 'c'.repeat(32); });
  await refused(it => { it.rows.delete(desk.id); });
  // The phone itself is said to have answered.
  await refused(it => { it.rows.get(phone.id).answered_by = phone.id; });
  // Another generation than the one that was answered, and a key that is not the one sealed.
  await refused(it => { it.rows.get(phone.id).answered_generation = 3; });
  await refused(it => { const row = it.sealed.find(one => one.recipient === phone.id); row.sealed = flipped(row.sealed); });

  // The account swaps this device's own key: that is not this device, so nothing is taken.
  const swapped = await waiting();
  await letIn(swapped);
  swapped.rows.get(phone.id).key = desk.key;
  assert.equal(await answered(swapped, account, me, local, join.code, NOW), null);
  // The key is held back: there is nothing yet, and keys from somebody else do not count.
  const held = await waiting();
  await letIn(held);
  held.sealed.find(one => one.recipient === phone.id).sender = other.id;
  assert.equal(await answered(held, account, me, local, join.code, NOW), null);
});

test('the keys of the device that let this one in are taken from it and from nobody else', async () => {
  const account_ = await waiting();
  await letIn(account_);
  const other = await another('theirs');
  const next = { generation: 3, secret: '11'.repeat(32), names: key.names };
  // A key somebody else sealed is not looked at; one from the approver that does not open is said.
  account_.sealed.push(await sealKey(other, phone, next));
  assert.deepEqual((await keysFrom(account_, account, phone.id, local, id(desk))).map(it => it.generation), [2]);
  account_.sealed.push({ ...await sealKey(other, phone, next), sender: desk.id });
  await assert.rejects(keysFrom(account_, account, phone.id, local, id(desk)));
});

test('the list of devices opens with the key it was sealed with, and an older one is refused', async () => {
  const listed = { version: join.list.version, generation: key.generation, format: join.list.format, sealed: join.list.sealed };
  const first = await listUnder(account, key, listed);
  assert.deepEqual(first.devices, [member(desk), member(phone)]);
  assert.deepEqual([first.seen.version, first.seen.generation, first.seen.digest.length], [1, 2, 64]);
  // The one it has seen says nothing new.
  assert.equal(await listUnder(account, key, listed, first.seen), null);
  // No list, or one under another key: the list is always sealed with the current key.
  await assert.rejects(listUnder(account, key, null), { message: OLDER_LIST });
  await assert.rejects(listUnder(account, { ...key, generation: 3 }, listed), { message: OLDER_LIST });
  // The account brings back a list from before, or another one under the same number.
  await assert.rejects(listUnder(account, key, listed, { ...first.seen, version: 2 }), { message: OLDER_LIST });
  await assert.rejects(listUnder(account, key, listed, { ...first.seen, digest: '0'.repeat(64) }), { message: OLDER_LIST });
  // A list nobody with Jake's key wrote: changed, renumbered, sealed with another key, or no list.
  const shown = change => listUnder(account, key, { ...listed, ...change });
  await assert.rejects(shown({ sealed: flipped(listed.sealed) }), { message: NOT_OURS });
  await assert.rejects(shown({ version: 2 }), { message: NOT_OURS });
  await assert.rejects(shown({ format: 2 }), { message: NOT_OURS });
  await assert.rejects(shown({ sealed: 'zz' }), { message: NOT_OURS });
  await assert.rejects(shown({ version: 0 }), { message: NOT_OURS });
  await assert.rejects(shown(sealList({ ...key, secret: '07'.repeat(32) }, 1, [desk, phone])), { message: NOT_OURS });
  // The closing list of the same key is another item: it does not pass for the list.
  await assert.rejects(shown({ sealed: join.closed.sealed }), { message: NOT_OURS });
  assert.deepEqual((await shown(sealList(key, 5, [desk]))).devices, [member(desk)]);
  // Twice the same device, a name or a kind that is none, and a key that is none.
  await assert.rejects(shown(sealList(key, 5, [desk, desk])), { message: NOT_OURS });
  await assert.rejects(shown(sealList(key, 5, [{ ...desk, name: '' }])), { message: NOT_OURS });
  await assert.rejects(shown(sealList(key, 5, [{ ...desk, kind: 'toaster' }])), { message: NOT_OURS });
  await assert.rejects(shown(sealList(key, 5, [{ ...desk, key: 'zz' }])), { message: NOT_OURS });
  // A device with Jake's key puts another key under a known id, or a key under an id of its choosing.
  await assert.rejects(shown(sealList(key, 5, [desk, { ...phone, key: desk.key }])), { message: OTHER_KEY });
  await assert.rejects(shown(sealList(key, 5, [desk, { ...phone, id: 'c'.repeat(32) }])), { message: OTHER_KEY });
});

test('a device keeps the name it first saw under an id, and says when a list calls it something else', () => {
  const [a, b] = [member(desk), member(phone)];
  const first = take({}, [a], 10);
  assert.deepEqual(first.known, { [a.id]: { key: a.key, kind: 'computer', name: 'Desk', first_seen: 10 } });
  // A device with Jake's key gives two entries each other's names. Each stays what it was here,
  // and what the list calls it now is noted with the time it was first seen like that.
  const both = take(first.known, [a, b], 20);
  const swapped = take(both.known, [{ ...a, name: 'Phone', kind: 'phone' }, { ...b, name: 'Desk', kind: 'computer' }], 30);
  assert.deepEqual(swapped.members, [a, b]);
  assert.deepEqual(swapped.known[a.id], { key: a.key, kind: 'computer', name: 'Desk', first_seen: 10, renamed: { name: 'Phone', kind: 'phone', since: 30 } });
  assert.deepEqual(swapped.known[b.id].renamed, { name: 'Desk', kind: 'computer', since: 30 });
  // Seen again the same way, the time stays. Named as before again, the note goes.
  const again = take(swapped.known, [{ ...a, name: 'Phone', kind: 'phone' }, b], 40);
  assert.equal(again.known[a.id].renamed.since, 30);
  assert.deepEqual(again.known[b.id], both.known[b.id]);
  // What was known is not changed in place, and a device that left a list is still remembered.
  assert.deepEqual(first.known[a.id].renamed, undefined);
  assert.deepEqual(Object.keys(take(both.known, [a], 50).known), Object.keys(both.known));
});

test('before a removal every device that stays is shown as this device knows it, the doubtful ones first', async () => {
  const [laptop, tablet, late] = [await another('Laptop'), await another('Tablet', 'phone'), await another('Late')];
  const gone = await another('Lost phone', 'phone');
  const known = {
    [desk.id]: { key: desk.key, kind: 'computer', name: 'Desk', first_seen: 100 },
    [laptop.id]: { key: laptop.key, kind: 'computer', name: 'Laptop', first_seen: 200, renamed: { name: 'Lost phone', kind: 'phone', since: 400 } },
    [gone.id]: { key: gone.key, kind: 'phone', name: 'Lost phone', first_seen: 300 },
    [tablet.id]: { key: tablet.key, kind: 'phone', name: 'Tablet', first_seen: 300 },
    [phone.id]: { key: phone.key, kind: 'phone', name: 'Phone', first_seen: 350 },
  };
  // What the computer answers: the devices it would seal the next key for, under its own names.
  const confirm = { device: { id: gone.id, name: 'x', kind: 'phone' }, staying: [desk, { ...laptop, name: 'Lost phone', kind: 'phone' }, tablet, late, phone].map(member) };
  const shown = await staying(known, confirm, phone.id);
  // Seen at the same moment as the removed one counts as "it could have added it", and so does
  // one this device never saw. The newest come first; this device itself is never in doubt.
  assert.deepEqual(shown.map(it => [it.name, it.since, it.first_seen]), [['Tablet', true, 300], ['Late', true, null], ['Phone', false, 350], ['Laptop', false, 200], ['Desk', false, 100]]);
  // The name and kind are this device's own, with what the list calls it noted, and each comes
  // with the key the next key will be sealed for.
  const kept = shown.find(it => it.id === laptop.id);
  assert.deepEqual(kept, { id: laptop.id, key: laptop.key, kind: 'computer', name: 'Laptop', first_seen: 200, since: false, renamed: known[laptop.id].renamed });
  // It does not know the removed device: then it cannot tell, and marks every other one.
  const without = Object.fromEntries(Object.entries(known).filter(([its]) => its !== gone.id));
  assert.deepEqual((await staying(without, confirm, phone.id)).map(it => it.since), [true, true, true, true, false]);
  // A device under an id that is not its key's is not shown as one that stays.
  await assert.rejects(staying(known, { ...confirm, staying: [{ ...member(desk), key: laptop.key }] }, phone.id), { message: OTHER_KEY });
  assert.deepEqual(await staying(known, { device: confirm.device }, phone.id), []);
});

const next = { generation: 3, secret: '11'.repeat(32), names: key.names };
const last = { generation: 4, secret: '12'.repeat(32), names: key.names };
const generations = it => it.keys?.map(one => one.generation);
/** The desk, the phone and a laptop read Jake, and the phone has taken that list. */
async function three() {
  const laptop = await another('Laptop');
  const account_ = accountOf();
  await account_.first(desk, key);
  for (const [it, devices] of [[phone, [desk, phone]], [laptop, [desk, phone, laptop]]]) {
    await account_.list(member(it));
    await account_.letIn(proofOf(key), desk, it, [key], devices);
  }
  const kept = await follow(account_, account, id(phone), local, { keys: [key], approver: id(desk) }, NOW);
  assert.deepEqual([generations(kept), kept.members.map(it => it.name), kept.seen.version, kept.listed, kept.cannot, kept.said], [[2], ['Desk', 'Phone', 'Laptop'], 3, true, false, null]);
  assert.deepEqual(Object.values(kept.known).map(it => it.first_seen), [NOW, NOW, NOW]);
  return { account_, laptop, kept };
}
const followed = (account_, kept) => follow(account_, account, id(phone), local, kept, NOW + 60);
/** The same account with something a server that lies shows instead. */
const shows = (from, change = {}) => Object.assign(accountOf(), { rows: new Map(from.rows), sealed: [...from.sealed], generation: from.generation, proof: from.proof, roster: from.roster, ended: new Map(from.ended), ...change });

test('the next key is taken through the closing list of the key before, one generation at a time', async () => {
  const { account_, laptop, kept } = await three();
  // The laptop removes the desk, and then a device that came later. The phone was off for both.
  await account_.remove(proofOf(key), laptop, key, next, [phone, laptop]);
  const tablet = await another('Tablet', 'phone');
  await account_.list(member(tablet));
  await account_.letIn(proofOf(next), laptop, tablet, [key, next], [phone, laptop, tablet]);
  await account_.remove(proofOf(next), laptop, next, last, [phone, laptop]);
  const after = await followed(account_, kept);
  assert.deepEqual([generations(after), after.members.map(it => it.name), after.seen, after.cannot], [[2, 3, 4], ['Phone', 'Laptop'], { ...after.seen, version: 1, generation: 4 }, false]);
  // It remembers the devices by itself: the desk that went is still known, with when it was first seen.
  assert.equal(after.known[desk.id].first_seen, NOW);
  // Nothing more to follow: the same again.
  assert.deepEqual(await followed(account_, after), after);

  // A generation is never skipped: the key after the next one, sealed by a device on the closing
  // list this device can read, is not taken while the one between is held back.
  const held = shows(account_, { sealed: account_.sealed.filter(row => !(row.recipient === phone.id && row.generation === 3)) });
  const stuck = await followed(held, kept);
  assert.deepEqual([generations(stuck), stuck.cannot, stuck.members.length], [[2], true, 3]);
  // It keeps what it has and goes on when the link is there.
  assert.deepEqual(generations(await followed(account_, stuck)), [2, 3, 4]);
});

test('an older key ends on this device 30 days after it took the newest one, also when the account holds the list back', async () => {
  const { account_, laptop, kept } = await three();
  await account_.remove(proofOf(key), laptop, key, next, [phone, laptop]);
  const day = 86_400;
  // The account always shows the list from before, so nothing says that the older key is done with.
  const held = shows(account_, { roster: null });
  const at = async (it, seconds) => follow(held, account, id(phone), local, it, NOW + seconds);
  let it = await at(kept, 0);
  assert.deepEqual([generations(it), it.floor], [[2, 3], 1]);
  for (const seconds of [30, 10 * day, 10 * day + 60, 29 * day]) {
    it = await at(it, seconds);
    assert.equal(it.floor, 1, String(seconds));
  }
  // A clock that is set back by a year takes away nothing that was counted.
  it = await at(it, -365 * day);
  assert.equal(it.floor, 1);
  assert.equal((await at(it, -364 * day)).floor, 3);
  // Off for a long time: one day more.
  it = await at(await at(kept, 0), 400 * day);
  assert.equal(it.floor, 1);
  assert.equal((await at(it, 401 * day)).floor, 3);
});

test('a key from a device that is not on the closing list is not taken, whatever the account says', async () => {
  const { account_, laptop, kept } = await three();
  const theirs = await another('Theirs');
  const made = { generation: 3, secret: 'ee'.repeat(32), names: key.names };
  // The account says a newer key is current and shows one, sealed for the phone by a stranger, by
  // a stranger under the desk's id, and by the desk without a closing list.
  const lies = async change => {
    const lying = shows(account_, { generation: 3, roster: sealList(made, 1, [desk, phone, laptop]) });
    await change(lying);
    const after = await followed(lying, kept);
    assert.deepEqual([generations(after), after.cannot, after.members.length, after.seen.version], [[2], true, 3, 3]);
  };
  await lies(async it => { it.sealed.push(await sealKey(theirs, phone, made)); });
  await lies(async it => { it.sealed.push({ ...await sealKey(theirs, phone, made), sender: desk.id }); });
  await lies(async it => { it.sealed.push(await sealKey(desk, phone, made)); });
  // A closing list that is not one: sealed with another key, the list itself in its place, one
  // of another generation, changed, or of another format.
  for (const closed of [sealClosed({ ...key, secret: '07'.repeat(32) }, [desk, phone]), sealList(key, 1, [desk, phone]), sealClosed(next, [desk, phone]), { ...sealClosed(key, [desk, phone]), sealed: 'zz' }, { ...sealClosed(key, [desk, phone]), format: 2 }]) {
    await lies(async it => { it.ended.set(2, closed); it.sealed.push(await sealKey(desk, phone, made)); });
  }
  // The closing list names the desk and the phone: a key from the laptop, which was on the list
  // the phone remembers, is not taken. What it remembers is never asked.
  await lies(async it => { it.ended.set(2, sealClosed(key, [desk, phone])); it.sealed.push(await sealKey(laptop, phone, made)); });
  // A closing list that names a device under a key that is not its own is no closing list.
  await lies(async it => { it.ended.set(2, sealClosed(key, [desk, phone, { ...laptop, key: theirs.key }])); it.sealed.push(await sealKey(theirs, phone, made)); });
  // An account that counts down, or to nothing, changes nothing and is said.
  for (const generation of [1, 0, -1, 1.5, '3']) {
    const after = await followed(shows(account_, { generation }), kept);
    assert.deepEqual([generations(after), after.said, after.cannot], [[2], OLDER_LIST, false], String(generation));
  }
});

test('a device that is not on the closing list was removed, and one that follows a list that leaves it out too', async () => {
  const { account_, laptop, kept } = await three();
  await account_.remove(proofOf(key), laptop, key, next, [desk, laptop]);
  assert.deepEqual(await followed(account_, kept), { removed: true });
  // A list of its own generation that leaves it out, written by a device with Jake's key.
  const { account_: same, kept: had } = await three();
  same.roster = sealList(key, 4, [desk, laptop]);
  assert.deepEqual(await followed(same, had), { removed: true });
  // A new device may be shown a list from before it was let in: it takes nothing from that.
  const early = await followed(same, { keys: [key], approver: id(desk) });
  assert.deepEqual([generations(early), early.members, early.listed], [[2], undefined, false]);
  // The account shows an older list again to bring a removed device back: nothing is taken.
  same.roster = sealList(key, 2, [desk, phone]);
  const back = await followed(same, had);
  assert.deepEqual([back.said, back.members.length, back.seen.version], [OLDER_LIST, 3, 3]);
  // Jake was started over: nothing leads on from the key this device has. It keeps its keys.
  account_.startOver();
  const over = await followed(account_, kept);
  assert.deepEqual([generations(over), over.cannot], [[2], true]);
  const none = accountOf();
  assert.deepEqual((await followed(none, kept)).cannot, true);
});

test('a list that another device with the key spoiled is said, and the keys that were followed stay', async () => {
  const { account_, laptop, kept } = await three();
  await account_.remove(proofOf(key), laptop, key, next, [phone, laptop]);
  for (const [roster, said] of [[sealList(next, 1, [phone, { ...laptop, key: desk.key }]), OTHER_KEY], [sealList({ ...next, secret: '07'.repeat(32) }, 1, [phone, laptop]), NOT_OURS], [null, OLDER_LIST], [sealList(key, 9, [phone, laptop]), OLDER_LIST]]) {
    account_.roster = roster;
    const after = await followed(account_, kept);
    assert.deepEqual([generations(after), after.said, after.members.length, after.cannot], [[2, 3], said, 3, false], said);
  }
});
