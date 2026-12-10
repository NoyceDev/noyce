import test from 'node:test';
import assert from 'node:assert/strict';
import { createChannel, generateKeyPair } from '../lib/remote-crypto.mjs';

test('paired browsers agree on a code and reject replay, tampering and wrong rooms', async () => {
  const desktop = await generateKeyPair();
  const phone = await generateKeyPair();
  const a = await createChannel(desktop, phone.publicHex, 'room-test', 'desktop');
  const b = await createChannel(phone, desktop.publicHex, 'room-test', 'phone');
  assert.equal(a.verifyCode, b.verifyCode);
  const frame = await a.seal({ type: 'chat', text: 'hello' });
  assert.deepEqual(await b.open(frame), { type: 'chat', text: 'hello' });
  await assert.rejects(b.open(frame));
  const next = await a.seal({ type: 'chat', text: 'second' });
  const tampered = { ...next, ciphertext: next.ciphertext.replace(/^./, next.ciphertext[0] === '0' ? '1' : '0') };
  await assert.rejects(b.open(tampered));
  const wrong = await createChannel(phone, desktop.publicHex, 'different-room', 'phone');
  assert.notEqual(a.verifyCode, wrong.verifyCode);
  await assert.rejects(wrong.open(frame));
  const concurrent = await Promise.all([a.seal({ n: 1 }), a.seal({ n: 2 })]);
  assert.notEqual(concurrent[0].sequence_num, concurrent[1].sequence_num);
});

test('browser derives the same X25519 pairing code as the Rust peer', async () => {
  const seed = new Uint8Array(32).fill(9);
  const prefix = Uint8Array.from('302e020100300506032b656e04220420'.match(/../g), pair => Number.parseInt(pair, 16));
  const pkcs8 = new Uint8Array(prefix.length + seed.length);
  pkcs8.set(prefix); pkcs8.set(seed, prefix.length);
  const privateKey = await crypto.subtle.importKey('pkcs8', pkcs8, 'X25519', false, ['deriveBits']);
  const local = { privateKey, publicHex: '57db4b359f23ae5e146e4e2512056704722506348c150c14753d0c933d04d421' };
  const channel = await createChannel(local, '13be4feaeaf204c7fd3358fc9c00721881d174278128227ec674f37f7fe97b6d', 'test-room', 'phone');
  assert.equal(channel.verifyCode, '107539');
  const desktopSeed = new Uint8Array(32).fill(7);
  const desktopPkcs8 = new Uint8Array(prefix.length + desktopSeed.length);
  desktopPkcs8.set(prefix); desktopPkcs8.set(desktopSeed, prefix.length);
  const desktopPrivateKey = await crypto.subtle.importKey('pkcs8', desktopPkcs8, 'X25519', false, ['deriveBits']);
  const desktop = await createChannel({ privateKey: desktopPrivateKey, publicHex: '13be4feaeaf204c7fd3358fc9c00721881d174278128227ec674f37f7fe97b6d' }, local.publicHex, 'test-room', 'desktop');
  const frame = await desktop.seal({ type: 'sessions' });
  assert.equal(frame.ciphertext, '14ec0cfbb605d66599953653b73328b932fc4b0832f36df8dd6a690a3322ab4ddd82fc');
  assert.deepEqual(await channel.open(frame), { type: 'sessions' });
});

test('software X25519 matches the RFC 7748 vector and works when WebCrypto lacks X25519', async () => {
  const { x25519 } = await import('../lib/remote-crypto.mjs');
  const hexOf = (bytes) => Buffer.from(bytes).toString('hex');
  const k = Buffer.from('a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4', 'hex');
  const u = Buffer.from('e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c', 'hex');
  assert.equal(hexOf(x25519(k, u)), 'c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552');
});

test('generateKeyPair falls back to software X25519 when WebCrypto cannot, and interoperates with WebCrypto peers', async () => {
  const original = crypto.subtle.generateKey;
  const soft = await (async () => {
    crypto.subtle.generateKey = async () => { throw new DOMException('Unrecognized name', 'NotSupportedError'); };
    try { return await generateKeyPair(); } finally { crypto.subtle.generateKey = original; }
  })();
  assert.ok(soft.privateKey instanceof Uint8Array);
  assert.match(soft.publicHex, /^[0-9a-f]{64}$/);
  const native = await generateKeyPair();
  assert.ok(!(native.privateKey instanceof Uint8Array));
  const a = await createChannel(soft, native.publicHex, 'room-x', 'phone');
  const b = await createChannel(native, soft.publicHex, 'room-x', 'desktop');
  const frame = await a.seal({ type: 'ping' });
  assert.deepEqual(await b.open(frame), { type: 'ping' });
});

test('software X25519 path rejects a small-order peer key', async () => {
  const original = crypto.subtle.generateKey;
  crypto.subtle.generateKey = async () => { throw new DOMException('Unrecognized name', 'NotSupportedError'); };
  let soft;
  try { soft = await generateKeyPair(); } finally { crypto.subtle.generateKey = original; }
  await assert.rejects(createChannel(soft, '00'.repeat(32), 'room-x', 'phone'), /Invalid peer/);
  await assert.rejects(createChannel(soft, '01' + '00'.repeat(31), 'room-x', 'phone'), /Invalid peer/);
});
