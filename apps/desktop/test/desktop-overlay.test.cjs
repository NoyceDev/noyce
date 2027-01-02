const test = require('node:test');
const assert = require('node:assert/strict');
const http = require('node:http');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { windowFolder } = require('./window-folder.cjs');
const { answerAsk, ASK_FAILED, ASK_GUARD_MS, ASK_HINT, askAnswers, askWait, askPage, askPlace, desktopOverlay, followDesktop, glowPage, OVER_PILL, parseAsk, parseStatus, PICK_ADDRESS, pillPage, pillPlace, pillText, STOP_ADDRESS, STOP_KEY, stopKeyLabel, stopKeyStep, takeEvents, tellDaemon, toPixels, toPoints } = require('../dist/desktop-overlay.js');

const status = { active: true, locked: true, chat: 'c1', agent: 'Claude', app: 'Settings', window: { x: 200, y: 100, w: 800, h: 600 }, step: 'Press "Save"', target: { x: 300, y: 200, w: 80, h: 30 }, op: 'invoke', pointer: true, seq: 7, ask: null };
const appQuestion = { id: 'app', header: 'Computer use', text: 'Claude Code wants to look at, click and type in Photoshop ("noyce.psd").', options: [
  { label: 'Just this once', description: 'For this one request.' }, { label: 'For 10 minutes', description: 'Then it asks again.' },
  { label: 'Always', description: 'Until you take it back in Settings. On a phone this gives 10 minutes.' }, { label: 'No', description: '' }] };
const stepsQuestion = { id: 'steps', header: 'Cannot be undone', text: 'Delete 3 layers.', options: [{ label: 'Allow', description: 'Only these steps, only now.' }, { label: 'No', description: '' }] };
const ask = { id: 'card 1', agent: 'Claude Code', questions: [appQuestion] };
const askBoth = { id: 'card/2', agent: 'Claude Code', questions: [appQuestion, stepsQuestion] };

test('a status is read, and anything else is not one', () => {
  assert.deepEqual(parseStatus(JSON.stringify(status)), status);
  assert.equal(parseStatus('not json'), null);
  assert.equal(parseStatus('{"agent":"Claude"}'), null);
  const bare = parseStatus('{"active":false,"window":{"x":1},"target":"there"}');
  assert.equal(bare.window, null);
  assert.equal(bare.target, null);
  assert.equal(bare.pointer, true);
  assert.equal(bare.ask, null);
});

test('a waiting card is read with its status, and one that is not whole is left out', () => {
  // Also while nobody has the screen: the first question for an app comes before it.
  assert.deepEqual(parseStatus(JSON.stringify({ active: false, ask: askBoth })).ask, askBoth);
  // A description may be missing, and what is only shown is cut.
  const cut = parseAsk({ id: 'c', agent: 'a'.repeat(300), questions: [{ id: 'open', header: 'h'.repeat(300), text: 't'.repeat(3000), options: [{ label: 'Open' }, { label: 'No', description: 'd'.repeat(900) }] }] });
  assert.deepEqual([cut.agent.length, cut.questions[0].header.length, cut.questions[0].text.length], [80, 80, 500]);
  assert.deepEqual(cut.questions[0].options.map(option => option.description.length), [0, 200]);
  const option = { label: 'Open' };
  const question = { id: 'open', text: 'Open Notes?', options: [option] };
  assert.deepEqual(parseAsk({ id: 'c', questions: [question] }), { id: 'c', agent: '', questions: [{ id: 'open', header: '', text: 'Open Notes?', options: [{ label: 'Open', description: '' }] }] });
  for (const bad of [
    null, 'card', [], {}, { id: 'c' }, { id: '', questions: [question] }, { id: 7, questions: [question] }, { id: 'c'.repeat(201), questions: [question] },
    { id: 'c', questions: [] }, { id: 'c', questions: 'app' }, { id: 'c', questions: [question, null] }, { id: 'c', questions: [question, question] },
    { id: 'c', questions: [1, 2, 3, 4, 5].map(n => ({ ...question, id: `q${n}` })) },
    { id: 'c', questions: [{ ...question, id: '' }] }, { id: 'c', questions: [{ ...question, text: '' }] }, { id: 'c', questions: [{ ...question, text: 5 }] },
    { id: 'c', questions: [{ ...question, options: [] }] }, { id: 'c', questions: [{ ...question, options: 'Open' }] },
    { id: 'c', questions: [{ ...question, options: Array(7).fill(option) }] },
    { id: 'c', questions: [{ ...question, options: [option, 'No'] }] }, { id: 'c', questions: [{ ...question, options: [{ label: '' }] }] },
    { id: 'c', questions: [{ ...question, options: [{ label: 'x'.repeat(81) }] }] },
  ]) assert.equal(parseAsk(bad), null, JSON.stringify(bad));
  // The rest of the status is still read.
  assert.deepEqual(parseStatus(JSON.stringify({ ...status, ask: { id: 'c' } })), status);
});

