const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const { parseUpdateStatus, verifyStagedInstaller, helperArguments, startUpdateHelper } = require('../dist/updater');

test('verifyStagedInstaller accepts matching sha256 inside updates root and rejects tampering or traversal', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'noyce-updater-'));
  try {
    const versionDir = path.join(root, 'v0.9.5');
    fs.mkdirSync(versionDir, { recursive: true });
    const installer = path.join(versionDir, 'Noyce-Setup.exe');
    const bytes = Buffer.from('MZ-test-installer-bytes');
    fs.writeFileSync(installer, bytes);
    const sha256 = crypto.createHash('sha256').update(bytes).digest('hex');

    const status = parseUpdateStatus({
      state: 'ready',
      available_version: '0.9.5',
      downloaded_path: installer,
      sha256,
      auto_update_enabled: true,
    });
    assert.ok(status);
    assert.equal(verifyStagedInstaller(status, root), fs.realpathSync(installer));

    // Tampered hash -> fail open (null).
    assert.equal(verifyStagedInstaller({ ...status, sha256: '0'.repeat(64) }, root), null);

    // Path outside updatesRoot -> fail open (null).
    const outside = path.join(os.tmpdir(), 'outside-installer.exe');
    fs.writeFileSync(outside, bytes);
    assert.equal(verifyStagedInstaller({ ...status, downloaded_path: outside }, root), null);
    fs.unlinkSync(outside);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

const script = (code) => (_cmd, _args, opts) => require('node:child_process').spawn(process.execPath, ['-e', code], opts);

test('the helper gets the verified package, both versions and the app it replaces', () => {
  const status = parseUpdateStatus({ state: 'ready', available_version: '2.6.0', downloaded_path: '/u/a.zip', sha256: 'ab', needs: 'password' });
  assert.equal(status.needs, 'password');
  assert.deepEqual(helperArguments('/u/a.zip', status, '2.5.2', '/app/noyce', true),
    ['update-install', '--package', '/u/a.zip', '--sha256', 'ab', '--to', '2.6.0', '--from', '2.5.2', '--app-binary', '/app/noyce', '--quitting']);
  assert.ok(!helperArguments('/u/a.zip', status, '2.5.2', '/app/noyce', false).includes('--quitting'));
});

test('Noyce quits only after the helper says it is ready, and leaves it running', async () => {
  let child;
  const result = await startUpdateHelper('noyce', [], 10_000, (...args) => (child = script("setTimeout(() => console.log('ready'), 100); process.stdin.resume()")(...args)));
  assert.deepEqual(result, { launched: true });
  assert.equal(child.exitCode, null);
  child.kill();
});

test('a helper that refuses says why, and Noyce keeps running', async () => {
  assert.deepEqual(await startUpdateHelper('noyce', [], 10_000, script("console.log('there is not enough free disk space')")), { launched: false, reason: 'there is not enough free disk space' });
  assert.deepEqual(await startUpdateHelper('noyce', [], 10_000, script('')), { launched: false, reason: 'the update helper stopped' });
  assert.deepEqual(await startUpdateHelper('noyce', [], 300, script('setInterval(() => {}, 1000)')), { launched: false, reason: 'the update helper did not answer' });
});

test('a helper program that is missing is reported', async () => {
  const result = await startUpdateHelper(path.join(os.tmpdir(), 'no-such-noyce'), []);
  assert.deepEqual(result, { launched: false, reason: 'its helper program is missing' });
});

test('a launched installer is only ever one that passed verification', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'noyce-updater-'));
  try {
    const installer = path.join(root, 'Noyce-Setup.exe');
    fs.writeFileSync(installer, 'MZ-real');
    const sha256 = crypto.createHash('sha256').update('MZ-real').digest('hex');
    const status = { state: 'ready', available_version: '2.0.1', downloaded_path: installer, sha256, auto_update_enabled: true };
    // The switches never relax the checks: a swapped file is rejected before anything runs.
    fs.writeFileSync(installer, 'MZ-swapped');
    assert.equal(verifyStagedInstaller(status, root), null);
    // A file with a disallowed extension is rejected even when its hash matches.
    const script = path.join(root, 'setup.cmd');
    fs.writeFileSync(script, 'MZ-real');
    assert.equal(verifyStagedInstaller({ ...status, downloaded_path: script }, root), null);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
