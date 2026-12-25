// What the tests of Jake's devices share: the checked-in values, and the sealing a computer does,
// written here from the description with node:crypto only. It is not the Rust code and not the
// browser code, so it checks both.
import { createCipheriv, createDecipheriv, createHash, createHmac, randomBytes } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createChannel } from '../lib/remote-crypto.mjs';

export const fixture = name => JSON.parse(readFileSync(new URL(`../../fixtures/jake/${name}.json`, import.meta.url), 'utf8'));
export const vault = fixture('vault-v1');
export const join = fixture('join-v1');
export const account = vault.account;
export const bytes = text => Uint8Array.from(text.match(/../g), pair => Number.parseInt(pair, 16));
/** Jake's key of the checked-in values, as a phone keeps it. */
export const key = { generation: vault.key.generation, secret: vault.key.secret, names: vault.key.names };
/** The two devices: a computer that has Jake, and the phone. */
export const [desk, phone] = vault.devices.map(it => ({ id: it.id, key: it.public, local: { privateKey: bytes(it.private), publicHex: it.public } }));
export const id = ({ id: its, key: public_ }) => ({ id: its, key: public_ });

const hmac = (secret, text) => createHmac('sha256', Buffer.from(secret, 'hex')).update(text).digest();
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

/** The list of devices as the account holds it, sealed with `with_`, Jake's key of one generation. */
export function sealList(with_, version, devices) {
  const name = hmac(with_.names, 'noyce-jake-name-v1|devices').toString('hex');
  const content = JSON.stringify({ devices: devices.map(it => ({ id: it.id, kind: 'computer', name: 'A device', key: it.key })), floor: 1, recovery: [] });
  return { version, generation: with_.generation, format: 1, sealed: seal(with_.secret, `noyce-jake-item-v1|${account}|${with_.generation}|1|${name}|${version}|0`, content) };
}

/** Jake's key `sealed_`, sealed by the device `from` for the device `to`, as a row of the account. */
export async function sealKey(from, to, sealed_) {
  const salt = randomBytes(16).toString('hex');
  const room = `noyce-jake-key-v1|${createHash('sha256').update(`${account}|${sealed_.generation}|${from.id}|${to.id}|${salt}`).digest('hex')}`;
  const frame = await (await createChannel(from.local, to.key, room, 'desktop')).seal({ secret: sealed_.secret, names: sealed_.names });
  return { recipient: to.id, sender: from.id, generation: sealed_.generation, sealed: salt + frame.ciphertext };
}

/** Whether a code is in what passed, however it is grouped. */
export const reads = (passed, code) => passed.some(it => it.replaceAll('-', '').includes(code.replaceAll('-', '')));
