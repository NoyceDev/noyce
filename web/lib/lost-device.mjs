// I lost a device: the yes of a phone or browser that is one of Jake's, and the code a waiting
// device shows. The same rules as crates/core/src/jake/lost.rs; fixtures/jake/vouch-v1.json has
// values both sides have to agree on.
import { createChannel } from './remote-crypto.mjs';

const encoder = new TextEncoder();
const LETTERS = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';
const hex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
const id = /^[0-9a-f]{32}$/;

/** Ten characters made from the key a device asks with. The device and the computer show the same ones. */
export async function deviceCode(publicKey) {
  const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(`noyce-remote-code-v1|${publicKey}`)));
  const all = Array.from(hash.subarray(0, 10), byte => LETTERS[byte % 32]).join('');
  return `${all.slice(0, 5)}-${all.slice(5)}`;
}

/**
 * Says yes, as `me`, one of Jake's devices, to one request of one device at one computer, for one
 * lost-device step. `local` is this device's own key pair and `members` are his devices. Jake's key
 * is not asked: the lost device has it too. The mark for each computer is sealed with this device's
 * own key, so the computer knows who said it, and it takes it only from a device it is sure of.
 */
export async function vouch({ local, me, members }, { account, step, computer, request, publicKey }) {
  const fits = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(account) && Number.isSafeInteger(step) && step >= 1
    && id.test(computer) && id.test(request) && /^[0-9a-f]{64}$/.test(publicKey);
  if (!fits) throw new Error('This is not a device that asks to be let in.');
  const said = `noyce-remote-vouch-v1|${account}|${step}|${computer}|${request}|${publicKey}`;
  const marks = {};
  for (const to of members.filter(it => it.kind === 'computer' && it.id !== me)) {
    const place = await crypto.subtle.digest('SHA-256', encoder.encode(`${account}|${me}|${to.id}|${said}`));
    const channel = await createChannel(local, to.key, `noyce-jake-mark-v1|${hex(new Uint8Array(place))}`, 'desktop');
    marks[to.id] = (await channel.seal('yes')).ciphertext;
  }
  return { by: me, marks };
}
