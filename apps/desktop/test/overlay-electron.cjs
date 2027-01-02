// A real Electron run of the overlay against a stand-in daemon: the layers open see-through,
// above everything and without taking focus, their pages run, and Stop reaches the daemon. Then
// the question card: it shows without the screen, a choice reaches the daemon, and it goes.
// NOYCE_OVERLAY_HOLD_MS keeps it on screen that long, to look at it.
const { app, BrowserWindow, screen } = require('electron');
const { createServer } = require('node:http');
const { ASK_FAILED, ASK_GUARD_MS, ASK_HINT, askPlace, desktopOverlay, followDesktop, openLayer } = require('../dist/desktop-overlay.js');

app.setPath('userData', process.argv.at(-1));
// The layers come and go; the run ends when the test says so.
app.on('window-all-closed', () => {});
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
  const answers = [];
  let refuse = false;
  const server = createServer((request, response) => {
    if (request.headers.authorization !== 'Bearer secret') { response.writeHead(401).end(); return; }
    if (request.url === '/api/v1/desktop/stream') {
      response.writeHead(200, { 'Content-Type': 'text/event-stream' });
      response.write(`data: ${JSON.stringify(status)}\n\n`);
      return;
    }
    let body = '';
    request.on('data', chunk => { body += chunk; });
    request.on('end', () => {
      if (request.url.startsWith('/api/v1/approvals/')) { answers.push({ path: request.url, body: JSON.parse(body) }); response.writeHead(refuse ? 500 : 200, { 'Content-Type': 'application/json' }).end('{}'); return; }
      commands.push(JSON.parse(body));
      response.writeHead(200, { 'Content-Type': 'application/json' }).end('{}');
    });
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const url = `http://127.0.0.1:${server.address().port}/?token=secret`;
  const layers = [];
  // Stand-in keys: the test takes no key from the person at the computer.
  let pressed = null;
  // The shell's clock stands still until the test moves it, so "too soon" is never a matter of luck.
  let clock = 1000;
  const overlay = desktopOverlay({
    platform: process.platform, pid: process.pid, now: () => clock, url: () => url, log: line => console.error(line),
    keys: { register: (_key, press) => { pressed = press; return true; }, unregister: () => { pressed = null; } },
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
  // A display scaled by a fraction rounds to a pixel more. On X11 a window asked to cover the whole
  // display comes out one pixel short each way (seen under Xvfb): the glow's edge is wider than that.
  const short = process.platform === 'linux' ? 1 : 0;
  if (covers.width < display.bounds.width - short || covers.height < display.bounds.height - short || covers.width > display.bounds.width + 2 || covers.height > display.bounds.height + 2) throw new Error(`The glow does not cover the display: ${JSON.stringify(covers)} of ${JSON.stringify(display.bounds)}`);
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
  // The pill names the key that stops now: Esc while a list runs, the stop key between two lists.
  const keyShown = () => pill.webContents.executeJavaScript(`(() => { const key = document.querySelector('kbd'); return getComputedStyle(key).display === 'none' ? '' : key.textContent; })()`);
  if (await keyShown() !== 'Esc') throw new Error(`The pill shows ${await keyShown()} while a list runs`);
  overlay.update({ ...status, locked: false });
  const label = process.platform === 'darwin' ? 'Control+Option+Esc' : 'Ctrl+Alt+Esc';
  await until(async () => await keyShown() === label, 'the stop key in the pill');
  commands.length = 0;
  pressed();
  await until(() => commands.some(command => command.type === 'desktop_stop'), 'the stop key reaching the daemon');
  stop();
  overlay.close();
  if (pressed) throw new Error('The stop key stayed after the run ended');
  if (!layers.every(layer => layer.isDestroyed())) throw new Error('The layers stayed after the run ended');

  // The question card. Nobody has the screen: it shows alone, under the pill's place.
  const idle = { ...status, active: false, locked: false, window: null, target: null };
  const first = { id: 'app', header: 'Computer use', text: 'Claude Code wants to look at, click and type in <b id="planted">Photoshop</b> ("noyce.psd").', options: [
    { label: 'Just this once', description: 'For this one request.' }, { label: 'For 10 minutes', description: 'Then it asks again.' },
    { label: 'Always', description: 'Until you take it back in Settings. On a phone this gives 10 minutes.' }, { label: 'No', description: '' }] };
  const steps = { id: 'steps', header: 'Cannot be undone', text: 'Delete 3 layers.', options: [{ label: 'Allow', description: 'Only these steps, only now.' }, { label: 'No', description: '' }] };
  const inCard = (layer, code) => layer.webContents.executeJavaScript(code);
  const cardShown = async n => {
    await until(() => layers.length === n && !layers[n - 1].webContents.isLoading() && layers[n - 1].isVisible(), 'the question card shown');
    await until(() => inCard(layers[n - 1], `document.querySelector('main').classList.contains('shown')`), 'the question written');
    return layers[n - 1];
  };
  overlay.update({ ...idle, ask: { id: 'card 1', agent: 'Claude Code', questions: [first] } });
  const card = await cardShown(3);
  if (!card.isAlwaysOnTop() || card.isFocusable() || card.isFocused()) throw new Error('The question card is not above other windows, or can take the focus');
  const read = await inCard(card, `({ header: document.querySelector('h2').textContent, text: document.querySelector('section p').textContent, planted: !!document.getElementById('planted'),
    labels: [...document.querySelectorAll('a')].map(a => a.textContent), first: [...document.querySelectorAll('a.first')].map(a => a.textContent), said: [...document.querySelectorAll('small')].map(it => it.textContent),
    note: getComputedStyle(document.getElementById('note')).display, height: Math.ceil(document.querySelector('main').getBoundingClientRect().height), wide: document.documentElement.scrollWidth <= innerWidth })`);
  // What another app calls its window is text, never a part of the page.
  if (read.header !== 'Computer use' || read.text !== first.text || read.planted) throw new Error(`The question is not written as text: ${JSON.stringify(read)}`);
  if (read.labels.join('|') !== 'Just this once|For 10 minutes|Always|No' || read.first.join('|') !== 'Just this once' || read.said[2] !== first.options[2].description) throw new Error(`The options are wrong: ${JSON.stringify(read)}`);
  if (read.note !== 'none' || !read.wide) throw new Error(`The card says something it should not, or is too wide: ${JSON.stringify(read)}`);
  // The window is the card: as tall as it, under the pill's place.
  const at = askPlace(display.workArea, read.height);
  await until(() => Math.abs(card.getBounds().height - at.height) <= 1, `the card's height ${read.height}, not ${card.getBounds().height}`);
  if (Math.abs(card.getBounds().y - at.y) > 1 || Math.abs(card.getBounds().width - at.width) > 1) throw new Error(`The card is in the wrong place: ${JSON.stringify(card.getBounds())}, not ${JSON.stringify(at)}`);
  if (process.env.NOYCE_OVERLAY_HOLD_MS) await wait(Number(process.env.NOYCE_OVERLAY_HOLD_MS));
  // Answered in the chat or on the phone: `ask` goes, and the card with it.
  overlay.update(idle);
  if (!card.isDestroyed()) throw new Error('The question card stayed after the card was answered elsewhere');

  // Two questions: one choice each, then it is sent. The daemon refuses once.
  overlay.update({ ...idle, ask: { id: 'card 2', agent: 'Claude Code', questions: [first, steps] } });
  const both = await cardShown(4);
  const click = n => inCard(both, `document.querySelectorAll('a')[${n}].click()`);
  const state = () => inCard(both, `({ note: document.getElementById('note').textContent, busy: document.querySelector('main').classList.contains('busy'), picked: [...document.querySelectorAll('a.picked')].map(a => a.textContent) })`);
  if ((await state()).note !== ASK_HINT) throw new Error('A card with two questions does not say to answer both');
  // The card just came up: its options are dimmed and take no pointer, and a click that gets
  // to the shell all the same is not an answer.
  const options = () => inCard(both, `(() => { const it = getComputedStyle(document.querySelector('a')); return { wait: document.querySelector('main').classList.contains('wait'), pointer: it.pointerEvents, opacity: Number(it.opacity) }; })()`);
  const dimmed = await options();
  if (!dimmed.wait || dimmed.pointer !== 'none' || !(dimmed.opacity < 1)) throw new Error(`The options are not held back at first: ${JSON.stringify(dimmed)}`);
  await click(4);
  await click(2);
  await wait(150);
  if ((await state()).picked.length || answers.length) throw new Error('A click right after the card came up was taken');
  // The page gives them back by itself when the time is over.
  await until(async () => { const now = await options(); return !now.wait && now.pointer === 'auto' && now.opacity === 1; }, 'the options becoming normal');
  // Still nothing for the shell, whose time has not gone by; then it has.
  await click(2);
  await wait(150);
  if ((await state()).picked.length) throw new Error('The shell took a click before its own time was over');
  clock += ASK_GUARD_MS;
  await click(2);
  await until(async () => (await state()).picked.join('|') === 'Always', 'the first choice marked');
  await wait(150);
  if (answers.length) throw new Error('An answer was sent before every question had a choice');
  if (process.env.NOYCE_OVERLAY_HOLD_MS) await wait(Number(process.env.NOYCE_OVERLAY_HOLD_MS));
  refuse = true;
  await click(4);
  await until(async () => (await state()).note === ASK_FAILED, 'the card saying it could not send');
  const after = await state();
  if (after.busy || after.picked.join('|') !== 'Always|Allow') throw new Error(`The card cannot be used again: ${JSON.stringify(after)}`);
  const sent = JSON.stringify({ path: '/api/v1/approvals/card%202/answer', body: { answers: [{ question_id: 'app', values: ['Always'] }, { question_id: 'steps', values: ['Allow'] }] } });
  if (answers.length !== 1 || JSON.stringify(answers[0]) !== sent) throw new Error(`The wrong answer was sent: ${JSON.stringify(answers)}`);
  if (!both.webContents.getURL().startsWith('data:')) throw new Error('A choice left the card page');
  refuse = false;
  await click(4);
  await until(() => both.isDestroyed(), 'the card going once the daemon took the answer');
  if (answers.length !== 2 || JSON.stringify(answers[1]) !== sent) throw new Error(`The second answer is wrong: ${JSON.stringify(answers)}`);
  console.log('PASS: the overlay in a real Electron window');
  clearTimeout(timeout);
  server.close();
  app.exit(0);
}).catch(error => { console.error(error); app.exit(1); });
