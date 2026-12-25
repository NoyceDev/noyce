const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { readFileSync } = require('node:fs');
const { spawn } = require('node:child_process');
const { windowFolder } = require('./window-folder.cjs');
const { isStartPage, startPage } = require('../dist/start-page.js');

const failed = { is: 'failed', why: 'Noyce needs 1.2 GB <b>free</b>.', copy: 'December 25, 2026 at 2:03 PM' };

test('the window shows the start page, the failure and its buttons before there is a daemon', { timeout: 20000 }, async t => {
  const headless = process.platform === 'linux' && !process.env.DISPLAY && !process.env.WAYLAND_DISPLAY;
  const args = [...(process.platform === 'linux' ? ['--no-sandbox'] : []), ...(headless ? ['--ozone-platform=headless'] : []), path.join(__dirname, 'start-electron.cjs'), windowFolder(t)];
  const child = spawn(require('electron'), args, { windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
  let output = '';
  child.stdout.on('data', data => { output += data; });
  child.stderr.on('data', data => { output += data; });
  const code = await new Promise((resolve, reject) => { child.on('error', reject); child.on('exit', resolve); });
  assert.equal(code, 0, output);
  assert.match(output, /PASS: the start page/);
});

test('the start page fetches nothing, runs nothing and follows the theme', () => {
  for (const dark of [true, false]) {
    const html = decodeURIComponent(startPage(dark, failed));
    assert.doesNotMatch(html, /<script|<b>|https?:|\son\w+=/);
    assert.ok(html.includes('Noyce needs 1.2 GB &#60;b&#62;free&#60;/b&#62;.'));
    assert.match(html, /default-src 'none'/);
    assert.ok(html.includes(dark ? 'background:#000000' : 'background:#f6f6ec'));
  }
});

test('the request filter lets in the start page and no other data page', () => {
  assert.ok(isStartPage(startPage(true)) && isStartPage(startPage(false, failed)) && isStartPage(startPage(true, { is: 'updating' })));
  assert.ok(!isStartPage(`${startPage(true)}<p>more</p>`));
  assert.ok(!isStartPage('data:text/html,<h1>Noyce</h1>'));
});

test('a silent start shows no window, and an update check still ends with an error code', () => {
  const main = readFileSync(path.join(__dirname, '..', 'src', 'main.ts'), 'utf8');
  assert.match(main, /const silent = updateCheck \|\| process\.argv\.includes\('--background'\);/);
  assert.match(main, /silent \? connectDaemon\(\) : connectBehindStartPage\(/);
  assert.match(main, /if \(updateCheck\) \{ app\.exit\(1\); return; \}/);
});
