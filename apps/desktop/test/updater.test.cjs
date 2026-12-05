const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const { parseUpdateStatus, verifyStagedInstaller, launchVerifiedInstaller, installerArguments } = require('../dist/updater');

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

test('launchVerifiedInstaller runs the Windows setup silently, detached, and relaunches Noyce', () => {
  const calls = [];
  const ok = launchVerifiedInstaller('C:\\Users\\test\\updates\\Noyce-Setup.exe', (cmd, args, opts) => {
    calls.push({ cmd, args, opts });
    return { unref() {} };
  }, 'win32');
  assert.equal(ok, true);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].cmd, 'C:\\Users\\test\\updates\\Noyce-Setup.exe');
  assert.deepEqual(calls[0].args, ['/SILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/RELAUNCH']);
  assert.equal(calls[0].opts.detached, true);

  const failed = launchVerifiedInstaller('C:\\bad\\Noyce-Setup.exe', () => {
    throw new Error('ENOENT');
  }, 'win32');
  assert.equal(failed, false);
});

test('installerArguments passes setup switches only to a Windows .exe', () => {
  assert.deepEqual(installerArguments('C:\\u\\NOYCE-SETUP.EXE', 'win32'), ['/SILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/RELAUNCH']);
  assert.deepEqual(installerArguments('C:\\u\\Noyce.msi', 'win32'), []);
  assert.deepEqual(installerArguments('/tmp/Noyce-2.0.0-arm64.dmg', 'darwin'), []);
  assert.deepEqual(installerArguments('/tmp/noyce.deb', 'linux'), []);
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
