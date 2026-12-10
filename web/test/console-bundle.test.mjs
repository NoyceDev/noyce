import assert from 'node:assert/strict';
import { webcrypto } from 'node:crypto';
import test from 'node:test';

const {
  assetSignaturePayload,
  isAllowedConsoleUrl,
  isNewerSemver,
  markStagedBootFailed,
  markStagedBootOk,
  monitorStagedBoot,
  refreshConsoleBundle,
  selectBootBundle,
  verifyAssetSignature,
  verifyBundleBytes,
  verifyStagedBundle,
} = await import(new URL('../../mobile/www/bundle-refresh.mjs', import.meta.url));

function toHex(buf) {
  return [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

async function signBytes(bytes) {
  const pair = await webcrypto.subtle.generateKey({ name: 'Ed25519' }, true, ['sign', 'verify']);
  const pubRaw = await webcrypto.subtle.exportKey('raw', pair.publicKey);
  const sigRaw = await webcrypto.subtle.sign('Ed25519', pair.privateKey, bytes);
  const hashRaw = await webcrypto.subtle.digest('SHA-256', bytes);
  return {
    publicKeyHex: toHex(pubRaw),
    signatureHex: toHex(sigRaw),
    sha256Hex: toHex(hashRaw),
  };
}

function makeMemoryStage() {
  let staged = null;
  return {
    read: async () => staged,
    write: async (bundle) => { staged = bundle; },
    clear: async () => { staged = null; },
  };
}

function makeMemoryStorage() {
  const map = new Map();
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => { map.set(k, String(v)); },
    removeItem: (k) => { map.delete(k); },
  };
}

test('semver and URL rules match desktop update authenticity', () => {
  assert.equal(isNewerSemver('2.1.1', '2.1.2'), true);
  assert.equal(isNewerSemver('2.1.1', '2.1.1'), false);
  assert.equal(isNewerSemver('2.2.0', '2.1.9'), false);
  assert.equal(isAllowedConsoleUrl('https://noyce.dev/downloads/console-2.1.2.json', ['https://noyce.dev']), true);
  assert.equal(isAllowedConsoleUrl('http://noyce.dev/downloads/console.json', ['https://noyce.dev']), false);
  assert.equal(isAllowedConsoleUrl('https://evil.example/console.json', ['https://noyce.dev']), false);
  assert.equal(isAllowedConsoleUrl('https://noyce.dev/downloads/console.json?x=1', ['https://noyce.dev']), false);
});

test('verifies SHA-256 and Ed25519 signature over downloaded bundle bytes', async () => {
  const bytes = new TextEncoder().encode(JSON.stringify({ version: '2.1.2', js: 'console.log(1)', css: 'body{}' }));
  const { publicKeyHex, signatureHex, sha256Hex } = await signBytes(bytes);

  assert.equal(await verifyBundleBytes(bytes, sha256Hex, signatureHex, publicKeyHex, webcrypto), true);
  assert.equal(await verifyBundleBytes(bytes, '0'.repeat(64), signatureHex, publicKeyHex, webcrypto), false);
  assert.equal(await verifyBundleBytes(bytes, sha256Hex, '0'.repeat(128), publicKeyHex, webcrypto), false);
  const tampered = new TextEncoder().encode(JSON.stringify({ version: '2.1.2', js: 'alert(1)', css: 'body{}' }));
  assert.equal(await verifyBundleBytes(tampered, sha256Hex, signatureHex, publicKeyHex, webcrypto), false);
});

test('background refresh stages verified newer bundle for next open and rejects tampered or unconfigured', async () => {
  const bundle = JSON.stringify({ version: '2.1.2', js: '/* v2.1.2 */', css: 'body{color:#fff}' });
  const bytes = new TextEncoder().encode(bundle);
  const { publicKeyHex, signatureHex, sha256Hex } = await signBytes(bytes);

  const stage = makeMemoryStage();
  const manifest = {
    version: '2.1.2',
    platforms: {
      'android-console': {
        url: 'https://noyce.dev/downloads/console-2.1.2.json',
        sha256: sha256Hex,
        signature: signatureHex,
      },
    },
  };
  const fakeFetch = async (url) => {
    if (url === 'https://noyce.dev/downloads/latest.json') {
      return new Response(JSON.stringify(manifest), { status: 200 });
    }
    if (url === 'https://noyce.dev/downloads/console-2.1.2.json') {
      return new Response(bytes, { status: 200 });
    }
    return new Response('not found', { status: 404 });
  };

  const staged = await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex,
    manifestUrl: 'https://noyce.dev/downloads/latest.json',
    allowedOrigins: ['https://noyce.dev'],
    fetchFn: fakeFetch,
    cryptoObj: webcrypto,
    stage,
  });
  assert.equal(staged, true);
  const saved = await stage.read();
  assert.equal(saved.version, '2.1.2');
  assert.equal(saved.js, '/* v2.1.2 */');

  // Missing public key or tampered signature fails open without overwriting staged bundle
  const stage2 = makeMemoryStage();
  assert.equal(await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex: '',
    manifestUrl: 'https://noyce.dev/downloads/latest.json',
    allowedOrigins: ['https://noyce.dev'],
    fetchFn: fakeFetch,
    cryptoObj: webcrypto,
    stage: stage2,
  }), false);
  assert.equal(await stage2.read(), null);
});

