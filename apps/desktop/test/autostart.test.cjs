'use strict';

const assert = require('node:assert/strict');
const { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = require('node:fs');
const { tmpdir } = require('node:os');
const path = require('node:path');
const test = require('node:test');

test('parses Windows Registry Run and StartupApproved output cleanly', () => {
  const {
    isWindowsStartupApprovedDisabled,
    parseWindowsRegQueryValue,
    windowsAutostartCommand,
  } = require('../dist/autostart');

  const sampleRun = [
    '',
    'HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run',
    '    Noyce    REG_SZ    "C:\\Users\\Ada\\AppData\\Local\\Noyce\\desktop\\noyce-desktop.exe" --background',
    '',
  ].join('\r\n');
  assert.equal(
    parseWindowsRegQueryValue(sampleRun),
    '"C:\\Users\\Ada\\AppData\\Local\\Noyce\\desktop\\noyce-desktop.exe" --background',
  );
  assert.equal(
    windowsAutostartCommand('C:\\App\\noyce-desktop.exe'),
    '"C:\\App\\noyce-desktop.exe" --background',
  );

  const disabledApproved = '    Noyce    REG_BINARY    0300000012345678\r\n';
  const enabledApproved = '    Noyce    REG_BINARY    0200000000000000\r\n';
  assert.equal(isWindowsStartupApprovedDisabled(disabledApproved), true);
  assert.equal(isWindowsStartupApprovedDisabled(enabledApproved), false);
});

test('manages Linux desktop autostart files cleanly inside XDG_CONFIG_HOME', () => {
  const { getLoginItemEnabled, setLoginItemEnabled } = require('../dist/autostart');
  const root = mkdtempSync(path.join(tmpdir(), 'noyce-autostart-'));
  try {
    const env = { XDG_CONFIG_HOME: root };
    const noopAdapter = {
      getLoginItemSettings: () => ({ openAtLogin: false }),
      setLoginItemSettings: () => {},
    };
    assert.equal(getLoginItemEnabled(noopAdapter, 'linux', env, root), false);
    assert.equal(
      setLoginItemEnabled(true, noopAdapter, '/opt/noyce/noyce-desktop', 'linux', env, root),
      true,
    );
    const entry = readFileSync(path.join(root, 'autostart', 'noyce.desktop'), 'utf8');
    assert.match(entry, /Exec="\/opt\/noyce\/noyce-desktop" --background/);
    assert.equal(
      setLoginItemEnabled(false, noopAdapter, '/opt/noyce/noyce-desktop', 'linux', env, root),
      false,
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('moves an older Linux autostart file to noyce.desktop and keeps the on/off choice', () => {
  const { getLoginItemEnabled, linuxDesktopFilePath } = require('../dist/autostart');
  const root = mkdtempSync(path.join(tmpdir(), 'noyce-autostart-'));
  try {
    const env = { XDG_CONFIG_HOME: root };
    const adapter = { getLoginItemSettings: () => ({ openAtLogin: false }), setLoginItemSettings: () => {} };
    mkdirSync(path.join(root, 'autostart'), { recursive: true });
    const old = path.join(root, 'autostart', ['gnomcode', 'desktop'].join('.'));
    writeFileSync(old, '[Desktop Entry]\nType=Application\nExec="/x" --background\nX-GNOME-Autostart-enabled=false\n');
    assert.equal(getLoginItemEnabled(adapter, 'linux', env, root), false);
    assert.equal(existsSync(old), false);
    assert.equal(existsSync(linuxDesktopFilePath(env, root)), true);
    writeFileSync(old, '[Desktop Entry]\nType=Application\n');
    getLoginItemEnabled(adapter, 'linux', env, root);
    assert.equal(existsSync(old), false);
    assert.match(readFileSync(linuxDesktopFilePath(env, root), 'utf8'), /autostart-enabled=false/i);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('moves an older Windows Run value and its StartupApproved flag to the Noyce value', () => {
  const { migrateWindowsAutostart } = require('../dist/autostart');
  const oldName = ['Gnomcode'].join('');
  const calls = [];
  const run = (args) => {
    calls.push(args.join(' '));
    if (args[0] === 'query' && args[1].endsWith('CurrentVersion\\Run') && args[3] === oldName) return `    ${oldName}    REG_SZ    "C:\\App\\noyce-desktop.exe" --background\r\n`;
    if (args[0] === 'query' && args[1].endsWith('StartupApproved\\Run')) return `    ${oldName}    REG_BINARY    0300000012345678\r\n`;
    return '';
  };
  migrateWindowsAutostart(run);
  assert.ok(calls.some((c) => c.startsWith('add') && c.includes('/v Noyce /t REG_SZ /d "C:\\App\\noyce-desktop.exe" --background')));
  assert.ok(calls.some((c) => c.startsWith('add') && c.includes('/v Noyce /t REG_BINARY /d 0300000012345678')));
  assert.equal(calls.filter((c) => c.startsWith('delete') && c.includes(`/v ${oldName}`)).length, 2);
  const none = [];
  migrateWindowsAutostart((args) => { none.push(args[0]); throw new Error('absent'); });
  assert.deepEqual(none, ['query']);
});
