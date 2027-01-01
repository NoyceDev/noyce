// A real Electron run of the overlay against a stand-in daemon: the layers open see-through,
// above everything and without taking focus, their pages run, and Stop reaches the daemon.
// NOYCE_OVERLAY_HOLD_MS keeps it on screen that long, to look at it.
const { app, BrowserWindow, screen } = require('electron');
const { createServer } = require('node:http');
const { desktopOverlay, followDesktop, openLayer, STOP_ADDRESS } = require('../dist/desktop-overlay.js');

app.setPath('userData', process.argv.at(-1));
const timeout = setTimeout(() => { console.error('The overlay test timed out'); app.exit(1); }, 20000 + Number(process.env.NOYCE_OVERLAY_HOLD_MS || 0));
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
async function until(check, what) {
  for (let i = 0; i < 150; i++) { if (await check()) return; await wait(40); }
  throw new Error(`Never happened: ${what}`);
}

app.whenReady().then(async () => {
  const display = screen.getPrimaryDisplay();
  const scale = process.platform === 'darwin' ? 1 : display.scaleFactor;
  const px = n => Math.round(n * scale);
  const status = {
    active: true, locked: true, chat: 'c1', agent: 'Claude', app: 'Settings', step: 'Press "Save"', op: 'invoke', pointer: true, seq: 3,
    window: { x: px(display.bounds.x + 160), y: px(display.bounds.y + 120), w: px(640), h: px(420) },
    target: { x: px(display.bounds.x + 400), y: px(display.bounds.y + 300), w: px(90), h: px(30) },
  };
  const commands = [];
  const server = createServer((request, response) => {
    if (request.headers.authorization !== 'Bearer secret') { response.writeHead(401).end(); return; }
    if (request.url === '/api/v1/desktop/stream') {
      response.writeHead(200, { 'Content-Type': 'text/event-stream' });
      response.write(`data: ${JSON.stringify(status)}\n\n`);
      return;
    }
    let body = '';
    request.on('data', chunk => { body += chunk; });
    request.on('end', () => { commands.push(JSON.parse(body)); response.writeHead(200, { 'Content-Type': 'application/json' }).end('{}'); });
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const url = `http://127.0.0.1:${server.address().port}/?token=secret`;
  const layers = [];
  const overlay = desktopOverlay({
    platform: process.platform, pid: process.pid, url: () => url, log: line => console.error(line),
    displayAt: () => display,
    open: (bounds, clickThrough) => { const layer = openLayer(BrowserWindow, bounds, clickThrough); layers.push(layer); return layer; },
  });
  const stop = followDesktop(() => url, it => overlay.update(it));
  await until(() => layers.length === 2 && layers.every(layer => !layer.webContents.isLoading() && layer.isVisible()), 'both layers shown');
  const [glow, pill] = layers;
  for (const layer of layers) {
    if (!layer.isAlwaysOnTop()) throw new Error('A layer is not above other windows');
    if (layer.isFocusable() || layer.isFocused()) throw new Error('A layer can take the focus');
  }
  const covers = glow.getBounds();
  // A display scaled by a fraction rounds to a pixel more.
  if (covers.width < display.bounds.width || covers.height < display.bounds.height || covers.width > display.bounds.width + 2 || covers.height > display.bounds.height + 2) throw new Error(`The glow does not cover the display: ${JSON.stringify(covers)} of ${JSON.stringify(display.bounds)}`);
  await until(() => glow.webContents.executeJavaScript(`document.getElementById('glow').classList.contains('on') && document.getElementById('pointer').classList.contains('on')`), 'the glow and the pointer');
  const drawn = await glow.webContents.executeJavaScript(`({ frame: document.getElementById('frame').style.left, pointer: document.getElementById('pointer').style.transform })`);
  if (drawn.frame !== '160px' || drawn.pointer !== 'translate(445px, 315px)') throw new Error(`Drawn in the wrong place: ${JSON.stringify(drawn)}`);
  await until(() => pill.webContents.executeJavaScript(`document.getElementById('say').textContent`).then(text => text === 'Claude is using Settings: Press "Save"'), 'the pill text');
  await until(() => commands.some(command => command.type === 'desktop_overlay' && command.stop_area && command.pid === process.pid), 'where Stop is');
  if (process.env.NOYCE_OVERLAY_HOLD_MS) await wait(Number(process.env.NOYCE_OVERLAY_HOLD_MS));
  // Stop in the pill: the page goes nowhere, and the daemon is told.
  await pill.webContents.executeJavaScript(`document.getElementById('stop').click()`);
  await until(() => commands.some(command => command.type === 'desktop_stop'), 'Stop reaching the daemon');
  if (!pill.webContents.getURL().startsWith('data:')) throw new Error('Stop left the pill page');
  stop();
  overlay.close();
  if (!layers.every(layer => layer.isDestroyed())) throw new Error('The layers stayed after the run ended');
  console.log('PASS: the overlay in a real Electron window');
  clearTimeout(timeout);
  server.close();
  app.exit(0);
}).catch(error => { console.error(error); app.exit(1); });
