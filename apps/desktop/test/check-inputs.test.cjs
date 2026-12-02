const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { inspectReleaseInputs } = require('../check-inputs.cjs');

test('packaging rejects a staged daemon different from the current release build', () => {
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),'gnomcode-stale-daemon-'));
  try {
    fs.mkdirSync(path.join(dir,'bin'));
    for (const file of ['LICENSE','THIRD_PARTY_NOTICES.html','DESKTOP_THIRD_PARTY_NOTICES.html','ELECTRON_LICENSE.txt','CHROMIUM_LICENSES.html',path.join('bin','gnomcode.exe')]) fs.writeFileSync(path.join(dir,file),'old');
    const built=path.join(dir,'built.exe');
    fs.writeFileSync(built,'new');
    assert.ok(inspectReleaseInputs(dir,'1.4.1','1.4.1','win32',built).some(error => /stale/i.test(error)));
    fs.copyFileSync(built,path.join(dir,'bin','gnomcode.exe'));
    assert.deepEqual(inspectReleaseInputs(dir,'1.4.1','1.4.1','win32',built),[]);
  } finally { fs.rmSync(dir,{recursive:true,force:true}); }
});

test('packaging rejects missing, empty or version-mismatched release inputs', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'gnomcode-inputs-'));
  try {
    assert.ok(inspectReleaseInputs(dir, '0.9.0', '0.9.0', 'win32').length > 0);
    fs.mkdirSync(path.join(dir, 'bin'));
    for (const file of ['LICENSE', 'THIRD_PARTY_NOTICES.html', 'DESKTOP_THIRD_PARTY_NOTICES.html', 'ELECTRON_LICENSE.txt', 'CHROMIUM_LICENSES.html', path.join('bin', 'gnomcode.exe')]) fs.writeFileSync(path.join(dir, file), '');
    assert.ok(inspectReleaseInputs(dir, '0.9.0', '0.9.0', 'win32').length > 0);
    for (const file of ['LICENSE', 'THIRD_PARTY_NOTICES.html', 'DESKTOP_THIRD_PARTY_NOTICES.html', 'ELECTRON_LICENSE.txt', 'CHROMIUM_LICENSES.html', path.join('bin', 'gnomcode.exe')]) fs.writeFileSync(path.join(dir, file), 'test');
    assert.ok(inspectReleaseInputs(dir, '0.9.0', '1.5.3', 'win32').length > 0);
    assert.deepEqual(inspectReleaseInputs(dir, '0.9.0', '0.9.0', 'win32'), []);
  } finally { fs.rmSync(dir, {recursive: true, force: true}); }
});

test('packaging requires Electron, Chromium and desktop dependency notices', () => {
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),'gnomcode-desktop-licenses-'));
  try {
    fs.mkdirSync(path.join(dir,'bin'));
    for (const file of ['LICENSE','THIRD_PARTY_NOTICES.html',path.join('bin','gnomcode.exe')]) fs.writeFileSync(path.join(dir,file),'test');
    assert.ok(inspectReleaseInputs(dir,'0.9.0','0.9.0','win32').length > 0);
  } finally { fs.rmSync(dir,{recursive:true,force:true}); }
});

test('packaging refuses a draft license even when all files are present', () => {
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),'gnomcode-draft-license-'));
  try {
    fs.mkdirSync(path.join(dir,'bin'));
    for (const file of ['LICENSE','THIRD_PARTY_NOTICES.html','DESKTOP_THIRD_PARTY_NOTICES.html','ELECTRON_LICENSE.txt','CHROMIUM_LICENSES.html',path.join('bin','gnomcode.exe')]) fs.writeFileSync(path.join(dir,file),'test');
    fs.writeFileSync(path.join(dir,'LICENSE'),'DRAFT: not approved for release');
    assert.ok(inspectReleaseInputs(dir,'0.9.0','0.9.0','win32').length > 0);
  } finally { fs.rmSync(dir,{recursive:true,force:true}); }
});
