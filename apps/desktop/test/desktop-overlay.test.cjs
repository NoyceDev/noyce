const test = require('node:test');
const assert = require('node:assert/strict');
const http = require('node:http');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { windowFolder } = require('./window-folder.cjs');
const { desktopOverlay, followDesktop, glowPage, OVER_PILL, parseStatus, pillPage, pillPlace, pillText, STOP_ADDRESS, takeEvents, tellDaemon, toPixels, toPoints } = require('../dist/desktop-overlay.js');

const status = { active: true, locked: true, chat: 'c1', agent: 'Claude', app: 'Settings', window: { x: 200, y: 100, w: 800, h: 600 }, step: 'Press "Save"', target: { x: 300, y: 200, w: 80, h: 30 }, op: 'invoke', pointer: true, seq: 7 };

test('a status is read, and anything else is not one', () => {
  assert.deepEqual(parseStatus(JSON.stringify(status)), status);
  assert.equal(parseStatus('not json'), null);
  assert.equal(parseStatus('{"agent":"Claude"}'), null);
  const bare = parseStatus('{"active":false,"window":{"x":1},"target":"there"}');
  assert.equal(bare.window, null);
  assert.equal(bare.target, null);
  assert.equal(bare.pointer, true);
});

test('a stream is cut into whole events, whatever the pieces it arrives in', () => {
  const first = takeEvents('data: {"a":1}\n\n: keep-alive\n\ndata: {"b"');
  assert.deepEqual(first.events, ['{"a":1}']);
  const second = takeEvents(`${first.rest}:2}\r\n\r\n`);
  assert.deepEqual(second.events, ['{"b":2}']);
  assert.equal(second.rest, '');
});

test('the daemon counts real pixels on Windows and Linux, and points on macOS', () => {
  const box = { x: 300, y: 150, w: 90, h: 45 };
  assert.deepEqual(toPoints(box, 'win32', 1.5), { x: 200, y: 100, w: 60, h: 30 });
  assert.deepEqual(toPixels({ x: 200, y: 100, w: 60, h: 30 }, 'linux', 1.5), box);
  assert.deepEqual(toPoints(box, 'darwin', 2), box);
  assert.deepEqual(toPixels(box, 'darwin', 2), box);
  assert.deepEqual(toPoints(box, 'win32', 1), box);
});

test('the pill says who uses what, and sits at the top centre', () => {
  assert.equal(pillText(status), 'Claude is using Settings: Press "Save"');
  assert.equal(pillText({ agent: '', app: '', step: '', locked: false }), 'An agent is using an app');
  assert.ok(pillText({ ...status, step: 'x'.repeat(400) }).length <= 160);
  assert.deepEqual(pillPlace({ x: 0, y: 0, width: 1920, height: 1040 }), { x: 680, y: 14, width: 560, height: 48 });
  assert.equal(pillPlace({ x: 0, y: 0, width: 400, height: 700 }).width, 352);
});

test('the overlay pages load nothing from anywhere and keep still when asked', () => {
  for (const html of [glowPage(), pillPage()].map(decodeURIComponent)) {
    assert.doesNotMatch(html, /https?:|\son\w+=|<img|<link/);
    assert.match(html, /default-src 'none'/);
    assert.match(html, /prefers-reduced-motion:reduce/);
  }
  assert.ok(decodeURIComponent(pillPage()).includes(`href="${STOP_ADDRESS}"`));
});

function daemon(t, onCommand) {
  const streams = new Set();
  const server = http.createServer((request, response) => {
    if (request.headers.authorization !== 'Bearer secret') { response.writeHead(401).end(); return; }
    if (request.url === '/api/v1/desktop/stream') {
      response.writeHead(200, { 'Content-Type': 'text/event-stream' });
      streams.add(response);
      response.write(`data: ${JSON.stringify(status)}\n\n`);
      return;
    }
    let body = '';
    request.on('data', chunk => { body += chunk; });
    request.on('end', () => { onCommand(JSON.parse(body)); response.writeHead(200, { 'Content-Type': 'application/json' }).end('{}'); });
  });
  t.after(() => { for (const stream of streams) stream.destroy(); server.close(); });
  return new Promise(resolve => server.listen(0, '127.0.0.1', () => resolve({ url: `http://127.0.0.1:${server.address().port}/?token=secret`, streams })));
}

test('the stream is followed, and a daemon that goes away clears the screen', { timeout: 10000 }, async t => {
  const { url, streams } = await daemon(t, () => {});
  const seen = [];
  const stop = followDesktop(() => url, it => seen.push(it), 50);
  t.after(stop);
  const until = async check => { for (let i = 0; i < 200 && !check(); i++) await new Promise(resolve => setTimeout(resolve, 10)); assert.ok(check(), JSON.stringify(seen)); };
  await until(() => seen.length === 1);
  assert.deepEqual(seen[0], status);
  for (const stream of streams) stream.destroy();
  await until(() => seen.includes(null));
  // And it comes back by itself.
  await until(() => seen.filter(Boolean).length === 2);
});

test('a stream that goes silent is given up and followed again', { timeout: 10000 }, async t => {
  const { url } = await daemon(t, () => {});
  const seen = [];
  const stop = followDesktop(() => url, it => seen.push(it), 50, 150);
  t.after(stop);
  // The fake daemon says one thing per call and then nothing, with the call left open.
  for (let i = 0; i < 300 && seen.filter(Boolean).length < 2; i++) await new Promise(resolve => setTimeout(resolve, 10));
  assert.ok(seen.includes(null) && seen.filter(Boolean).length >= 2, JSON.stringify(seen));
});

