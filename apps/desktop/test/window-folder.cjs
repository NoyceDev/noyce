const { mkdtempSync, rmSync } = require('node:fs');
const { tmpdir } = require('node:os');
const path = require('node:path');

/** A folder for the test window's own files, removed after test `t`: the window writes to it until it has ended. */
module.exports.windowFolder = t => {
  const folder = mkdtempSync(path.join(tmpdir(), 'noyce-electron-test-'));
  t.after(() => { try { rmSync(folder, { recursive: true, force: true, maxRetries: 20, retryDelay: 200 }); } catch { /* a helper process still holds it */ } });
  return folder;
};
