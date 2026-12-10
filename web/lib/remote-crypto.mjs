// Browser transport cryptography for the Rust Remote protocol.
const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8', { fatal: true });

const hex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
const unhex = value => {
  if (typeof value !== 'string' || value.length % 2 || !/^[0-9a-f]*$/.test(value)) throw new Error('Invalid hex');
  return Uint8Array.from(value.match(/.{2}/g) || [], pair => Number.parseInt(pair, 16));
};
const concat = (...parts) => {
  const bytes = new Uint8Array(parts.reduce((length, part) => length + part.length, 0));
  let offset = 0;
  for (const part of parts) { bytes.set(part, offset); offset += part.length; }
  return bytes;
};
const hmac = async (key, data) => {
  const imported = await crypto.subtle.importKey('raw', key, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return new Uint8Array(await crypto.subtle.sign('HMAC', imported, data));
};
const nonceFor = sequence => {
  const nonce = new Uint8Array(12);
  new DataView(nonce.buffer).setUint32(8, sequence);
  return nonce;
};


// WebCrypto X25519 shipped in Chromium 133. Older Android WebViews lack it, so fall back to a
// plain RFC 7748 Montgomery ladder (BigInt; used once per link, so speed does not matter).
const P = (1n << 255n) - 19n;
const mod = value => ((value % P) + P) % P;
const power = (base, exponent) => {
  let result = 1n;
  base = mod(base);
  while (exponent > 0n) { if (exponent & 1n) result = mod(result * base); base = mod(base * base); exponent >>= 1n; }
  return result;
};
const fromLittleEndian = bytes => bytes.reduceRight((sum, byte) => (sum << 8n) | BigInt(byte), 0n);
export function x25519(scalarBytes, uBytes) {
  const k = Uint8Array.from(scalarBytes);
  k[0] &= 248; k[31] &= 127; k[31] |= 64;
  const scalar = fromLittleEndian(k);
  const u = Uint8Array.from(uBytes);
  u[31] &= 127;
  const x1 = mod(fromLittleEndian(u));
  let x2 = 1n; let z2 = 0n; let x3 = x1; let z3 = 1n; let swap = 0n;
  for (let t = 254n; t >= 0n; t--) {
    const bit = (scalar >> t) & 1n;
    if (swap ^ bit) { [x2, x3] = [x3, x2]; [z2, z3] = [z3, z2]; }
    swap = bit;
    const a = mod(x2 + z2); const aa = mod(a * a);
    const b = mod(x2 - z2); const bb = mod(b * b);
    const e = mod(aa - bb);
    const c = mod(x3 + z3); const d = mod(x3 - z3);
    const da = mod(d * a); const cb = mod(c * b);
    x3 = mod((da + cb) ** 2n); z3 = mod(x1 * mod((da - cb) ** 2n));
    x2 = mod(aa * bb); z2 = mod(e * (aa + 121665n * e));
  }
  if (swap) { [x2, x3] = [x3, x2]; [z2, z3] = [z3, z2]; }
  let out = mod(x2 * power(z2, P - 2n));
  const bytes = new Uint8Array(32);
  for (let i = 0; i < 32; i++) { bytes[i] = Number(out & 255n); out >>= 8n; }
  return bytes;
}
const BASE_POINT = Uint8Array.from([9, ...new Array(31).fill(0)]);

export async function generateKeyPair() {
  let pair;
  try {
    pair = await crypto.subtle.generateKey('X25519', false, ['deriveBits']);
  } catch {
    const secret = crypto.getRandomValues(new Uint8Array(32));
    return { privateKey: secret, publicHex: hex(x25519(secret, BASE_POINT)) };
  }
  const publicHex = hex(new Uint8Array(await crypto.subtle.exportKey('raw', pair.publicKey)));
  return { privateKey: pair.privateKey, publicHex };
}

export async function createChannel(local, peerPublicHex, roomId, role) {
  if (role !== 'desktop' && role !== 'phone') throw new Error('Invalid role');
  const peerBytes = unhex(peerPublicHex);
  if (peerBytes.length !== 32 || !roomId || roomId.length > 128) throw new Error('Invalid pairing');
  let shared;
  if (local.privateKey instanceof Uint8Array) {
    shared = x25519(local.privateKey, peerBytes);
  } else {
    const peerKey = await crypto.subtle.importKey('raw', peerBytes, 'X25519', false, []);
    shared = new Uint8Array(await crypto.subtle.deriveBits({ name: 'X25519', public: peerKey }, local.privateKey, 256));
  }
  if (shared.every(byte => byte === 0)) throw new Error('Invalid peer');
  const room = encoder.encode(roomId);
  const size = new Uint8Array(4);
  new DataView(size.buffer).setUint32(0, room.length);
  const localPublic = unhex(local.publicHex);
  const desktopPublic = role === 'desktop' ? localPublic : peerBytes;
  const phonePublic = role === 'phone' ? localPublic : peerBytes;
  const transcript = concat(encoder.encode('spawnt-remote-v1'), size, room, desktopPublic, phonePublic);
  const salt = await hmac(encoder.encode('spawnt-remote-salt-v1'), transcript);
  const prk = await hmac(salt, shared);
  const d2p = await hmac(prk, encoder.encode('desktop-to-phone-v1'));
  const p2d = await hmac(prk, encoder.encode('phone-to-desktop-v1'));
  const sas = await hmac(prk, encoder.encode('verify-v1'));
  const verifyCode = String(new DataView(sas.buffer).getUint32(0) % 1_000_000).padStart(6, '0');
  const sendKey = await crypto.subtle.importKey('raw', role === 'desktop' ? d2p : p2d, 'AES-GCM', false, ['encrypt']);
  const recvKey = await crypto.subtle.importKey('raw', role === 'desktop' ? p2d : d2p, 'AES-GCM', false, ['decrypt']);
  let sent = 0;
  let received = 0;
  return {
    verifyCode,
    async seal(value) {
      if (sent === 0xffffffff) throw new Error('Sequence exhausted');
      const sequence_num = sent + 1;
      sent = sequence_num;
      const nonce = nonceFor(sequence_num);
      const ciphertext = await crypto.subtle.encrypt({ name: 'AES-GCM', iv: nonce }, sendKey, encoder.encode(JSON.stringify(value)));
      return { sequence_num, nonce: hex(nonce), ciphertext: hex(new Uint8Array(ciphertext)) };
    },
    async open(frame) {
      if (received === 0xffffffff || frame.sequence_num !== received + 1 || frame.nonce !== hex(nonceFor(frame.sequence_num))) throw new Error('Invalid frame order');
      const plaintext = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: nonceFor(frame.sequence_num) }, recvKey, unhex(frame.ciphertext));
      const value = JSON.parse(decoder.decode(plaintext));
      received = frame.sequence_num;
      return value;
    },
  };
}