test('rejects bundle downgrade when signed payload.version does not match manifest.version', async () => {
  // Older v2.1.0 bundle validly signed, served under manifest.version = 2.1.2
  const oldBytes = new TextEncoder().encode(JSON.stringify({ version: '2.1.0', js: '/* old */', css: 'body{}' }));
  const { publicKeyHex, signatureHex, sha256Hex } = await signBytes(oldBytes);
  const stage = makeMemoryStage();
  const manifest = {
    version: '2.1.2',
    platforms: {
      'android-console': {
        url: 'https://noyce.dev/downloads/console-2.1.2.json',
        sha256: sha256Hex,
        signature: signatureHex,
      },
    },
  };
  const fakeFetch = async (url) => {
    if (url === 'https://noyce.dev/downloads/latest.json') return new Response(JSON.stringify(manifest), { status: 200 });
    return new Response(oldBytes, { status: 200 });
  };
  const ok = await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex,
    fetchFn: fakeFetch,
    cryptoObj: webcrypto,
    stage,
  });
  assert.equal(ok, false);
  assert.equal(await stage.read(), null);
});

test('boot re-verifies staged bundle signature and version before running', async () => {
  const bytes = new TextEncoder().encode(JSON.stringify({ version: '2.1.2', js: '/* v2.1.2 */', css: 'body{}' }));
  const { publicKeyHex, signatureHex, sha256Hex } = await signBytes(bytes);
  const stage = makeMemoryStage();
  const manifest = {
    version: '2.1.2',
    platforms: {
      'android-console': {
        url: 'https://noyce.dev/downloads/console-2.1.2.json',
        sha256: sha256Hex,
        signature: signatureHex,
      },
    },
  };
  await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex,
    fetchFn: async (url) => new Response(url.endsWith('latest.json') ? JSON.stringify(manifest) : bytes, { status: 200 }),
    cryptoObj: webcrypto,
    stage,
  });
  const saved = await stage.read();
  assert.equal(await verifyStagedBundle(saved, '2.1.1', publicKeyHex, webcrypto), true);
  assert.equal(await verifyStagedBundle({ ...saved, js: '/* tampered */' }, '2.1.1', publicKeyHex, webcrypto), false);
  assert.equal(await verifyStagedBundle({ ...saved, version: '2.1.3' }, '2.1.1', publicKeyHex, webcrypto), false);
  assert.equal(await verifyStagedBundle(saved, '2.1.2', publicKeyHex, webcrypto), false);
});

