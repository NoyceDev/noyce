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
export const OLDER_LIST = 'Your account answered with an older state of Jake\'s devices than this device has seen. Nothing was changed here.';
export const NOT_OURS = 'The list of devices in your account was not written by one of your devices. This device keeps what it had.';
export const OTHER_KEY = 'The list of devices in your account names a device under a key that is not its own. This device did not take that list.';

export const hex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
export const unhex = text => Uint8Array.from(text.match(/../g) ?? [], pair => Number.parseInt(pair, 16));
const letters = bytes => Array.from(bytes, byte => LETTERS[byte % 32]).join('');
export const mac = async (key, text) => {
  const imported = await crypto.subtle.importKey('raw', key, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return new Uint8Array(await crypto.subtle.sign('HMAC', imported, encoder.encode(text)));
};
const digest = async text => new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(text)));
const zero = { name: 'AES-GCM', iv: new Uint8Array(12) };
// One sealed value, as `lock` and `unlock` in crates/core/src/jake/vault.rs: a key of its own from
// Jake's key, the place and a new salt, so it encrypts once and the nonce can be zero.
const cipher = async (secret, place, use) => crypto.subtle.importKey('raw', await mac(unhex(secret), place), 'AES-GCM', false, [use]);
export const lock = async (secret, place, text, salt) => {
  const at = `${place}|${hex(salt)}`;
  const sealed = await crypto.subtle.encrypt({ ...zero, additionalData: encoder.encode(at) }, await cipher(secret, at, 'encrypt'), encoder.encode(text));
  return hex(salt) + hex(new Uint8Array(sealed));
};
export const unlock = async (secret, place, sealed) => {
  if (typeof sealed !== 'string' || !/^([0-9a-f]{2}){32,}$/.test(sealed)) throw new Error('Not sealed');
  const at = `${place}|${sealed.slice(0, 32)}`;
  const opened = await crypto.subtle.decrypt({ ...zero, additionalData: encoder.encode(at) }, await cipher(secret, at, 'decrypt'), unhex(sealed.slice(32)));
  return new TextDecoder().decode(opened);
};
export const count = it => Number.isSafeInteger(it) && it >= 1;
const seconds = () => Math.floor(Date.now() / 1000);
const check = async random => letters((await digest(`noyce-jake-join-check-v1|${random}`)).subarray(0, 4));
// Compares all of both, so how long it takes says nothing about where they differ.
const same = (a, b) => {
  let differ = a.length ^ b.length;
  for (let at = 0; at < a.length; at++) differ |= a.charCodeAt(at) ^ b.charCodeAt(at % (b.length || 1));
  return differ === 0;
};

/** The id of the device with this public key. It is made from the key, so no other key can stand under it. */
export async function deviceId(key) {
  return hex(await digest(`noyce-jake-device-v1|${key}`)).slice(0, 32);
}

