// Jake's key on a phone or browser: its code, what it lists in the account, opening the key a
// device that has Jake sealed for it, following a newer key, and asking a computer something that
// whoever runs the account must not read. The same rules as crates/core/src/jake (join.rs,
// vault.rs, keyring.rs, roster.rs); fixtures/jake/*.json hold values both sides have to agree on.
import { createChannel } from './remote-crypto.mjs';

const encoder = new TextEncoder();
const LETTERS = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';
/** Seconds a code holds. The device that made it counts them itself. */
export const HOLDS = 600;
export const WRONG_ANSWER = 'Something answered that does not know your code. This device did not accept it.';
export const NOT_THE_COMPUTER = 'Something answered that does not have Jake\'s key. This device did not accept it.';
export const OLDER_LIST = 'Your account answered with an older list of Jake\'s devices than this device has seen. Nothing was changed here.';
export const NOT_OURS = 'The list of devices in your account was not written by one of your devices. This device keeps what it had.';

const hex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
const unhex = text => Uint8Array.from(text.match(/../g) ?? [], pair => Number.parseInt(pair, 16));
const letters = bytes => Array.from(bytes, byte => LETTERS[byte % 32]).join('');
const mac = async (key, text) => {
  const imported = await crypto.subtle.importKey('raw', key, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return new Uint8Array(await crypto.subtle.sign('HMAC', imported, encoder.encode(text)));
};
const digest = async text => new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(text)));
const zero = { name: 'AES-GCM', iv: new Uint8Array(12) };
// One sealed value, as `lock` and `unlock` in crates/core/src/jake/vault.rs: a key of its own from
// Jake's key, the place and a new salt, so it encrypts once and the nonce can be zero.
const cipher = async (secret, place, use) => crypto.subtle.importKey('raw', await mac(unhex(secret), place), 'AES-GCM', false, [use]);
const lock = async (secret, place, text, salt) => {
  const at = `${place}|${hex(salt)}`;
  const sealed = await crypto.subtle.encrypt({ ...zero, additionalData: encoder.encode(at) }, await cipher(secret, at, 'encrypt'), encoder.encode(text));
  return hex(salt) + hex(new Uint8Array(sealed));
};
const unlock = async (secret, place, sealed) => {
  if (typeof sealed !== 'string' || !/^([0-9a-f]{2}){32,}$/.test(sealed)) throw new Error('Not sealed');
  const at = `${place}|${sealed.slice(0, 32)}`;
  const opened = await crypto.subtle.decrypt({ ...zero, additionalData: encoder.encode(at) }, await cipher(secret, at, 'decrypt'), unhex(sealed.slice(32)));
  return new TextDecoder().decode(opened);
};
const count = it => Number.isSafeInteger(it) && it >= 1;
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

// Where one message between a phone and a computer is sealed: the question (`ask`) or the answer
// (`reply`), the numbers both made for this one time, and the generation of the key. Every part
// has a fixed shape, so none runs into the next.
const between = (side, key, account, numbers) => {
  const fits = [numbers?.computer, numbers?.phone].every(it => typeof it === 'string' && /^[0-9a-f]{32}$/.test(it));
  if (!fits || !count(key?.generation)) throw new Error(NOT_THE_COMPUTER);
  return `noyce-jake-${side}-v1|${account}|${numbers.computer}|${numbers.phone}|${key.generation}`;
};

/** Seals a question (`ask`) or an answer (`reply`) of one exchange with Jake's key. */
export async function sealFor(side, key, account, numbers, text, salt = crypto.getRandomValues(new Uint8Array(16))) {
  return lock(key.secret, between(side, key, account, numbers), text, salt);
}

/** Opens what the other side sealed for this exchange with the same key. Throws when it did not. */
export async function openFrom(side, key, account, numbers, sealed) {
  return unlock(key.secret, between(side, key, account, numbers), sealed);
}

/**
 * Asks a computer one thing over a connection that whoever runs the account may sit in. The
 * question and the answer are sealed with Jake's newest key for numbers both sides made for this
 * one time, so the middle reads neither, cannot ask in this device's place and cannot answer.
 * `send` passes a request on. Throws NOT_THE_COMPUTER when what answered did not have the key.
 */
