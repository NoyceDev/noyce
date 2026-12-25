// What the tests of Jake's devices share: the checked-in values, and the sealing a computer does,
// written here from the description with node:crypto only. It is not the Rust code and not the
// browser code, so it checks both.
import { createCipheriv, createDecipheriv, createHash, createHmac, randomBytes } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createChannel, generateKeyPair } from '../lib/remote-crypto.mjs';

export const fixture = name => JSON.parse(readFileSync(new URL(`../../fixtures/jake/${name}.json`, import.meta.url), 'utf8'));
export const vault = fixture('vault-v1');
export const join = fixture('join-v1');
export const account = vault.account;
export const bytes = text => Uint8Array.from(text.match(/../g), pair => Number.parseInt(pair, 16));
/** Jake's key of the checked-in values, as a phone keeps it. */
export const key = { generation: vault.key.generation, secret: vault.key.secret, names: vault.key.names };
const sha = data => createHash('sha256').update(data).digest('hex');
/** The id of the device with this public key, as the account checks it. */
export const idOf = public_ => sha(`noyce-jake-device-v1|${public_}`).slice(0, 32);
/** The two devices of the checked-in values, under the ids those were sealed with: a computer that has Jake, and the phone. */
export const [oldDesk, oldPhone] = vault.devices.map(it => ({ id: it.id, key: it.public, local: { privateKey: bytes(it.private), publicHex: it.public } }));
/** The same two as Jake's devices: each under the id that is made from its key, with a kind and a name. */
export const [desk, phone] = [{ ...oldDesk, id: idOf(oldDesk.key), kind: 'computer', name: 'Desk' }, { ...oldPhone, id: idOf(oldPhone.key), kind: 'phone', name: 'Phone' }];
export const id = ({ id: its, key: public_ }) => ({ id: its, key: public_ });
/** A device as a list names it. */
export const member = ({ id: its, key: public_, kind, name }) => ({ id: its, key: public_, kind, name });
/** One more device of the person's, or of somebody else's. */
export async function another(name, kind = 'computer') {
  const local = await generateKeyPair();
  return { id: idOf(local.publicHex), key: local.publicHex, kind, name, local };
}

const hmac = (secret, text) => createHmac('sha256', Buffer.from(secret, 'hex')).update(text).digest();
/** What a device with Jake's key `with_` shows the account before it writes, and what the account keeps of it. */
export const proofOf = with_ => hmac(with_.secret, `noyce-jake-proof-v1|${account}|${with_.generation}`).toString('hex');
const kept = proof => sha(Buffer.from(proof, 'hex'));
/** Seals `text` for `place` with a key of Jake's: a salt, then the sealed bytes, in hex. */
export function seal(secret, place, text, salt = randomBytes(16).toString('hex')) {
  const at = `${place}|${salt}`;
  const cipher = createCipheriv('aes-256-gcm', hmac(secret, at), Buffer.alloc(12));
  cipher.setAAD(Buffer.from(at));
  return salt + Buffer.concat([cipher.update(text, 'utf8'), cipher.final(), cipher.getAuthTag()]).toString('hex');
}
/** Opens what `seal` made. Throws when it was sealed with another key or for another place. */
export function open(secret, place, sealed) {
  const at = `${place}|${sealed.slice(0, 32)}`;
  const data = Buffer.from(sealed.slice(32), 'hex');
  const cipher = createDecipheriv('aes-256-gcm', hmac(secret, at), Buffer.alloc(12));
  cipher.setAAD(Buffer.from(at));
  cipher.setAuthTag(data.subarray(data.length - 16));
  return Buffer.concat([cipher.update(data.subarray(0, data.length - 16)), cipher.final()]).toString('utf8');
}

/**
 * The list of devices as the account holds it, sealed with `with_`, Jake's key of one generation.
 * `of` is `devices` for the list and `devices-closed` for the closing list of that generation,
 * which has one version.
 */
export function sealList(with_, version, devices, of = 'devices') {
  const name = hmac(with_.names, `noyce-jake-name-v1|${of}`).toString('hex');
  const content = JSON.stringify({ devices: devices.map(it => ({ id: it.id, kind: it.kind ?? 'computer', name: it.name ?? 'A device', key: it.key })), floor: 1, recovery: [], saved: false });
  return { version, generation: with_.generation, format: 1, sealed: seal(with_.secret, `noyce-jake-item-v1|${account}|${with_.generation}|1|${name}|${version}|0`, content) };
}
/** The closing list of the generation of `with_`: who stayed when that key ended. */
export const sealClosed = (with_, devices) => sealList(with_, 1, devices, 'devices-closed');