test('a card is sent when every question has a choice: at once for one, after both for two', () => {
  assert.equal(askAnswers(ask, {}), null);
  assert.deepEqual(askAnswers(ask, { app: 'Always' }), [{ question_id: 'app', values: ['Always'] }]);
  assert.equal(askAnswers(askBoth, { app: 'Always' }), null);
  assert.equal(askAnswers(askBoth, { steps: 'Allow' }), null);
  // In the card's order, whatever the order of the clicks.
  assert.deepEqual(askAnswers(askBoth, { steps: 'Allow', app: 'Always' }), [{ question_id: 'app', values: ['Always'] }, { question_id: 'steps', values: ['Allow'] }]);
  // Only what the question offers, and only for that question.
  assert.equal(askAnswers(ask, { app: 'Allow' }), null);
  assert.equal(askAnswers({ ...ask, questions: [{ ...appQuestion, id: 'toString' }] }, {}), null);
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

test('a card takes no click for its first 700 ms, and a clock that went back waits again', () => {
  assert.equal(ASK_GUARD_MS, 700);
  // Not up yet: nothing counts.
  assert.equal(askWait(null, 5000), 700);
  assert.equal(askWait(1000, 1000), 700);
  assert.equal(askWait(1000, 1250), 450);
  assert.equal(askWait(1000, 1699), 1);
  assert.equal(askWait(1000, 1700), 0);
  assert.equal(askWait(1000, 90000), 0);
  assert.equal(askWait(1000, 400), 700);
  assert.equal(askWait(1000, NaN), 700);
  assert.equal(askWait(NaN, 1000), 700);
});

test('the question card sits under the pill, as tall as it is, and never past the screen', () => {
  assert.deepEqual(askPlace({ x: 0, y: 0, width: 1920, height: 1040 }, 211.2), { x: 740, y: 68, width: 440, height: 212 });
  assert.deepEqual(askPlace({ x: 100, y: 30, width: 400, height: 300 }, 900), { x: 124, y: 98, width: 352, height: 218 });
});

test('the overlay pages load nothing from anywhere and keep still when asked', () => {
  for (const html of [glowPage(), pillPage(), askPage()].map(decodeURIComponent)) {
    assert.doesNotMatch(html, /https?:|\son\w+=|<img|<link/);
    assert.match(html, /default-src 'none'/);
    assert.match(html, /prefers-reduced-motion:reduce/);
  }
  assert.ok(decodeURIComponent(pillPage()).includes(`href="${STOP_ADDRESS}"`));
  // The question names windows of other apps: the card writes text, never HTML.
  const card = decodeURIComponent(askPage());
  assert.doesNotMatch(card, /innerHTML|outerHTML|insertAdjacent|document\.write|eval\(/);
  assert.ok(card.includes(`a.href='${PICK_ADDRESS}?q='+i+'&o='+j`));
});

test('the stop key is asked for once when an agent gets the screen, and given back when nobody has it', () => {
  assert.equal(STOP_KEY, 'Control+Alt+Escape');
  assert.equal(stopKeyStep(true, false), 'register');
  assert.equal(stopKeyStep(true, true), 'keep');
  assert.equal(stopKeyStep(false, true), 'unregister');
  assert.equal(stopKeyStep(false, false), 'keep');
  assert.equal(stopKeyLabel('win32'), 'Ctrl+Alt+Esc');
  assert.equal(stopKeyLabel('linux'), 'Ctrl+Alt+Esc');
  assert.equal(stopKeyLabel('darwin'), 'Control+Option+Esc');
  // Between two lists the pill shows the key the shell holds; the page writes no other key.
  assert.match(decodeURIComponent(pillPage()), /s\.locked\?'Esc':\(s\.key\|\|''\)/);
});

function daemon(t, onCommand, codeFor = () => 200) {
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
    request.on('end', () => { onCommand(JSON.parse(body), request.url); response.writeHead(codeFor(request.url), { 'Content-Type': 'application/json' }).end('{}'); });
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
    getBounds: () => layer.bounds,
    setBounds: next => { layer.bounds = next; },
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

test('the stop key is held only while an agent has the screen, and stops like Stop', { timeout: 10000 }, async t => {
  const got = [];
  const { url } = await daemon(t, command => got.push(command));
  const opened = [];
  const calls = [];
  let pressed = null;
  let free = true;
  const keys = {
    register: (key, press) => { calls.push(['register', key]); if (free) pressed = press; return free; },
    unregister: key => { calls.push(['unregister', key]); pressed = null; },
  };
  const display = { id: 1, scaleFactor: 1, bounds: { x: 0, y: 0, width: 1280, height: 720 }, workArea: { x: 0, y: 0, width: 1280, height: 680 } };
  const host = { platform: 'win32', pid: 1, url: () => url, log: () => {}, displayAt: () => display, open: (bounds, clickThrough) => fakeWindow(bounds, clickThrough, opened) };
  const overlay = desktopOverlay({ ...host, keys });
  const until = async check => { for (let i = 0; i < 200 && !check(); i++) await new Promise(resolve => setTimeout(resolve, 10)); assert.ok(check(), JSON.stringify(got)); };
  const stops = () => got.filter(command => command.type === 'desktop_stop').length;

  // Nobody has the screen: the key is not ours.
  overlay.update({ ...status, active: false });
  overlay.update(null);
  assert.deepEqual(calls, []);

  // An agent has it, also between two lists (not locked): the key is asked for once.
  overlay.update({ ...status, locked: false });
  overlay.update({ ...status, seq: 8 });
  assert.deepEqual(calls, [['register', STOP_KEY]]);
  assert.match(opened[1].ran[0], /"key":"Ctrl\+Alt\+Esc"/);
  pressed();
  await until(() => stops() === 1);

  // The run ended, or the daemon went away: the key goes back, once.
  overlay.update({ ...status, active: false });
  overlay.update(null);
  assert.deepEqual(calls.slice(1), [['unregister', STOP_KEY]]);

  // The next run asks again, and closing (the app quits) gives it back.
  overlay.update(status);
  overlay.close();
  overlay.close();
  assert.deepEqual(calls.slice(2), [['register', STOP_KEY], ['unregister', STOP_KEY]]);

  // Another program has the key: nothing is said, nothing is shown, and nothing is given back.
  free = false;
  calls.length = 0;
  opened.length = 0;
  overlay.update(status);
  overlay.update({ ...status, seq: 9 });
  assert.match(opened[1].ran[0], /"key":""/);
  overlay.close();
  assert.deepEqual(calls, [['register', STOP_KEY]]);

  // Keys that throw, or no keys at all, leave the overlay as it was.
  const broken = desktopOverlay({ ...host, keys: { register: () => { throw new Error('no keys here'); }, unregister: () => { throw new Error('no keys here'); } } });
  broken.update(status);
  broken.close();
  const bare = desktopOverlay(host);
  bare.update(status);
  bare.close();
});

test('an answer reaches the daemon at the card, with its token', async t => {
  const got = [];
  const { url } = await daemon(t, (body, path) => got.push({ path, body }), path => path.includes('refused') ? 409 : 200);
  const answers = [{ question_id: 'app', values: ['Always'] }];
  assert.equal(await answerAsk(url, 'card/2 ?', answers), true);
  assert.deepEqual(got, [{ path: '/api/v1/approvals/card%2F2%20%3F/answer', body: { answers } }]);
  assert.equal(await answerAsk(url, 'refused', answers), false);
  assert.equal(await answerAsk(url.replace('secret', 'wrong'), 'card', answers), false);
  assert.equal(await answerAsk('', 'card', answers), false);
});

test('the question card shows without the screen, sends the choice, and goes when the card is answered', { timeout: 10000 }, async t => {
  const got = [];
  let code = 200;
  // Answers only: where Stop is goes to the daemon as before, and is not counted here.
  const told = [];
  const { url } = await daemon(t, (body, path) => { if (path.startsWith('/api/v1/approvals/')) got.push({ path, body }); else told.push(body); }, () => code);
  const opened = [];
  const calls = [];
  const logged = [];
  let clock = 5000;
  // The card is up once its page has drawn it; from then on the time a click does not count goes by.
  const drawnNow = () => new Promise(resolve => setTimeout(resolve, 5));
  const displays = { 1: { id: 1, scaleFactor: 1, bounds: { x: 0, y: 0, width: 1280, height: 720 }, workArea: { x: 0, y: 0, width: 1280, height: 680 } }, 2: { id: 2, scaleFactor: 1, bounds: { x: 1280, y: 0, width: 1280, height: 720 }, workArea: { x: 1280, y: 0, width: 1280, height: 680 } } };
  const overlay = desktopOverlay({
    platform: 'win32', pid: 1, now: () => clock, url: () => url, log: line => logged.push(line), displayAt: box => displays[box ? 2 : 1], open: (bounds, clickThrough) => fakeWindow(bounds, clickThrough, opened),
    keys: { register: key => { calls.push(key); return true; }, unregister: key => { calls.push(key); } },
  });
  const until = async check => { for (let i = 0; i < 200 && !check(); i++) await new Promise(resolve => setTimeout(resolve, 10)); assert.ok(check(), JSON.stringify(got)); };
  const idle = { ...status, active: false, locked: false, window: null, target: null };
  const shown = layer => JSON.parse(layer.ran.at(-1).slice(5, -1));
  const choose = (layer, question, option) => layer.navigate(`${PICK_ADDRESS}?q=${question}&o=${option}`);

  // Nobody has the screen yet: only the card, on the main display, and it takes its own clicks.
  overlay.update({ ...idle, ask });
  assert.equal(opened.length, 1);
  const [card] = opened;
  assert.equal(card.clickThrough, false);
  assert.deepEqual(card.ignores, []);
  assert.equal(card.loaded, askPage());
  assert.deepEqual({ x: card.bounds.x, y: card.bounds.y, width: card.bounds.width }, { x: 420, y: 68, width: 440 });
  assert.deepEqual(shown(card), { questions: [appQuestion], picked: [-1], sending: false, failed: false, note: '', wait: ASK_GUARD_MS });
  // The stop key follows the screen, not the question.
  assert.deepEqual(calls, []);
  // The same status again writes nothing again; the page's height becomes the window's.
  card.place = 190;
  overlay.update({ ...idle, ask });
  assert.equal(card.ran.length, 1);
  overlay.update({ ...idle, ask: { ...ask, questions: [{ ...appQuestion, text: 'Claude Code wants to use Photoshop.' }] } });
  await until(() => card.bounds.height === 190);
  overlay.update({ ...idle, ask });
  assert.equal(card.ran.length, 3);

  // Any other address goes nowhere and says nothing.
  for (const address of ['https://example.com/', PICK_ADDRESS, `${PICK_ADDRESS}?q=0`, `${PICK_ADDRESS}?q=9&o=0`, `${PICK_ADDRESS}?q=0&o=4`, `${PICK_ADDRESS}?q=x&o=y`, STOP_ADDRESS]) assert.equal(card.navigate(address), true);
  await new Promise(resolve => setTimeout(resolve, 50));
  assert.deepEqual(got, []);
  // And the daemon heard nothing about where the card is.
  assert.deepEqual(told, []);

  // A click that was on its way when the card came up is not an answer, whatever the page let through.
  const before = card.ran.length;
  for (const soon of [0, 300, ASK_GUARD_MS - 1]) {
    clock = 5000 + soon;
    assert.equal(choose(card, 0, 0), true);
  }
  await new Promise(resolve => setTimeout(resolve, 50));
  assert.deepEqual(got, []);
  assert.equal(card.ran.length, before);
  clock = 5000 + ASK_GUARD_MS;

  // The daemon does not take it: the card says so and can be used again.
  code = 500;
  assert.equal(choose(card, 0, 2), true);
  assert.deepEqual(shown(card), { questions: [appQuestion], picked: [2], sending: true, failed: false, note: '', wait: 0 });
  // While it is sent, another click does nothing.
  choose(card, 0, 3);
  await until(() => shown(card).failed);
  assert.deepEqual(shown(card), { questions: [appQuestion], picked: [2], sending: false, failed: true, note: ASK_FAILED, wait: 0 });
  assert.deepEqual(got, [{ path: '/api/v1/approvals/card%201/answer', body: { answers: [{ question_id: 'app', values: ['Always'] }] } }]);
  assert.equal(logged.length, 1);
  assert.equal(card.gone, false);

  // One question: a click sends at once, and the card goes when the daemon took it.
  code = 200;
  choose(card, 0, 0);
  await until(() => card.gone);
  assert.deepEqual(got[1].body, { answers: [{ question_id: 'app', values: ['Just this once'] }] });
  // A status that still carries the answered card does not bring it back.
  overlay.update({ ...idle, ask });
  assert.equal(opened.length, 1);

  // Two questions, while the agent has the screen: glow, pill and card, on the display of the app.
  overlay.update({ ...status, ask: askBoth });
  assert.equal(opened.length, 4);
  const [, glow, pill, both] = opened;
  assert.equal(both.bounds.x, 1280 + 420);
  assert.deepEqual(calls, [STOP_KEY]);
  assert.deepEqual([shown(both).note, shown(both).wait], [ASK_HINT, ASK_GUARD_MS]);
  // Another card: the time starts again. Then the first choice waits for the second, and may be changed.
  await drawnNow();
  choose(both, 0, 0);
  assert.deepEqual(shown(both).picked, [-1, -1]);
  clock += ASK_GUARD_MS;
  choose(both, 0, 1);
  choose(both, 0, 2);
  assert.deepEqual([shown(both).picked, shown(both).sending, shown(both).note], [[2, -1], false, ASK_HINT]);
  await new Promise(resolve => setTimeout(resolve, 50));
  assert.equal(got.length, 2);
  // The agent lost the screen and the question still waits: only the card stays.
  overlay.update({ ...idle, ask: askBoth });
  assert.ok(glow.gone && pill.gone);
  assert.deepEqual(calls, [STOP_KEY, STOP_KEY]);
  // With no app to be on, it is on the main display again, with its choice kept.
  assert.equal(opened.length, 5);
  const moved = opened[4];
  assert.ok(both.gone && !moved.gone);
  assert.equal(moved.bounds.x, 420);
  // It came up in a new place: the time starts again there.
  assert.deepEqual([shown(moved).picked, shown(moved).wait], [[2, -1], ASK_GUARD_MS]);
  await drawnNow();
  choose(moved, 1, 0);
  await new Promise(resolve => setTimeout(resolve, 50));
  assert.equal(got.length, 2);
  clock += ASK_GUARD_MS;
  choose(moved, 1, 0);
  await until(() => moved.gone);
  assert.deepEqual(got[2], { path: '/api/v1/approvals/card%2F2/answer', body: { answers: [{ question_id: 'app', values: ['Always'] }, { question_id: 'steps', values: ['Allow'] }] } });

  // Answered somewhere else: `ask` goes, and so does the card. A daemon that goes away takes it too.
  overlay.update({ ...idle, ask: { ...ask, id: 'card 3' } });
  assert.equal(opened.length, 6);
  overlay.update(idle);
  assert.ok(opened[5].gone);
  overlay.update({ ...idle, ask: { ...ask, id: 'card 4' } });
  overlay.update(null);
  assert.ok(opened[6].gone);
  // An answer that comes back after the card went touches nothing.
  code = 500;
  overlay.update({ ...idle, ask: { ...ask, id: 'card 5' } });
  await drawnNow();
  clock += ASK_GUARD_MS;
  choose(opened[7], 0, 0);
  overlay.close();
  assert.ok(opened[7].gone);
  await until(() => got.length === 4);
  await new Promise(resolve => setTimeout(resolve, 50));
  assert.equal(logged.length, 1);
  // All the daemon was told besides the answers is where Stop is, as before.
  assert.ok(told.length > 0 && told.every(command => command.type === 'desktop_overlay'), JSON.stringify(told));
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