test('a command reaches the daemon with its token, and a wrong address is only a no', async t => {
  const got = [];
  const { url } = await daemon(t, command => got.push(command));
  assert.equal(await tellDaemon(url, { type: 'desktop_stop' }), true);
  assert.deepEqual(got, [{ type: 'desktop_stop' }]);
  assert.equal(await tellDaemon(url.replace('secret', 'wrong'), { type: 'desktop_stop' }), false);
  assert.equal(await tellDaemon('', { type: 'desktop_stop' }), false);
});

function fakeWindow(bounds, clickThrough, opened) {
  const handlers = {};
  const layer = {
    bounds, clickThrough, ran: [], loaded: '', gone: false, place: undefined, ignores: [],
    setIgnoreMouseEvents: (ignore, options) => { layer.ignores.push([ignore, options]); },
    say: title => handlers['page-title-updated']({}, title),
    isDestroyed: () => layer.gone,
    destroy: () => { layer.gone = true; },
    getBounds: () => bounds,
    loadURL: async address => { layer.loaded = address; },
    navigate: address => { let stopped = false; handlers['will-navigate']({ preventDefault: () => { stopped = true; } }, address); return stopped; },
    webContents: {
      isLoading: () => false,
      once: () => {},
      on: (name, handler) => { handlers[name] = handler; },
      setWindowOpenHandler: () => {},
      executeJavaScript: async code => { layer.ran.push(code); return layer.place; },
    },
  };
  opened.push(layer);
  return layer;
}

test('the overlay draws on the display of the app, tells the daemon where Stop is, and Stop stops', { timeout: 10000 }, async t => {
  const got = [];
  const { url } = await daemon(t, command => got.push(command));
  const opened = [];
  const display = { id: 2, scaleFactor: 1.5, bounds: { x: 100, y: 0, width: 1280, height: 720 }, workArea: { x: 100, y: 0, width: 1280, height: 680 } };
  const overlay = desktopOverlay({ platform: 'win32', pid: 4242, url: () => url, log: () => {}, displayAt: () => display, open: (bounds, clickThrough) => fakeWindow(bounds, clickThrough, opened) });
  const until = async check => { for (let i = 0; i < 200 && !check(); i++) await new Promise(resolve => setTimeout(resolve, 10)); assert.ok(check(), JSON.stringify(got)); };

  overlay.update(status);
  const [glow, pill] = opened;
  assert.deepEqual(glow.bounds, { x: 100, y: 0, width: 1280, height: 720 });
  assert.equal(glow.clickThrough, true);
  assert.equal(pill.clickThrough, false);
  // Real pixels become points inside the layer: 300 / 1.5 - 100.
  const drawn = JSON.parse(glow.ran[0].slice(5, -1));
  assert.deepEqual(drawn.target, { x: 100, y: 133, w: 53, h: 20 });
  assert.equal(drawn.locked, true);
  assert.match(pill.ran[0], /Claude is using Settings/);
  await until(() => got.length === 1);
  assert.deepEqual(got[0], { type: 'desktop_overlay', stop_area: { x: 690, y: 21, w: 840, h: 72 }, pid: 4242 });

  // Clicks beside the pill go to the app below; on the pill they are the pill's.
  assert.deepEqual(pill.ignores, [[true, { forward: true }]]);
  pill.say(OVER_PILL);
  pill.say('Noyce');
  assert.deepEqual(pill.ignores.slice(1), [[false, { forward: true }], [true, { forward: true }]]);

  // The same place is not told twice, and the pill's link is the only address it follows.
  overlay.update({ ...status, seq: 8 });
  assert.equal(opened.length, 2);
  assert.equal(pill.navigate('https://example.com/'), true);
  await new Promise(resolve => setTimeout(resolve, 50));
  assert.equal(got.length, 1);
  assert.equal(pill.navigate(STOP_ADDRESS), true);
  await until(() => got.some(command => command.type === 'desktop_stop'));

  // The page says where the pill is in its window: that, not the whole window, is Stop's place.
  pill.place = [100, 6, 300, 36];
  overlay.update({ ...status, seq: 9 });
  await until(() => got.some(command => command.stop_area && command.stop_area.w === 450));
  assert.deepEqual(got.at(-1).stop_area, { x: 840, y: 30, w: 450, h: 54 });

  // Nobody has the screen: everything goes, and the daemon forgets where Stop was.
  overlay.update({ ...status, active: false });
  assert.ok(glow.gone && pill.gone);
  await until(() => got.some(command => command.type === 'desktop_overlay' && command.stop_area === null));
  overlay.update(null);
});

test('the overlay shows in real windows that stay above, take no focus, and Stop works', { timeout: 40000 }, async t => {
  // No display, no overlay: the daemon still stops with Esc.
  if (process.platform === 'linux' && !process.env.DISPLAY && !process.env.WAYLAND_DISPLAY) { t.skip('needs a display'); return; }
  const args = [...(process.platform === 'linux' ? ['--no-sandbox'] : []), path.join(__dirname, 'overlay-electron.cjs'), windowFolder(t)];
  const child = spawn(require('electron'), args, { windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
  let output = '';
  child.stdout.on('data', data => { output += data; });
  child.stderr.on('data', data => { output += data; });
  const code = await new Promise((resolve, reject) => { child.on('error', reject); child.on('exit', resolve); });
  assert.equal(code, 0, output);
  assert.match(output, /PASS: the overlay/);
});
