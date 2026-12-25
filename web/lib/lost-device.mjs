// I lost a device: the yes of a phone or browser that has Jake's key, and the code a waiting
// device shows. The same rules as crates/core/src/jake/lost.rs; fixtures/jake/vouch-v1.json has
// values both sides have to agree on.
const encoder = new TextEncoder();
const LETTERS = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';
const hex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
const unhex = text => Uint8Array.from(text.match(/../g) ?? [], pair => Number.parseInt(pair, 16));
const id = /^[0-9a-f]{32}$/;

/** Ten characters made from the key a device asks with. The device and the computer show the same ones. */
export async function deviceCode(publicKey) {
  const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', encoder.encode(`noyce-remote-code-v1|${publicKey}`)));
  const all = Array.from(hash.subarray(0, 10), byte => LETTERS[byte % 32]).join('');
  return `${all.slice(0, 5)}-${all.slice(5)}`;
}

/** Says yes with Jake's key to one request of one device at one computer, for one lost-device step. */
export async function vouch(key, { account, step, computer, request, publicKey }) {
  const fits = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(account) && Number.isSafeInteger(step) && step >= 1
    && id.test(computer) && id.test(request) && /^[0-9a-f]{64}$/.test(publicKey);
  if (!fits) throw new Error('This is not a device that asks to be let in.');
  const mac = await crypto.subtle.importKey('raw', unhex(key.secret), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  const proof = await crypto.subtle.sign('HMAC', mac, encoder.encode(`noyce-remote-vouch-v1|${account}|${key.generation}|${step}|${computer}|${request}|${publicKey}`));
  return { generation: key.generation, proof: hex(new Uint8Array(proof)) };
}
