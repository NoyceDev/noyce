// Jake's key on a phone or browser: its code, what it lists in the account, and opening the key a
// device that has Jake sealed for it. The same rules as crates/core/src/jake (join.rs, vault.rs,
// keyring.rs); fixtures/jake/*.json hold values both sides have to agree on.
import { createChannel } from './remote-crypto.mjs';

const encoder = new TextEncoder();
const LETTERS = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';
/** Seconds a code holds. The device that made it counts them itself. */
export const HOLDS = 600;
export const WRONG_ANSWER = 'Something answered that does not know your code. This device did not accept it.';

const hex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
const unhex = text => Uint8Array.from(text.match(/../g) ?? [], pair => Number.parseInt(pair, 16));
const letters = bytes => Array.from(bytes, byte => LETTERS[byte % 32]).join('');
const mac = async (key, text) => {
  const imported = await crypto.subtle.importKey('raw', key, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return new Uint8Array(await crypto.subtle.sign('HMAC', imported, encoder.encode(text)));
};
const digest = async text => new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(text)));
const check = async random => letters((await digest(`noyce-jake-join-check-v1|${random}`)).subarray(0, 4));
// Compares all of both, so how long it takes says nothing about where they differ.
const same = (a, b) => {
  let differ = a.length ^ b.length;
  for (let at = 0; at < a.length; at++) differ |= a.charCodeAt(at) ^ b.charCodeAt(at % (b.length || 1));
  return differ === 0;
};

/** A new code as it is shown: 16 random characters and 4 that say whether it was typed right. */
export async function newCode(bytes = crypto.getRandomValues(new Uint8Array(16))) {
  const random = letters(bytes);
  return (random + await check(random)).match(/.{5}/g).join('-');
}

/** The random characters of a code as typed or scanned, or null when it has a typing mistake. */
export async function readCode(typed) {
  const all = Array.from(String(typed).toUpperCase()).filter(it => /[0-9A-Z]/.test(it))
    .map(it => (it === 'O' ? '0' : it === 'I' || it === 'L' ? '1' : it)).join('');
  const random = all.slice(0, 16);
  const known = all.length === 20 && Array.from(random).every(it => LETTERS.includes(it));
  return known && all.slice(16) === await check(random) ? random : null;
}

const code = async shown => {
  const random = await readCode(shown);
  if (!random) throw new Error('This code has a typing mistake.');
  return encoder.encode(random);
};

/** What a waiting device lists next to its id and key. It says nothing about the code. */
export async function tag(shown, account, device) {
  return hex(await mac(await code(shown), `noyce-jake-join-v1|${account}|${device.id}|${device.key}`));
}

/** What the device that let it in leaves for it: only one that had the code can make this. */
export async function answer(shown, account, device, approver, generation) {
  return hex(await mac(await code(shown), `noyce-jake-answer-v1|${account}|${device.id}|${device.key}|${approver.id}|${approver.key}|${generation}`));
}

/** Jake's key of one generation, sealed by `sender` for this device. Throws when it is not. */
export async function openKey(local, me, account, sender, { generation, sealed }) {
  if (!Number.isSafeInteger(generation) || generation < 1 || !/^([0-9a-f]{2}){33,}$/.test(sealed)) throw new Error('Invalid key');
  const salt = sealed.slice(0, 32);
  const room = `noyce-jake-key-v1|${hex(await digest(`${account}|${generation}|${sender.id}|${me}|${salt}`))}`;
  const channel = await createChannel(local, sender.key, room, 'phone');
  const text = await channel.open({ sequence_num: 1, nonce: '000000000000000000000001', ciphertext: sealed.slice(32) });
  if (!/^[0-9a-f]{64}$/.test(text?.secret) || !/^[0-9a-f]{64}$/.test(text?.names)) throw new Error('Invalid key');
  return { generation, secret: text.secret, names: text.names };
}

/** Proves for one request that this device has Jake's newest key, with a number the computer gave out. */
export async function prove(key, account, nonce, what) {
  const proving = await mac(unhex(key.secret), `noyce-jake-proof-v1|${account}|${key.generation}`);
  return { nonce, generation: key.generation, mac: hex(await mac(proving, `${nonce}|${what}`)) };
}

/** Lists this device as waiting with `shown`, its code. `cloud` is the person's account. */
export async function ask(cloud, account, me, shown) {
  await cloud.unlist(me.id);
  await cloud.list({ ...me, tag: await tag(shown, account, me) });
}

/** Every key `approver` sealed for this device, oldest first. Throws when one is not what it says. */
export async function keysFrom(cloud, account, me, local, approver) {
  const keys = [];
  for (const row of await cloud.keys(me)) {
    if (row.sender === approver.id) keys.push(await openKey(local, me, account, approver, row));
  }
  return keys.sort((a, b) => a.generation - b.generation);
}

/**
 * Looks whether a device that has the code let this one in. Null while nothing answered; the
 * keys and who sealed them when the answer was made with the code; throws WRONG_ANSWER otherwise.
 * `local` is this device's key pair.
 */
export async function answered(cloud, account, me, local, shown) {
  const mine = await cloud.device(me.id);
  // Another key under this device's id is not this device, whatever answer it carries.
  if (!mine || mine.key !== me.key || !mine.answer || !mine.answered_by) return null;
  const from = await cloud.device(mine.answered_by);
  const generation = Number(mine.answered_generation);
  const approver = { id: mine.answered_by, key: from?.key ?? '' };
  if (!from || !same(mine.answer, await answer(shown, account, me, approver, generation))) throw new Error(WRONG_ANSWER);
  const keys = await keysFrom(cloud, account, me.id, local, approver).catch(() => { throw new Error(WRONG_ANSWER); });
  // The answer names the generation it was let in with: without that key there is nothing yet.
  return keys.some(it => it.generation === generation) ? { approver, keys } : null;
}