test('refreshConsoleBundle skips fetch when phone auto-update is opted out', async () => {
  let fetched = 0;
  const stage = makeMemoryStage();
  const ok = await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex: '00'.repeat(32),
    enabled: false,
    fetchFn: async () => { fetched += 1; return new Response('{}', { status: 200 }); },
    cryptoObj: webcrypto,
    stage,
  });
  assert.equal(ok, false);
  assert.equal(fetched, 0);
});

test('staged bundle rolls back to bundled console if previous boot never set booted-ok', async () => {
  const bytes = new TextEncoder().encode(JSON.stringify({ version: '2.1.2', js: '/* v2.1.2 */', css: 'body{}' }));
  const { publicKeyHex, signatureHex, sha256Hex } = await signBytes(bytes);
  const stage = makeMemoryStage();
  const storage = makeMemoryStorage();
  const manifest = {
    version: '2.1.2',
    platforms: { 'android-console': { url: 'https://noyce.dev/downloads/console-2.1.2.json', sha256: sha256Hex, signature: signatureHex } },
  };
  await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex,
    fetchFn: async (url) => new Response(url.endsWith('latest.json') ? JSON.stringify(manifest) : bytes, { status: 200 }),
    cryptoObj: webcrypto,
    stage,
    storage,
  });

  // Boot 1: returns staged bundle, sets pending flag
  const boot1 = await selectBootBundle({ currentVersion: '2.1.1', publicKeyHex, stage, storage, cryptoObj: webcrypto });
  assert.equal(boot1?.version, '2.1.2');

  // Crash before markStagedBootOk -> Boot 2 must roll back and drop staged copy
  const boot2 = await selectBootBundle({ currentVersion: '2.1.1', publicKeyHex, stage, storage, cryptoObj: webcrypto });
  assert.equal(boot2, null);
  assert.equal(await stage.read(), null);

  // Newer version 2.1.3 stages and markStagedBootOk -> Boot 2 succeeds
  const bytes213 = new TextEncoder().encode(JSON.stringify({ version: '2.1.3', js: '/* v2.1.3 */', css: 'body{}' }));
  const signed213 = await signBytes(bytes213);
  const manifest213 = {
    version: '2.1.3',
    platforms: { 'android-console': { url: 'https://noyce.dev/downloads/console-2.1.3.json', sha256: signed213.sha256Hex, signature: signed213.signatureHex } },
  };
  await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex: signed213.publicKeyHex,
    fetchFn: async (url) => new Response(url.endsWith('latest.json') ? JSON.stringify(manifest213) : bytes213, { status: 200 }),
    cryptoObj: webcrypto,
    stage,
    storage,
  });
  const okBoot1 = await selectBootBundle({ currentVersion: '2.1.1', publicKeyHex: signed213.publicKeyHex, stage, storage, cryptoObj: webcrypto });
  assert.equal(okBoot1?.version, '2.1.3');
  markStagedBootOk('2.1.3', storage);
  const okBoot2 = await selectBootBundle({ currentVersion: '2.1.1', publicKeyHex: signed213.publicKeyHex, stage, storage, cryptoObj: webcrypto });
  assert.equal(okBoot2?.version, '2.1.3');
});

