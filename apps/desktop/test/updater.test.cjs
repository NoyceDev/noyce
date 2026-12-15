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

function fakeChild(events) {
  const { EventEmitter } = require('node:events');
  const child = new EventEmitter();
  child.unrefCalls = 0;
  child.unref = () => { child.unrefCalls += 1; };
  setImmediate(() => events(child));
  return child;
}

test('launchVerifiedInstaller runs the Windows setup silently, detached, and relaunches Noyce', async () => {
  const calls = [];
  const ok = await launchVerifiedInstaller('C:\\Users\\test\\updates\\Noyce-Setup.exe', (cmd, args, opts) => {
    calls.push({ cmd, args, opts });
    return fakeChild(child => child.emit('spawn'));
  }, 'win32');
  assert.deepEqual(ok, { launched: true });
  assert.equal(calls.length, 1);
  assert.equal(calls[0].cmd, 'C:\\Users\\test\\updates\\Noyce-Setup.exe');
  assert.deepEqual(calls[0].args, ['/SILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/RELAUNCH']);
  assert.equal(calls[0].opts.detached, true);

  const failed = await launchVerifiedInstaller('C:\\bad\\Noyce-Setup.exe', () => {
    throw new Error('ENOENT');
  }, 'win32');
  assert.equal(failed.launched, false);
});

test('launchVerifiedInstaller waits for the asynchronous spawn error instead of reporting success', async () => {
  const result = await launchVerifiedInstaller('C:\\u\\Noyce-Setup.exe', () => fakeChild(child => {
    child.emit('error', Object.assign(new Error('spawn EPERM'), { code: 'EPERM' }));
  }), 'win32');
  assert.deepEqual(result, { launched: false, reason: 'the operating system refused to run the installer' });

  // An error after a confirmed start is absorbed rather than crashing the main process.
  let lateChild;
  const started = await launchVerifiedInstaller('C:\\u\\Noyce-Setup.exe', () => fakeChild(child => {
    lateChild = child;
    child.emit('spawn');
  }), 'win32');
  assert.deepEqual(started, { launched: true });
  assert.equal(lateChild.unrefCalls, 1);
  lateChild.emit('error', new Error('late'));

  // No confirmation at all ends in a clear failure, not a hang.
  const silent = await launchVerifiedInstaller('C:\\u\\Noyce-Setup.exe', () => fakeChild(() => {}), 'win32', 50);
  assert.equal(silent.launched, false);
});

test('launchVerifiedInstaller reports a real missing executable as not launched', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'noyce-updater-'));
  try {
    const missing = path.join(root, 'gone', 'Noyce-Setup.bin');
    const result = await launchVerifiedInstaller(missing, undefined, 'linux');
    assert.deepEqual(result, { launched: false, reason: 'the downloaded installer file is missing' });
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('launchVerifiedInstaller reports a file the OS will not run as not launched', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'noyce-updater-'));
  try {
    const notProgram = path.join(root, 'Noyce-Setup.bin');
    fs.writeFileSync(notProgram, 'not a program', { mode: 0o644 });
    const result = await launchVerifiedInstaller(notProgram, undefined, 'linux');
    assert.equal(result.launched, false);
    assert.ok(result.reason.length > 0);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('launchVerifiedInstaller confirms a real program that the OS started', async () => {
  const result = await launchVerifiedInstaller(process.execPath, undefined, 'linux');
  assert.deepEqual(result, { launched: true });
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
