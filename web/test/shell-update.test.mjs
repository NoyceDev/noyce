import assert from 'node:assert/strict';
import { createHash, generateKeyPairSync, sign } from 'node:crypto';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import { createShellUpdate, describeShellUpdate } from '../app-ui/ui/shell-update.ts';

const { publicKey, privateKey } = generateKeyPairSync('ed25519');
const key = publicKey.export({ format: 'der', type: 'spki' }).subarray(-32).toString('hex');
const url = 'https://github.com/NoyceDev/noyce/releases/download/v2.5.3/noyce-android-2.5.3.apk';

function phone({ version = '2.5.3', platform = 'android', plugin = {}, isOn = () => true } = {}) {
  const sha256 = createHash('sha256').update('apk').digest('hex');
  const asset_signature = sign(null, Buffer.from(`noyce-update-asset:v1\n${version}\n${platform}\n${sha256}`), privateKey).toString('hex');
  const calls = [];
  const updater = createShellUpdate(
    { info: async () => ({ version: '2.5.2', key }), download: async (what) => { calls.push(what); }, install: async () => ({}), allow: async () => ({ allowed: true }), ...plugin },
    { isOn, changed: () => {}, fetchFn: async () => ({ ok: true, json: async () => ({ version, platforms: { android: { url, sha256, asset_signature } } }) }) },
  );
  return { updater, calls };
}

test('a newer signed app is downloaded and waits for the person', async () => {
  const { updater, calls } = phone();
  assert.equal((await updater.check()).state, 'ready');
  assert.equal(calls.length, 1);
  assert.equal(describeShellUpdate(updater.status).action.label, 'Install');
});

test('the same version, a switch that is off, and being offline stay quiet', async () => {
  for (const version of ['2.5.2', '2.4.9', '1.9.9', 'next']) assert.equal((await phone({ version }).updater.check()).state, 'idle');
  assert.equal((await phone({ version: '2.10.0' }).updater.check()).state, 'ready');
  const off = phone({ isOn: () => false });
  assert.equal((await off.updater.check()).state, 'idle');
  assert.equal(off.calls.length, 0);
  const offline = phone({ plugin: { info: async () => { throw new Error('offline'); } } });
  assert.equal((await offline.updater.check()).state, 'idle');
  assert.equal((await offline.updater.check({ manual: true })).error, 'offline');
});

test('an app signed for another platform or with another key is never downloaded', async () => {
  const other = generateKeyPairSync('ed25519').publicKey.export({ format: 'der', type: 'spki' }).subarray(-32).toString('hex');
  for (const wrong of [{ platform: 'win32-x64' }, ...[other, ''].map((it) => ({ plugin: { info: async () => ({ version: '2.5.2', key: it }) } }))]) {
    const { updater, calls } = phone(wrong);
    const status = await updater.check({ manual: true });
    assert.equal(status.state, 'error');
    assert.match(status.error, /could not be verified/);
    assert.equal(calls.length, 0);
  }
});

test('Android asks once for permission, and coming back with it on goes on installing', async () => {
  let allowed = false;
  const { updater } = phone({ plugin: { install: async () => (allowed ? {} : { needs: 'allow' }), allow: async () => ({ allowed }) } });
  await updater.check();
  assert.equal((await updater.install()).state, 'allow');
  assert.match(describeShellUpdate(updater.status).text, /Allow from this source/);
  assert.match((await updater.allow()).error, /still off/);
  allowed = true;
  assert.equal((await updater.allow()).state, 'installing');
});

test('closing Android\'s installer leaves the update ready, with the reason', async () => {
  const { updater } = phone({ plugin: { install: async () => { throw new Error("You closed Android's installer. Nothing was changed."); } } });
  await updater.check();
  const status = await updater.install();
  assert.equal(status.state, 'ready');
  assert.match(describeShellUpdate(status).error, /Nothing was changed/);
});

test('the offline cache never answers for the list of updates', () => {
  const on = {};
  const self = { location: { origin: 'https://noyce.dev' }, addEventListener: (name, run) => { on[name] = run; } };
  vm.runInNewContext(readFileSync(new URL('../public/sw.js', import.meta.url), 'utf8'), { self, URL, caches: { match: async () => 'old' }, fetch: async () => ({}) });
  const kept = (path, cache) => { let answered = false; on.fetch({ request: { method: 'GET', url: `https://noyce.dev${path}`, mode: 'cors', cache }, respondWith: () => { answered = true; } }); return answered; };
  assert.equal(kept('/downloads/latest.json', 'no-store'), false);
  assert.equal(kept('/_next/static/app.js', 'default'), true);
});