/** Jake's key `sealed_`, sealed by the device `from` for the device `to`, as a row of the account. */
export async function sealKey(from, to, sealed_) {
  const salt = randomBytes(16).toString('hex');
  const room = `noyce-jake-key-v1|${createHash('sha256').update(`${account}|${sealed_.generation}|${from.id}|${to.id}|${salt}`).digest('hex')}`;
  const frame = await (await createChannel(from.local, to.key, room, 'desktop')).seal({ secret: sealed_.secret, names: sealed_.names });
  return { recipient: to.id, sender: from.id, generation: sealed_.generation, sealed: salt + frame.ciphertext };
}

/** What `from` knows of the devices in `known`, sealed for the device `to` alone, as the account holds it. */
export async function sealNote(from, to, known) {
  const salt = randomBytes(16).toString('hex');
  const room = `noyce-jake-note-v1|${sha(`${account}|${from.id}|${to.id}|${salt}`)}`;
  return salt + (await (await createChannel(from.local, to.key, room, 'desktop')).seal(known)).ciphertext;
}

/**
 * The account as the migrations keep it (supabase/migrations/20261225210000_jake_devices.sql), as
 * far as a phone reads it and a device writes it. Anybody signed in may list a device that waits
 * and start over. Everything else asks for the proof of the current key. A test can also write
 * into it what a server that lies would show: `rows`, `sealed`, `generation`, `roster`, `ended`.
 */
export function accountOf() {
  const it = { rows: new Map(), sealed: [], generation: 0, proof: null, roster: null, ended: new Map() };
  const proven = proof => { if (!it.proof || typeof proof !== 'string' || kept(proof) !== it.proof) throw new Error('not_proven'); };
  const put = keys => { for (const row of keys) { if (!it.rows.has(row.recipient)) throw new Error('unknown_device'); it.sealed.push({ ...row }); } };
  return Object.assign(it, {
    // What a phone or browser asks.
    list: async row => {
      if (row.id !== idOf(row.key)) throw new Error('not_its_key');
      if (it.rows.has(row.id)) throw new Error('23505');
      it.rows.set(row.id, { id: row.id, key: row.key, kind: row.kind, name: row.name, tag: row.tag ?? null });
    },
    device: async its => (it.rows.has(its) ? { ...it.rows.get(its) } : null),
    keys: async to => it.sealed.filter(row => row.recipient === to).map(row => ({ ...row })),
    account: async () => (it.generation || it.roster ? { generation: it.generation, list: it.roster && { ...it.roster } } : null),
    closed: async generation => (it.ended.has(generation) ? { ...it.ended.get(generation) } : null),
    /** noyce_jake_first: the first key of an account that has none, sealed by `by` for itself. */
    async first(by, with_) {
      if (it.proof || it.sealed.length) throw new Error('already_set_up');
      it.rows.set(by.id, { ...member(by), tag: null });
      Object.assign(it, { generation: with_.generation, proof: kept(proofOf(with_)), roster: sealList(with_, 1, [by]) });
      put([await sealKey(by, by, with_)]);
    },
    /** noyce_jake_seal: `by` lets `new_` in, with every key in `keys`, the next list and what it hands over. */
    async letIn(proof, by, new_, keys, devices, more = {}) {
      proven(proof);
      const next = sealList(keys.at(-1), (it.roster?.version ?? 0) + 1, devices);
      const row = it.rows.get(new_.id);
      if (!row) throw new Error('unknown_device');
      put(await Promise.all(keys.map(one => sealKey(by, new_, one))));
      it.roster = next;
      Object.assign(row, { answer: more.answer ?? null, answered_by: by.id, answered_generation: keys.at(-1).generation, memory: more.memory ?? null });
    },
    /**
     * noyce_jake_remove: `by`, which has the key `old`, starts the key `next` for `stay`. Every
     * other row goes, and the closing list of the key that ends is written, once. It names
     * `closing`: those who stay, and a device that leaves by itself, which sealed the next key.
     */
    async remove(proof, by, old, next, stay, closing = stay) {
      proven(proof);
      if (next.generation !== it.generation + 1) throw new Error('old_generation');
      if (it.ended.has(it.generation)) throw new Error('23505');
      const rows = await Promise.all(stay.map(to => sealKey(by, to, next)));
      for (const its of [...it.rows.keys()]) {
        if (stay.some(one => one.id === its)) continue;
        it.rows.delete(its);
        it.sealed = it.sealed.filter(row => row.recipient !== its);
      }
      put(rows);
      it.ended.set(it.generation, sealClosed(old, closing));
      Object.assign(it, { generation: next.generation, proof: kept(proofOf(next)), roster: sealList(next, 1, stay) });
    },
    /** noyce_jake_start_over: anybody signed in may. Nothing of Jake's stays in the account. */
    startOver() {
      it.rows.clear();
      it.ended.clear();
      Object.assign(it, { sealed: [], generation: it.generation + 1, proof: null, roster: null });
    },
  });
}

/** Whether a code is in what passed, however it is grouped. */
export const reads = (passed, code) => passed.some(it => it.replaceAll('-', '').includes(code.replaceAll('-', '')));
