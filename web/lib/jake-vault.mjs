// What the account keeps of Jake, opened on a phone or browser that has his key, and what is
// written to him while no computer can be reached, sealed for the one that runs him. The same rules
// as crates/core/src/jake/vault.rs and keyring.rs: fixtures/jake/vault-v1.json holds values both
// sides have to agree on. A phone never runs him, so it seals messages and no items.
import { count, hex, lock, mac, unhex, unlock } from './jake-device.mjs';

const encoder = new TextEncoder();
/** The newest way of writing an item or a message that this device knows. */
export const FORMAT = 1;
/** Largest message that waits for him, in bytes. */
export const MAX_MESSAGE = 64 * 1024;
export const NOT_HIS = 'Something in your account was not written by one of your devices. This device kept what it had.';
export const OLDER_COPY = 'Your account answered with an older copy of Jake than this device has seen. This device kept what it had.';
export const TOO_LONG = 'This is too long to wait in your account. Send it when his computer is on.';
/** What is thrown for something sealed with a newer key than this device has. */
export const NEWER_KEY = 'Sealed with a newer key of Jake\'s than this device has.';

/** Bytes as the Data API writes them (`\x...`), in hex. */
export const bytesOf = (it) => String(it).replace(/^\\x/, '');

/** What a device with this key shows the account before it writes: JakeKey::proof. Never logged. */
export async function proof(key, account) {
  return hex(await mac(unhex(key.secret), `noyce-jake-proof-v1|${account}|${key.generation}`));
}

/** What the account calls the item `name`. */
export async function itemName(key, name) {
  return hex(await mac(unhex(key.names), `noyce-jake-name-v1|${name}`));
}

const itemPlace = (account, row) => `noyce-jake-item-v1|${account}|${row.generation}|${row.format}|${row.name}|${row.version}|${row.deleted ? 1 : 0}`;

/** Opens a row this device took before and kept as it was: `{ name, value }`. */
export async function openKept(keys, account, row) {
  const key = keys.find((it) => it.generation === row.generation);
  const it = JSON.parse(await unlock(key.secret, itemPlace(account, row), row.sealed));
  return { name: it.name, value: it.value };
}

/**
 * Takes one row of the account, as Keyring::read_item. `keys` are this device's, `floor` is the
 * oldest generation still read, and `seen` is what this device remembers of the row. Answers null
 * for the version it has already, else what to remember (`seen`) with
 *  - `name` and `value`, the content;
 *  - `deleted`, when there is none any more;
 *  - neither, when a newer Noyce wrote it (`seen.understood` is false): it stays as it is. Also
 *    when it is below `floor`: whoever could have read it did not seal it again. It is still there.
 * Throws OLDER_COPY, NEWER_KEY, or NOT_HIS for what no device with his key wrote there.
 */
export async function openItem(keys, floor, account, row, seen) {
  const shaped = count(row?.version) && count(row.generation) && count(row.format) && typeof row.deleted === 'boolean'
    && /^[0-9a-f]{64}$/.test(row.name) && typeof row.sealed === 'string' && /^([0-9a-f]{2}){32,}$/.test(row.sealed);
  if (!shaped) throw new Error(NOT_HIS);
  const now = {
    version: row.version, generation: row.generation, understood: row.format <= FORMAT,
    digest: hex(new Uint8Array(await crypto.subtle.digest('SHA-256', unhex(row.sealed)))),
  };
  if (row.generation < floor) {
    // In place of something that was seen here it may be from a device that was removed.
    if (seen && now.digest !== seen.digest) throw new Error(OLDER_COPY);
    return seen?.understood ? null : { seen: { ...now, understood: row.deleted }, deleted: row.deleted };
  }
  if (seen) {
    // A newer version sealed with an older key comes from a device that was removed.
    if (now.version < seen.version || now.generation < seen.generation || (now.version === seen.version && now.digest !== seen.digest)) throw new Error(OLDER_COPY);
    if (now.version === seen.version && seen.understood) return null;
  }
  const key = keys.find((it) => it.generation === row.generation);
  if (!key) throw new Error(row.generation > (keys.at(-1)?.generation ?? 0) ? NEWER_KEY : NOT_HIS);
  // Opened also when its format is too new: otherwise the server could say so of any item.
  const text = await unlock(key.secret, itemPlace(account, row), row.sealed).catch(() => { throw new Error(NOT_HIS); });
  if (!now.understood) return { seen: now };
  if (row.deleted) return { seen: now, deleted: true };
  let it = null;
  try { it = JSON.parse(text); } catch { /* said below */ }
  // The content says its own name, and it has to be the one it was found under.
  if (typeof it?.name !== 'string' || await itemName(key, it.name) !== row.name) throw new Error(NOT_HIS);
  return { seen: now, name: it.name, value: it.value, with: it.all };
}

/** One hash over the hashes of all that is there, as the computer that writes makes it (`sum` in crates/daemon/src/jake/account.rs). */
export const sumOf = async (digests) => hex(new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode([...digests].sort().join('')))));

const messagePlace = (account, it) => {
  if (![it.id, it.from].every((one) => typeof one === 'string' && /^[0-9a-f]{32}$/.test(one))) throw new Error('Invalid message');
  return `noyce-jake-message-v1|${account}|${it.generation}|${it.format}|${it.id}|${it.from}`;
};

/** Seals a message for the computer that runs him, with his newest key. Throws TOO_LONG. */
export async function sealMessage(key, account, id, from, content, salt = crypto.getRandomValues(new Uint8Array(16))) {
  if (encoder.encode(content).length > MAX_MESSAGE) throw new Error(TOO_LONG);
  const it = { id, from, generation: key.generation, format: FORMAT };
  return { ...it, sealed: await lock(key.secret, messagePlace(account, it), content, salt) };
}

/** Opens a message this device sealed, to show it again after a restart. */
export async function openMessage(keys, account, it) {
  const key = keys.find((one) => one.generation === it.generation);
  if (!key) throw new Error(NEWER_KEY);
  return unlock(key.secret, messagePlace(account, it), it.sealed);
}