export async function askSealed(send, key, account, inside) {
  const given = (await send({ op: 'challenge' }))?.nonce;
  const numbers = { computer: typeof given === 'string' ? given : '', phone: hex(crypto.getRandomValues(new Uint8Array(16))) };
  const sealed = await sealFor('ask', key, account, numbers, JSON.stringify(inside));
  const reply = await send({ op: 'sealed', ...numbers, generation: key.generation, sealed });
  try {
    return JSON.parse(await openFrom('reply', key, account, numbers, reply?.sealed));
  } catch {
    throw new Error(NOT_THE_COMPUTER);
  }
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
 * The sealed list of Jake's devices under `key`, the newest one this device has: the current list,
 * or the last one of that key after a device was removed. Null when the account shows none under
 * this key, or the one this device has seen. Throws OLDER_LIST for one from before that, and
 * NOT_OURS for one that Jake's key does not open or that is no list.
 */
export async function listUnder(cloud, account, key, seen) {
  const row = (await cloud.lists()).find(it => it && it.generation === key.generation);
  if (!row) return null;
  if (!count(row.version) || !count(row.format) || typeof row.sealed !== 'string') throw new Error(NOT_OURS);
  const now = { version: row.version, generation: row.generation, digest: hex(new Uint8Array(await crypto.subtle.digest('SHA-256', unhex(row.sealed)))) };
  if (seen) {
    if (now.version < seen.version || now.generation < seen.generation || (now.version === seen.version && now.digest !== seen.digest)) throw new Error(OLDER_LIST);
    if (now.version === seen.version) return null;
  }
  try {
    const name = hex(await mac(unhex(key.names), 'noyce-jake-name-v1|devices'));
    const list = JSON.parse(await unlock(key.secret, `noyce-jake-item-v1|${account}|${row.generation}|${row.format}|${name}|${row.version}|0`, row.sealed));
    const devices = list.devices.map(({ id, key: its }) => ({ id, key: its }));
    const fine = row.format === 1 && devices.length <= 32 && devices.every(it => /^[0-9a-f]{32}$/.test(it.id) && /^[0-9a-f]{64}$/.test(it.key))
      && new Set(devices.map(it => it.id)).size === devices.length;
    if (fine) return { devices, seen: now };
  } catch { /* said below */ }
  throw new Error(NOT_OURS);
}

/**
 * Follows Jake's key from the newest one this device has. The sealed list under that key says
 * which devices the next one may come from, as round() in crates/daemon/src/jake/devices.rs does
 * for a computer. `kept` is what this device remembers: its keys (oldest first), the device that
 * let it in, the devices of the last list it took and what it saw of that list. Answers the same,
 * further along, or `{ removed: true }` when a device with Jake's key took this one off the list.
 */
export async function follow(cloud, account, me, local, kept) {
  let { keys, members, seen } = kept;
  for (let step = 0; step < 8; step++) {
    const newest = keys.at(-1);
    const list = await listUnder(cloud, account, newest, seen);
    if (list) {
      const named = list.devices.some(it => it.id === me.id && it.key === me.key);
      // Only a device that took a list before believes one that leaves it out. A new one may be
      // shown a list from before it was let in, and takes nothing from that.
      if (!named && seen) return { removed: true };
      if (named) ({ devices: members, seen } = list);
    }
    // Until it has a list, the device that let it in is the only one it knows.
    const from = (seen ? members : [kept.approver]).filter(it => it && it.id !== me.id);
    const later = (await cloud.keys(me.id)).filter(row => row.generation > newest.generation).sort((a, b) => a.generation - b.generation);
    let next = null;
    for (const row of later) {
      const sender = from.find(it => it.id === row.sender);
      // What does not open was not sealed for this device by one it trusts.
      next = sender ? await openKey(local, me.id, account, sender, row).catch(() => null) : null;
      if (next) break;
    }
    if (!next) break;
    keys = [...keys, next];
  }
  return { keys, members, seen };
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
