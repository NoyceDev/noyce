// Jake over Remote, sealed with his key: what a phone or browser sends a computer that has him,
// and what that computer answers (crates/daemon/src/jake/sealed.rs). The connection between the
// two may be read and changed by whoever runs the account. Sealed for one session and one number
// each, the middle reads neither request nor answer, cannot ask in this device's place, and cannot
// use a request twice.
import { count, hex, mac, unhex } from './jake-device.mjs';

const encoder = new TextEncoder();
// The first bytes of everything sealed here, so a question about Jake's devices (askSealed in
// jake-device.mjs), which is sealed with the same key for numbers of the same shape, never opens
// as a request to him.
const DOMAIN = 'noyce-jake-remote-v1\n';
const NOT_SEALED = 'Not sealed';
const zero = { name: 'AES-GCM', iv: new Uint8Array(12) };

// Where one message is sealed, as Keyring::exchange_place and lock in crates/core/src/jake. The
// same as sealFor in jake-device.mjs, in base64 and without a pass through hex: a file for him is
// sealed here too.
const place = (side, key, account, numbers, salt) => {
  const fits = [numbers?.computer, numbers?.phone].every(it => typeof it === 'string' && /^[0-9a-f]{32}$/.test(it));
  if (!fits || !count(key?.generation)) throw new Error(NOT_SEALED);
  return `noyce-jake-${side}-v1|${account}|${numbers.computer}|${numbers.phone}|${key.generation}|${hex(salt)}`;
};
// A key of its own for each message, from Jake's key, the place and a new salt, so it encrypts
// once and the nonce can be zero.
const cipher = async (key, at, use) => crypto.subtle.importKey('raw', await mac(unhex(key.secret), at), 'AES-GCM', false, [use]);

const base64 = bytes => {
  let text = '';
  for (let at = 0; at < bytes.length; at += 0x8000) text += String.fromCharCode.apply(null, bytes.subarray(at, at + 0x8000));
  return btoa(text);
};
const bytesOf = text => {
  const binary = atob(text);
  const bytes = new Uint8Array(binary.length);
  for (let at = 0; at < binary.length; at++) bytes[at] = binary.charCodeAt(at);
  return bytes;
};

/** Seals `text` as the question (`ask`) or the answer (`reply`) of one number of a session. Base64. */
export async function sealWith(side, key, account, numbers, text, salt = crypto.getRandomValues(new Uint8Array(16))) {
  const at = place(side, key, account, numbers, salt);
  const sealed = new Uint8Array(await crypto.subtle.encrypt({ ...zero, additionalData: encoder.encode(at) }, await cipher(key, at, 'encrypt'), encoder.encode(DOMAIN + text)));
  const all = new Uint8Array(salt.length + sealed.length);
  all.set(salt);
  all.set(sealed, salt.length);
  return base64(all);
}

/** Opens what the other side sealed for the same number with the same key. Throws when it did not. */
export async function openWith(side, key, account, numbers, sealed) {
  if (typeof sealed !== 'string' || !/^[A-Za-z0-9+/]{43,}={0,2}$/.test(sealed)) throw new Error(NOT_SEALED);
  const all = bytesOf(sealed);
  const at = place(side, key, account, numbers, all.subarray(0, 16));
  const opened = new TextDecoder().decode(await crypto.subtle.decrypt({ ...zero, additionalData: encoder.encode(at) }, await cipher(key, at, 'decrypt'), all.subarray(16)));
  if (!opened.startsWith(DOMAIN)) throw new Error(NOT_SEALED);
  return opened.slice(DOMAIN.length);
}

/**
 * Names one key of Jake's and tells nothing of it. This device's key for his words in a
 * notification is made for one such name (push-key.ts): a key that comes after, or the first key
 * after he was started over, is another.
 */
export const keyTag = async (key, account) => hex(await mac(unhex(key.secret), `noyce-jake-push-v1|${account}|${key.generation}`));

/** The number of one request: what this device chose for the session, and its count. */
export const numberOf = (prefix, counted) => prefix + counted.toString(16).padStart(16, '0');

/** What a device sends: one request, sealed for one number of a session with Jake's newest key. */
export async function sealRequest(key, account, numbers, request, salt) {
  return { type: 'jake', op: 'sealed', computer: numbers.computer, phone: numbers.phone, generation: key.generation, sealed: await sealWith('ask', key, account, numbers, JSON.stringify(request), salt) };
}

/** What the computer answered to the request of that number. Throws when it did not have the key. */
export async function openAnswer(key, account, numbers, reply) {
  return JSON.parse(await openWith('reply', key, account, numbers, reply?.sealed));
}