test('verifies asset_signature across refresh and boot (valid, tampered version/platform/hash, missing)', async () => {
  const bytes = new TextEncoder().encode(JSON.stringify({ version: '2.1.2', js: '/* v2.1.2 */', css: 'body{}' }));
  const pair = await webcrypto.subtle.generateKey({ name: 'Ed25519' }, true, ['sign', 'verify']);
  const publicKeyHex = toHex(await webcrypto.subtle.exportKey('raw', pair.publicKey));
  const signatureHex = toHex(await webcrypto.subtle.sign('Ed25519', pair.privateKey, bytes));
  const sha256Hex = toHex(await webcrypto.subtle.digest('SHA-256', bytes));
  const signAsset = async (ver, plat, hash) => toHex(
    await webcrypto.subtle.sign(
      'Ed25519',
      pair.privateKey,
      new TextEncoder().encode(assetSignaturePayload(ver, plat, hash)),
    ),
  );
  const validAssetSig = await signAsset('2.1.2', 'android-console', sha256Hex);

  assert.equal(
    await verifyAssetSignature({
      version: '2.1.2',
      platform: 'android-console',
      sha256: sha256Hex,
      assetSignature: validAssetSig,
    }, publicKeyHex, webcrypto),
    'valid',
  );
  assert.equal(
    await verifyAssetSignature({
      version: '2.1.3',
      platform: 'android-console',
      sha256: sha256Hex,
      assetSignature: validAssetSig,
    }, publicKeyHex, webcrypto),
    'invalid',
  );
  assert.equal(
    await verifyAssetSignature({
      version: '2.1.2',
      platform: 'win32-x64',
      sha256: sha256Hex,
      assetSignature: validAssetSig,
    }, publicKeyHex, webcrypto),
    'invalid',
  );
  assert.equal(
    await verifyAssetSignature({
      version: '2.1.2',
      platform: 'android-console',
      sha256: 'f'.repeat(64),
      assetSignature: validAssetSig,
    }, publicKeyHex, webcrypto),
    'invalid',
  );
  assert.equal(
    await verifyAssetSignature({
      version: '2.1.2',
      platform: 'android-console',
      sha256: sha256Hex,
      assetSignature: undefined,
    }, publicKeyHex, webcrypto),
    'missing',
  );

  // refreshConsoleBundle rejects an invalid asset_signature and accepts missing
  const stageBad = makeMemoryStage();
  const badManifest = {
    version: '2.1.2',
    platforms: {
      'android-console': {
        url: 'https://noyce.dev/downloads/console-2.1.2.json',
        sha256: sha256Hex,
        signature: signatureHex,
        asset_signature: await signAsset('2.1.2', 'win32-x64', sha256Hex),
      },
    },
  };
  assert.equal(await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex,
    fetchFn: async (url) => new Response(url.endsWith('latest.json') ? JSON.stringify(badManifest) : bytes, { status: 200 }),
    cryptoObj: webcrypto,
    stage: stageBad,
  }), false);
  assert.equal(await stageBad.read(), null);

  // Boot re-verification rejects tampered asset_signature on staged bundle
  const stageGood = makeMemoryStage();
  const goodManifest = {
    version: '2.1.2',
    platforms: {
      'android-console': {
        url: 'https://noyce.dev/downloads/console-2.1.2.json',
        sha256: sha256Hex,
        signature: signatureHex,
        asset_signature: validAssetSig,
      },
    },
  };
  assert.equal(await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex,
    fetchFn: async (url) => new Response(url.endsWith('latest.json') ? JSON.stringify(goodManifest) : bytes, { status: 200 }),
    cryptoObj: webcrypto,
    stage: stageGood,
  }), true);
  const saved = await stageGood.read();
  assert.equal(await verifyStagedBundle(saved, '2.1.1', publicKeyHex, webcrypto), true);
  assert.equal(await verifyStagedBundle({ ...saved, asset_signature: '0'.repeat(128) }, '2.1.1', publicKeyHex, webcrypto), false);
});