// One device as a list or a note names it: a name, a kind, a key and the id made from that key.
// As Member::trusted in crates/core/src/jake/roster.rs.
const member = async it => {
  const length = typeof it?.name === 'string' ? Array.from(it.name).length : 0;
  const named = length >= 1 && length <= 80 && !/\p{Cc}/u.test(it.name) && ['computer', 'phone', 'browser'].includes(it.kind);
  if (!named || typeof it.key !== 'string' || !/^[0-9a-f]{64}$/.test(it.key)) throw new Error(NOT_OURS);
  if (it.id !== await deviceId(it.key)) throw new Error(OTHER_KEY);
  return { id: it.id, key: it.key, kind: it.kind, name: it.name };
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

/**
 * What `sender` sealed for this device alone, as seal_note in crates/core/src/jake/vault.rs: what
 * it knows of the other devices. Throws when that device did not seal exactly this for this one.
 */
export async function openNote(local, me, account, sender, sealed) {
  if (typeof sealed !== 'string' || !/^([0-9a-f]{2}){33,}$/.test(sealed)) throw new Error('Invalid note');
  const salt = sealed.slice(0, 32);
  const room = `noyce-jake-note-v1|${hex(await digest(`${account}|${sender.id}|${me}|${salt}`))}`;
  const channel = await createChannel(local, sender.key, room, 'phone');
  return channel.open({ sequence_num: 1, nonce: '000000000000000000000001', ciphertext: sealed.slice(32) });
}

/**
 * Lists this device as waiting with `shown`, its code. `cloud` is the person's account. Throws
 * when the account did not take it: a code is shown only for a device that is listed.
 */
export async function ask(cloud, account, me, shown) {
  await cloud.list({ ...me, tag: await tag(shown, account, me) });
}

/**
 * Takes a list this device opened, as Memory::take in roster.rs. A device it sees for the first
 * time is remembered as the list names it. The others keep the name and kind this device knows
 * them by, and what the list calls them now is noted next to that. `known` is what this device
 * remembers, by id; a list never replaces it.
 */
export function take(known, devices, now = seconds()) {
  const next = { ...known };
  const members = devices.map(it => {
    const had = next[it.id];
    const first = { key: had?.key ?? it.key, kind: had?.kind ?? it.kind, name: had?.name ?? it.name, first_seen: had?.first_seen ?? now };
    const other = first.name !== it.name || first.kind !== it.kind;
    const noted = had?.renamed?.name === it.name && had.renamed.kind === it.kind;
    next[it.id] = other ? { ...first, renamed: noted ? had.renamed : { name: it.name, kind: it.kind, since: now } } : first;
    return { ...it, name: first.name, kind: first.kind };
  });
  return { members, known: next };
}

/**
 * What the device that let this one in knows of the others, added to what this device knows
 * itself, which stays. Throws when it is not what Memory::handed in roster.rs writes.
 */
export async function inherit(known, handed) {
  const all = handed && typeof handed === 'object' && !Array.isArray(handed) ? Object.entries(handed) : null;
  if (!all || all.length > 32) throw new Error(NOT_OURS);
  const next = {};
  for (const [id, it] of all) {
    const { key, kind, name } = await member({ ...it, id });
    if (!Number.isSafeInteger(it.first_seen)) throw new Error(NOT_OURS);
    next[id] = { key, kind, name, first_seen: it.first_seen };
  }
  return { ...next, ...known };
}

/**
 * The devices that stay when one is removed, for the person to confirm. `confirm` is what the
 * computer that makes the next key answered: which devices it would seal that key for. Each is
 * shown as this device itself knows it, never as a list names it. First the ones the removed
 * device could have added: those this device does not know from before it. Seen at the same
 * moment counts as that, and so does every device when this one cannot tell. As Memory::staying
 * in roster.rs. `me` is this device, which is never in doubt.
 */
export async function staying(known, confirm, me) {
  const from = known[confirm?.device?.id]?.first_seen;
  const all = [];
  for (const it of Array.isArray(confirm?.staying) ? confirm.staying : []) {
    const listed = await member(it);
    const had = known[listed.id];
    const before = had !== undefined && from !== undefined && had.first_seen < from;
    all.push({
      id: listed.id, key: listed.key, kind: had?.kind ?? listed.kind, name: had?.name ?? listed.name,
      first_seen: had?.first_seen ?? null, since: listed.id !== me && !before, renamed: had?.renamed ?? null,
    });
  }
  const order = (a, b) => Number(b.since) - Number(a.since) || (b.first_seen ?? -1) - (a.first_seen ?? -1) || (a.id < b.id ? -1 : 1);
  return all.sort(order);
}

/** Every key `approver` sealed for this device, oldest first. Throws when one is not what it says. */
export async function keysFrom(cloud, account, me, local, approver) {
  const keys = [];
  for (const row of await cloud.keys(me)) {
    if (row.sender === approver.id) keys.push(await openKey(local, me, account, approver, row));
  }
  return keys.sort((a, b) => a.generation - b.generation);
}

// A list of devices that Jake's key seals as the item `of`: the list itself (`devices`) or the
// closing list of the key's generation (`devices-closed`). Throws NOT_OURS when the key does not
// open it or it is no list, and OTHER_KEY when it names a device under an id that is not its key's.
const openList = async (key, account, of, row, version) => {
  let list = null;
  try {
    const name = hex(await mac(unhex(key.names), `noyce-jake-name-v1|${of}`));
    list = JSON.parse(await unlock(key.secret, `noyce-jake-item-v1|${account}|${key.generation}|${row.format}|${name}|${version}|0`, row.sealed));
  } catch { /* said below */ }
  if (row.format !== 1 || !Array.isArray(list?.devices) || list.devices.length > 32 || !count(list.floor)) throw new Error(NOT_OURS);
  const devices = [];
  for (const it of list.devices) devices.push(await member(it));
  if (new Set(devices.map(it => it.id)).size !== devices.length) throw new Error(NOT_OURS);
  return { devices, floor: list.floor };
};

/**
 * The sealed list of Jake's devices under `key`, the newest one this device has. `row` is the list
 * as the account holds it. Null when it is the one this device has seen. Throws OLDER_LIST for
 * none, one under another key or one from before the one it has seen; NOT_OURS for one that
 * Jake's key does not open or that is no list; OTHER_KEY for one that names a device under an id
 * that is not made from its key.
 */
export async function listUnder(account, key, row, seen) {
  if (!row || row.generation !== key.generation) throw new Error(OLDER_LIST);
  if (!count(row.version) || !count(row.format) || typeof row.sealed !== 'string') throw new Error(NOT_OURS);
  const now = { version: row.version, generation: row.generation, digest: hex(new Uint8Array(await crypto.subtle.digest('SHA-256', unhex(row.sealed)))) };
  if (seen && seen.generation === now.generation) {
    if (now.version < seen.version || (now.version === seen.version && now.digest !== seen.digest)) throw new Error(OLDER_LIST);
    if (now.version === seen.version) return null;
  }
  return { ...await openList(key, account, 'devices', row, row.version), seen: now };
}

const DAY = 86_400;
/**
 * As `end_older` in crates/daemon/src/jake/devices.rs: 30 days after this device took its newest
 * key it reads nothing older, whatever the account says or holds back. Counted from look to look,
 * so a clock that is set back takes nothing away, and a long time off leaves a day.
 */
function endOlder(floor, had, newest, now) {
  if (floor >= newest) return { floor, had };
  if (had?.generation !== newest) return { floor, had: { generation: newest, seconds: 0, at: now } };
  const passed = now - had.at;
  if (passed < 0 || passed >= 3600) had = { ...had, seconds: had.seconds + Math.min(Math.max(passed, 0), 29 * DAY), at: now };
  return { floor: had.seconds >= 30 * DAY ? newest : floor, had };
}

/**
 * Follows Jake's key from the newest one this device has, as round() and link() in
 * crates/daemon/src/jake/devices.rs do for a computer. One generation at a time and never past
 * one: the closing list of the key it has, which the removal that started the next key wrote, has
 * to name this device, and the next key is taken only from a device on that list. Who sent a key
 * is what opening it proves. What this device remembers of the others is never used for that.
 *
 * `kept` is what this device remembers: its keys (oldest first), the devices of the last list it
 * took, what it saw of that list, what it knows of the others (`known`), whether a list ever
 * named it (`listed`), the oldest generation it still reads (`floor`), and how long it has had its
 * newest key (`had`). Answers the same, further along: with `cannot` when a link is missing (it
 * keeps its keys and looks again next time), with `said` when the account answered something this
 * device did not take, or `{ removed: true }` when a device with Jake's key took this one off.
 */
export async function follow(cloud, account, me, local, kept, now = seconds()) {
  let { keys, members, seen, known = {}, listed = false, floor = 1 } = kept;
  const here = more => ({ keys, members, seen, known, listed, ...endOlder(floor, kept.had, keys.at(-1).generation, now), cannot: false, said: null, ...more });
  const holder = await cloud.account();
  if (!holder) return here({ cannot: true });
  if (!count(holder.generation) || holder.generation < keys.at(-1).generation) return here({ said: OLDER_LIST });
  while (keys.at(-1).generation < holder.generation) {
    const newest = keys.at(-1);
    const closed = await cloud.closed(newest.generation);
    // No closing list, or one that this key does not open or that is no list: a link is missing.
    const last = closed && typeof closed.sealed === 'string' ? await openList(newest, account, 'devices-closed', closed, 1).catch(() => null) : null;
    if (!last) return here({ cannot: true });
    if (!last.devices.some(it => it.id === me.id && it.key === me.key)) return { removed: true };
    let next = null;
    // The generation after this one and no other: none is ever skipped.
    for (const row of (await cloud.keys(me.id)).filter(it => it.generation === newest.generation + 1)) {
      const sender = last.devices.find(it => it.id === row.sender);
      // What does not open was not sealed for this device by a device on the closing list.
      next = sender ? await openKey(local, me.id, account, sender, row).catch(() => null) : null;
      if (next) break;
    }
    if (!next) return here({ cannot: true });
    keys = [...keys, next];
    // The list of the new generation starts at its first version.
    seen = undefined;
  }
  let list = null;
  try {
    list = await listUnder(account, keys.at(-1), holder.list, seen);
  } catch (error) {
    // The keys it followed stay. The list is not taken, and why is said.
    return here({ said: error instanceof Error ? error.message : NOT_OURS });
  }
  if (list) {
    const named = list.devices.some(it => it.id === me.id && it.key === me.key);
    // Only a device that a list named before believes one that leaves it out. A new one may be
    // shown a list from before it was let in, and takes nothing from that.
    if (!named && listed) return { removed: true };
    if (named) {
      ({ members, known } = take(known, list.devices, now));
      seen = list.seen;
      listed = true;
      // Only goes up, as Keyring::raise_floor: nothing sealed with an older key is taken any more.
      floor = Math.max(floor, Math.min(list.floor, keys.at(-1).generation));
    }
  }
  return here();
}

/**
 * Looks whether a device that has the code let this one in. Null while nothing answered. When the
 * answer was made with the code: who sealed the keys, the keys, and what that device knows of the
 * others (`known`), which it sealed for this device alone; `alone_since` says since when this
 * device knows the others only by itself, when that did not arrive. Throws WRONG_ANSWER otherwise.
 * `me` is this device as it listed itself and `local` its key pair.
 */
export async function answered(cloud, account, me, local, shown, now = seconds()) {
  const mine = await cloud.device(me.id);
  if (!mine) {
    // A removal clears away every row that only waits. The code still holds, so this device
    // lists itself again with the same key and tag.
    await ask(cloud, account, me, shown);
    return null;
  }
  // Another key under this device's id is not this device, whatever answer it carries.
  if (mine.key !== me.key || !mine.answer || !mine.answered_by) return null;
  const from = await cloud.device(mine.answered_by);
  const generation = Number(mine.answered_generation);
  const approver = { id: mine.answered_by, key: from?.key ?? '' };
  const real = from && approver.id !== me.id && approver.id === await deviceId(approver.key)
    && same(mine.answer, await answer(shown, account, me, approver, generation));
  if (!real) throw new Error(WRONG_ANSWER);
  const keys = await keysFrom(cloud, account, me.id, local, approver).catch(() => { throw new Error(WRONG_ANSWER); });
  // The answer names the generation it was let in with: without that key there is nothing yet.
  if (!keys.some(it => it.generation === generation)) return null;
  // From that device to this one, so neither a list nor the account could put a name or a date in.
  const known = await openNote(local, me.id, account, approver, mine.memory).then(handed => inherit({}, handed)).catch(() => null);
  return { approver, keys, known: known ?? {}, alone_since: known ? null : now };
}
