'use strict';

const assert = require('node:assert/strict');
const { mkdirSync, mkdtempSync, readlinkSync, rmSync, writeFileSync, symlinkSync } = require('node:fs');
const { tmpdir } = require('node:os');
const path = require('node:path');
const test = require('node:test');
const { cliLinkPath, cliStatus, installCli, adminLinkScript, appleScriptString } = require('../dist/cli-path.js');

const posix = process.platform !== 'win32';

test('link locations per platform', () => {
  assert.equal(cliLinkPath('darwin', '/Users/a'), '/usr/local/bin/noyce');
  assert.equal(cliLinkPath('linux', '/home/a'), path.join('/home/a', '.local', 'bin', 'noyce'));
  assert.equal(cliLinkPath('win32', 'C:\\Users\\a'), null);
});

test('AppleScript strings escape quotes and backslashes', () => {
  assert.equal(appleScriptString('/Applications/My "Apps"\\x'), '"/Applications/My \\"Apps\\"\\\\x"');
  const script = adminLinkScript('/Applications/Noyce.app/Contents/Resources/bin/noyce', '/usr/local/bin/noyce');
  assert.match(script, /quoted form of "\/Applications\/Noyce.app\/Contents\/Resources\/bin\/noyce"/);
  assert.match(script, /with administrator privileges$/);
});

test('Windows is left to setup', async () => {
  assert.deepEqual(await cliStatus('win32', 'C:\\x', 'C:\\x\\noyce.exe'), { supported: false, installed: false, linkPath: '', other: null });
});

test('Linux: links ~/.local/bin/noyce, replaces a stale link, refuses a plain file', { skip: !posix }, async () => {
  const home = mkdtempSync(path.join(tmpdir(), 'noyce-cli-'));
  try {
    const binary = path.join(home, 'app', 'noyce');
    mkdirSync(path.dirname(binary)); writeFileSync(binary, '#!/bin/sh\n', { mode: 0o755 });
    const link = path.join(home, '.local', 'bin', 'noyce');
    assert.equal((await cliStatus('linux', home, binary)).installed, false);
    assert.equal((await installCli('linux', home, binary)).installed, true);
    assert.equal(readlinkSync(link), binary);

    rmSync(link); symlinkSync(path.join(home, 'moved', 'noyce'), link);
    const stale = await cliStatus('linux', home, binary);
    assert.equal(stale.installed, false);
    assert.equal(stale.other, path.join(home, 'moved', 'noyce'));
    assert.equal((await installCli('linux', home, binary)).installed, true);

    rmSync(link); writeFileSync(link, 'someone else');
    await assert.rejects(installCli('linux', home, binary), /another program, not a link/);
  } finally { rmSync(home, { recursive: true, force: true }); }
});
