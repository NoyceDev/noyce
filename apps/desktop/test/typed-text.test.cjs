const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { mkdtempSync, rmSync } = require('node:fs');
const { tmpdir } = require('node:os');
const { spawn } = require('node:child_process');

/** Runs typed-electron.cjs until it has printed `word`, then kills it without letting it finish. */
function run(mode, folder, port, word) {
  const headless = process.platform === 'linux' && !process.env.DISPLAY && !process.env.WAYLAND_DISPLAY;
  const flags = [...(process.platform === 'linux' ? ['--no-sandbox'] : []), ...(headless ? ['--ozone-platform=headless'] : [])];
  return new Promise((resolve, reject) => {
    const child = spawn(require('electron'), [...flags, path.join(__dirname, 'typed-electron.cjs'), mode, folder, String(port)], { windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    let output = '';
    let found = null;
    const read = data => {
      output += data;
      found ??= new RegExp(`${word} (.+)`).exec(output);
      if (found) child.kill('SIGKILL');
    };
    child.stdout.on('data', read);
    child.stderr.on('data', read);
    child.on('error', reject);
    child.on('exit', () => (found ? resolve(found[1].trim()) : reject(new Error(output))));
  });
}

test('words typed a few seconds before the app is killed are still there', { timeout: 45000 }, async t => {
  const folder = mkdtempSync(path.join(tmpdir(), 'noyce-electron-test-'));
  t.after(() => { try { rmSync(folder, { recursive: true, force: true, maxRetries: 20, retryDelay: 200 }); } catch { /* a helper process still lets go of it */ } });
  const port = await run('write', folder, 0, 'TYPED');
  assert.equal(await run('read', folder, port, 'KEPT'), '"first last words"');
});
