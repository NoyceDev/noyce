// Signed background refresh for the bundled Android console (`mobile/www`).
// Mirrors desktop update-authenticity rules (crates/core/src/update.rs): SemVer check,
// approved HTTPS origin, SHA-256 + Ed25519 signature over downloaded bytes, staged for next open.

const BUNDLE_DB = 'noyce-console-bundle-v1';
const BUNDLE_STORE = 'bundle';
const BUNDLE_KEY = 'staged';
const MAX_MANIFEST_BYTES = 256 * 1024;
const MAX_BUNDLE_BYTES = 16 * 1024 * 1024;
export const PHONE_AUTO_UPDATE_KEY = 'noyce_phone_auto_update';
const STAGED_BOOT_PENDING_KEY = 'noyce_staged_boot_pending';
const STAGED_BOOT_OK_KEY = 'noyce_staged_boot_ok';
const STAGED_BAD_VERSION_KEY = 'noyce_staged_bad_version';

export function isPhoneAutoUpdateEnabled(storage = globalThis.localStorage) {
  try {
    return storage?.getItem?.(PHONE_AUTO_UPDATE_KEY) !== '0';
  } catch {
    return true;
  }
}

export function markStagedBootFailed(version, storage = globalThis.localStorage) {
  try {
    const existing = storage?.getItem?.(STAGED_BAD_VERSION_KEY);
    if (!existing || isNewerSemver(existing, String(version))) {
      storage?.setItem?.(STAGED_BAD_VERSION_KEY, String(version));
    }
    storage?.removeItem?.(STAGED_BOOT_PENDING_KEY);
    storage?.removeItem?.(STAGED_BOOT_OK_KEY);
  } catch { /* ignore */ }
}

export function markStagedBootOk(version, storage = globalThis.localStorage) {
  try {
    storage?.setItem?.(STAGED_BOOT_OK_KEY, String(version));
    storage?.removeItem?.(STAGED_BOOT_PENDING_KEY);
    const bad = storage?.getItem?.(STAGED_BAD_VERSION_KEY);
    if (bad && isNewerSemver(bad, String(version))) {
      storage?.removeItem?.(STAGED_BAD_VERSION_KEY);
    }
  } catch { /* ignore */ }
}

export function monitorStagedBoot({
  version,
  storage = globalThis.localStorage,
  globalTarget = globalThis,
  isMounted = () => false,
  onRollback = () => {},
  pollIntervalMs = 250,
  timeoutMs = 5000,
}) {
  let settled = false;
  let pollTimer = null;
  let failTimer = null;
  const cleanup = () => {
    if (pollTimer !== null) clearInterval(pollTimer);
    if (failTimer !== null) clearTimeout(failTimer);
    pollTimer = null;
    failTimer = null;
    try {
      if (globalTarget && globalTarget.markStagedBootOk === finishOk) {
        delete globalTarget.markStagedBootOk;
      }
    } catch { /* ignore */ }
  };
  const finishOk = () => {
    if (settled) return;
    settled = true;
    cleanup();
    markStagedBootOk(version, storage);
  };
  const fail = () => {
    if (settled) return;
    settled = true;
    cleanup();
    markStagedBootFailed(version, storage);
    onRollback();
  };
  const cancel = () => {
    if (settled) return;
    settled = true;
    cleanup();
  };
  if (globalTarget) globalTarget.markStagedBootOk = finishOk;
  pollTimer = setInterval(() => {
    try {
      if (isMounted()) finishOk();
    } catch { /* ignore */ }
  }, pollIntervalMs);
  failTimer = setTimeout(fail, timeoutMs);
  return { fail, cancel };
}

export async function selectBootBundle({
  currentVersion,
  publicKeyHex,
  stage = createIdbBundleStage(),
  storage = globalThis.localStorage,
  cryptoObj = globalThis.crypto,
}) {
  const staged = await stage.read();
  if (!staged) return null;
  try {
    const bad = storage?.getItem?.(STAGED_BAD_VERSION_KEY);
    if (bad && !isNewerSemver(bad, staged.version)) {
      await stage.clear?.();
      return null;
    }
    const pending = storage?.getItem?.(STAGED_BOOT_PENDING_KEY);
    const ok = storage?.getItem?.(STAGED_BOOT_OK_KEY);
    if (pending === staged.version && ok !== staged.version) {
      await stage.clear?.();
      markStagedBootFailed(staged.version, storage);
      return null;
    }
  } catch { /* ignore */ }

  if (!(await verifyStagedBundle(staged, currentVersion, publicKeyHex, cryptoObj))) {
    await stage.clear?.();
    try {
      storage?.removeItem?.(STAGED_BOOT_PENDING_KEY);
      storage?.removeItem?.(STAGED_BOOT_OK_KEY);
    } catch { /* ignore */ }
    return null;
  }

  try {
    storage?.setItem?.(STAGED_BOOT_PENDING_KEY, staged.version);
    storage?.removeItem?.(STAGED_BOOT_OK_KEY);
  } catch { /* ignore */ }
  return staged;
}

