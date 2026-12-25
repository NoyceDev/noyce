import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { answer, answered, ask, keysFrom, newCode, openKey, prove, readCode, tag, WRONG_ANSWER } from '../lib/jake-device.mjs';

// The values the Rust side makes and checks too (crates/core/src/jake): one written description,
// two programs, the same bytes.
const fixture = name => JSON.parse(readFileSync(new URL(`../../fixtures/jake/${name}.json`, import.meta.url), 'utf8'));
const vault = fixture('vault-v1');
const join = fixture('join-v1');
const bytes = text => Uint8Array.from(text.match(/../g), pair => Number.parseInt(pair, 16));
const [old, fresh] = vault.devices.map(it => ({ id: it.id, key: it.public }));
const local = { privateKey: bytes(vault.devices[1].private), publicHex: fresh.key };
const account = vault.account;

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

test('the tag, the answer and the proof are the ones the computer makes', async () => {
  assert.equal(await tag(join.code, account, fresh), join.tag);
  assert.equal(await answer(join.code, account, fresh, old, join.generation), join.answer);
  const key = { generation: vault.key.generation, secret: vault.key.secret, names: vault.key.names };
  assert.deepEqual(await prove(key, account, join.proof.nonce, join.proof.what), { nonce: join.proof.nonce, generation: 2, mac: join.proof.proof });
  await assert.rejects(tag('BGNTZ-49EKR-X27CH-P9XA2', account, fresh), /typing mistake/);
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
  return {
    rows, sealed,
    list: async row => { rows.set(row.id, { ...row }); },
    unlist: async id => { rows.delete(id); },
    device: async id => (rows.has(id) ? { ...rows.get(id) } : null),
    keys: async id => sealed.filter(it => it.recipient === id),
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