test('bad_version blocks re-staging <= failed version and clears only when newer version boots OK', async () => {
  const pair = await webcrypto.subtle.generateKey({ name: 'Ed25519' }, true, ['sign', 'verify']);
  const publicKeyHex = toHex(await webcrypto.subtle.exportKey('raw', pair.publicKey));
  const makeRelease = async (version) => {
    const bytes = new TextEncoder().encode(JSON.stringify({ version, js: `/* ${version} */`, css: 'body{}' }));
    const signatureHex = toHex(await webcrypto.subtle.sign('Ed25519', pair.privateKey, bytes));
    const sha256Hex = toHex(await webcrypto.subtle.digest('SHA-256', bytes));
    return {
      bytes,
      manifest: {
        version,
        platforms: {
          'android-console': {
            url: `https://noyce.dev/downloads/console-${version}.json`,
            sha256: sha256Hex,
            signature: signatureHex,
          },
        },
      },
    };
  };

  const rel212 = await makeRelease('2.1.2');
  const rel213 = await makeRelease('2.1.3');
  const stage = makeMemoryStage();
  const storage = makeMemoryStorage();

  await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex,
    fetchFn: async (u) => new Response(u.endsWith('latest.json') ? JSON.stringify(rel212.manifest) : rel212.bytes, { status: 200 }),
    cryptoObj: webcrypto,
    stage,
    storage,
  });
  await selectBootBundle({ currentVersion: '2.1.1', publicKeyHex, stage, storage, cryptoObj: webcrypto });
  // Crash before markStagedBootOk -> boot 2 records bad_version = 2.1.2
  assert.equal(await selectBootBundle({ currentVersion: '2.1.1', publicKeyHex, stage, storage, cryptoObj: webcrypto }), null);

  // Never re-stage 2.1.2
  assert.equal(await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex,
    fetchFn: async (u) => new Response(u.endsWith('latest.json') ? JSON.stringify(rel212.manifest) : rel212.bytes, { status: 200 }),
    cryptoObj: webcrypto,
    stage,
    storage,
  }), false);
  assert.equal(await stage.read(), null);

  // Newer 2.1.3 can be staged, and booting OK clears bad_version
  assert.equal(await refreshConsoleBundle({
    currentVersion: '2.1.1',
    publicKeyHex,
    fetchFn: async (u) => new Response(u.endsWith('latest.json') ? JSON.stringify(rel213.manifest) : rel213.bytes, { status: 200 }),
    cryptoObj: webcrypto,
    stage,
    storage,
  }), true);
  await selectBootBundle({ currentVersion: '2.1.1', publicKeyHex, stage, storage, cryptoObj: webcrypto });
  assert.equal(storage.getItem('noyce_staged_bad_version'), '2.1.2');
  markStagedBootOk('2.1.3', storage);
  assert.equal(storage.getItem('noyce_staged_bad_version'), null);
});

test('monitorStagedBoot supports global markStagedBootOk callback, poll fallback, and rollback on timeout', async () => {
  const storage1 = makeMemoryStorage();
  const global1 = {};
  let rolledBack1 = 0;
  const ctl1 = monitorStagedBoot({
    version: '2.1.2',
    storage: storage1,
    globalTarget: global1,
    isMounted: () => false,
    onRollback: () => { rolledBack1 += 1; },
    pollIntervalMs: 10,
    timeoutMs: 200,
  });
  assert.equal(typeof global1.markStagedBootOk, 'function');
  global1.markStagedBootOk();
  assert.equal(storage1.getItem('noyce_staged_boot_ok'), '2.1.2');
  assert.equal(rolledBack1, 0);
  ctl1.cancel();

  // Poll fallback when callback is not invoked
  const storage2 = makeMemoryStorage();
  const global2 = {};
  let mounted2 = false;
  let rolledBack2 = 0;
  const ctl2 = monitorStagedBoot({
    version: '2.1.3',
    storage: storage2,
    globalTarget: global2,
    isMounted: () => mounted2,
    onRollback: () => { rolledBack2 += 1; },
    pollIntervalMs: 10,
    timeoutMs: 200,
  });
  mounted2 = true;
  await new Promise((r) => setTimeout(r, 40));
  assert.equal(storage2.getItem('noyce_staged_boot_ok'), '2.1.3');
  assert.equal(rolledBack2, 0);
  ctl2.cancel();

  // Timeout without mount triggers rollback and records bad_version
  const storage3 = makeMemoryStorage();
  const global3 = {};
  let rolledBack3 = 0;
  monitorStagedBoot({
    version: '2.1.4',
    storage: storage3,
    globalTarget: global3,
    isMounted: () => false,
    onRollback: () => { rolledBack3 += 1; },
    pollIntervalMs: 10,
    timeoutMs: 35,
  });
  await new Promise((r) => setTimeout(r, 80));
  assert.equal(rolledBack3, 1);
  assert.equal(storage3.getItem('noyce_staged_bad_version'), '2.1.4');
  assert.equal(typeof markStagedBootFailed, 'function');
});