export function parseStableSemver(raw) {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim().replace(/^v/, '');
  const parts = trimmed.split('.');
  if (parts.length !== 3) return null;
  const nums = parts.map((p) => (/^\d+$/.test(p) ? Number(p) : NaN));
  return nums.every((n) => Number.isSafeInteger(n)) ? nums : null;
}

export function isNewerSemver(current, candidate) {
  const cur = parseStableSemver(current);
  const cand = parseStableSemver(candidate);
  if (!cur || !cand) return false;
  for (let i = 0; i < 3; i++) {
    if (cand[i] !== cur[i]) return cand[i] > cur[i];
  }
  return false;
}

export function isAllowedConsoleUrl(url, allowedPrefixes) {
  if (typeof url !== 'string' || !url.startsWith('https://') || url.length > 1024) return false;
  if (url.includes('@') || url.includes('?') || url.includes('#')) return false;
  return allowedPrefixes.some((prefix) => {
    if (!prefix) return false;
    if (!url.startsWith(prefix)) return false;
    const rest = url.slice(prefix.length);
    return rest === '' || rest.startsWith('/');
  });
}

function decodeHex(hex, expectedBytes) {
  if (typeof hex !== 'string') return null;
  const trimmed = hex.trim();
  if (trimmed.length !== expectedBytes * 2 || !/^[0-9a-fA-F]+$/.test(trimmed)) return null;
  const out = new Uint8Array(expectedBytes);
  for (let i = 0; i < expectedBytes; i++) {
    out[i] = parseInt(trimmed.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

export function assetSignaturePayload(version, platform, sha256Hex) {
  return `noyce-update-asset:v1\n${version}\n${platform}\n${String(sha256Hex ?? '').trim().toLowerCase()}`;
}

export async function verifyAssetSignature(
  { version, platform, sha256, assetSignature },
  publicKeyHex,
  cryptoObj = globalThis.crypto,
) {
  if (assetSignature === undefined || assetSignature === null) return 'missing';
  if (typeof assetSignature !== 'string' || !cryptoObj?.subtle) return 'invalid';
  const sigBytes = decodeHex(assetSignature, 64);
  const keyBytes = decodeHex(publicKeyHex, 32);
  if (!sigBytes || !keyBytes) return 'invalid';
  try {
    const key = await cryptoObj.subtle.importKey('raw', keyBytes, { name: 'Ed25519' }, false, ['verify']);
    const payload = new TextEncoder().encode(assetSignaturePayload(version, platform, sha256));
    const ok = await cryptoObj.subtle.verify('Ed25519', key, sigBytes, payload);
    return ok ? 'valid' : 'invalid';
  } catch {
    return 'invalid';
  }
}

export async function verifyBundleBytes(bytes, expectedSha256Hex, signatureHex, publicKeyHex, cryptoObj = globalThis.crypto) {
  if (!cryptoObj?.subtle) return false;
  const expectedHash = decodeHex(expectedSha256Hex, 32);
  const sigBytes = decodeHex(signatureHex, 64);
  const keyBytes = decodeHex(publicKeyHex, 32);
  if (!expectedHash || !sigBytes || !keyBytes) return false;
  try {
    const digest = new Uint8Array(await cryptoObj.subtle.digest('SHA-256', bytes));
    if (digest.length !== expectedHash.length || digest.some((b, i) => b !== expectedHash[i])) return false;
    const key = await cryptoObj.subtle.importKey('raw', keyBytes, { name: 'Ed25519' }, false, ['verify']);
    return await cryptoObj.subtle.verify('Ed25519', key, sigBytes, bytes);
  } catch {
    return false;
  }
}

export async function verifyStagedBundle(staged, currentVersion, publicKeyHex, cryptoObj = globalThis.crypto) {
  if (!staged || typeof staged.version !== 'string' || typeof staged.js !== 'string' || !staged.js || typeof staged.css !== 'string') return false;
  if (!isNewerSemver(currentVersion, staged.version)) return false;
  if (!staged.rawBytes || !ArrayBuffer.isView(staged.rawBytes)) return false;
  const bytes = staged.rawBytes instanceof Uint8Array
    ? staged.rawBytes
    : new Uint8Array(staged.rawBytes.buffer, staged.rawBytes.byteOffset, staged.rawBytes.byteLength);
  const ok = await verifyBundleBytes(bytes, staged.sha256, staged.signature, publicKeyHex, cryptoObj);
  if (!ok) return false;
  const assetSigStatus = await verifyAssetSignature({
    version: staged.version,
    platform: 'android-console',
    sha256: staged.sha256,
    assetSignature: staged.asset_signature,
  }, publicKeyHex, cryptoObj);
  if (assetSigStatus === 'invalid') return false;
  if (assetSigStatus === 'missing') {
    console.warn('[noyce-mobile] staged android-console bundle is missing asset_signature; allowing for backward compatibility');
  }
  try {
    const payload = JSON.parse(new TextDecoder().decode(bytes));
    return payload?.version === staged.version && payload?.js === staged.js && payload?.css === staged.css;
  } catch {
    return false;
  }
}

export function createIdbBundleStage(idb = globalThis.indexedDB) {
  const open = () => new Promise((resolve, reject) => {
    if (!idb) return reject(new Error('IndexedDB unavailable'));
    const req = idb.open(BUNDLE_DB, 1);
    req.onupgradeneeded = () => {
      if (!req.result.objectStoreNames.contains(BUNDLE_STORE)) req.result.createObjectStore(BUNDLE_STORE);
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
  return {
    async read() {
      try {
        const db = await open();
        return await new Promise((resolve) => {
          const tx = db.transaction(BUNDLE_STORE, 'readonly');
          const req = tx.objectStore(BUNDLE_STORE).get(BUNDLE_KEY);
          req.onsuccess = () => resolve(req.result ?? null);
          req.onerror = () => resolve(null);
        });
      } catch {
        return null;
      }
    },
    async write(bundle) {
      const db = await open();
      await new Promise((resolve, reject) => {
        const tx = db.transaction(BUNDLE_STORE, 'readwrite');
        tx.objectStore(BUNDLE_STORE).put(bundle, BUNDLE_KEY);
        tx.oncomplete = () => resolve();
        tx.onerror = () => reject(tx.error);
        tx.onabort = () => reject(tx.error);
      });
    },
    async clear() {
      try {
        const db = await open();
        await new Promise((resolve, reject) => {
          const tx = db.transaction(BUNDLE_STORE, 'readwrite');
          tx.objectStore(BUNDLE_STORE).delete(BUNDLE_KEY);
          tx.oncomplete = () => resolve();
          tx.onerror = () => reject(tx.error);
          tx.onabort = () => reject(tx.error);
        });
      } catch { /* ignore */ }
    },
  };
}

export async function refreshConsoleBundle({
  currentVersion,
  publicKeyHex,
  enabled = isPhoneAutoUpdateEnabled(),
  manifestUrl = 'https://noyce.dev/downloads/latest.json',
  allowedOrigins = ['https://noyce.dev'],
  fetchFn = globalThis.fetch,
  cryptoObj = globalThis.crypto,
  stage = createIdbBundleStage(),
  storage = globalThis.localStorage,
}) {
  if (!enabled || !publicKeyHex || !fetchFn || typeof navigator !== 'undefined' && navigator.onLine === false) return false;
  try {
    const manifestRes = await fetchFn(manifestUrl, { cache: 'no-store' });
    if (!manifestRes.ok) return false;
    const manifestBytes = new Uint8Array(await manifestRes.arrayBuffer());
    if (manifestBytes.byteLength > MAX_MANIFEST_BYTES) return false;
    const manifest = JSON.parse(new TextDecoder().decode(manifestBytes));
    const asset = manifest?.platforms?.['android-console'];
    if (!asset || !isNewerSemver(currentVersion, manifest.version)) return false;
    try {
      const bad = storage?.getItem?.(STAGED_BAD_VERSION_KEY);
      if (bad && !isNewerSemver(bad, manifest.version)) return false;
    } catch { /* ignore */ }
    if (!isAllowedConsoleUrl(asset.url, allowedOrigins)) return false;

    const existing = await stage.read();
    if (existing?.version && !isNewerSemver(existing.version, manifest.version)) return false;

    const assetSigStatus = await verifyAssetSignature({
      version: manifest.version,
      platform: 'android-console',
      sha256: asset.sha256,
      assetSignature: asset.asset_signature,
    }, publicKeyHex, cryptoObj);
    if (assetSigStatus === 'invalid') return false;
    if (assetSigStatus === 'missing') {
      console.warn('[noyce-mobile] android-console asset is missing asset_signature; allowing for backward compatibility');
    }

    const assetRes = await fetchFn(asset.url, { cache: 'no-store' });
    if (!assetRes.ok) return false;
    const bytes = new Uint8Array(await assetRes.arrayBuffer());
    if (bytes.byteLength === 0 || bytes.byteLength > MAX_BUNDLE_BYTES) return false;

    const ok = await verifyBundleBytes(bytes, asset.sha256, asset.signature, publicKeyHex, cryptoObj);
    if (!ok) return false;

    const payload = JSON.parse(new TextDecoder().decode(bytes));
    if (typeof payload?.version !== 'string' || payload.version !== manifest.version) return false;
    if (typeof payload?.js !== 'string' || !payload.js || typeof payload?.css !== 'string') return false;
    await stage.write({
      version: payload.version,
      js: payload.js,
      css: payload.css,
      rawBytes: bytes,
      sha256: asset.sha256,
      signature: asset.signature,
      asset_signature: asset.asset_signature ?? null,
      stagedAt: Date.now(),
    });
    try {
      storage?.removeItem?.(STAGED_BOOT_PENDING_KEY);
      storage?.removeItem?.(STAGED_BOOT_OK_KEY);
    } catch { /* ignore */ }
    return true;
  } catch {
    return false;
  }
}
