const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const dist = process.env.NOYCE_DESKTOP_TEST_DIST || path.join(__dirname, '../dist');
const { captureRect, pinPosition, notePlacement, annotateColors, annotateScript, ANNOTATE_WORLD } = require(path.join(dist, 'annotate.js'));
const { EmbeddedBrowserController } = require(path.join(dist, 'browser.js'));
const { shortcutFor } = require(path.join(dist, 'browser-profile.js'));

test('capture rect scales CSS pixels by page zoom and cuts off what is outside the page', () => {
  const viewport = { width: 800, height: 600 };
  assert.deepEqual(captureRect({ x: 10, y: 20, width: 100, height: 50 }, viewport, 1), { rect: { x: 10, y: 20, width: 100, height: 50 }, clipped: false });
  // At 150% zoom one CSS pixel is 1.5 view units; edges round outward so nothing is cut.
  assert.deepEqual(captureRect({ x: 10.4, y: 20.2, width: 100.3, height: 50 }, viewport, 1.5), { rect: { x: 15, y: 30, width: 152, height: 76 }, clipped: false });
  // Scrolled half out of the top: only the visible part, flagged.
  assert.deepEqual(captureRect({ x: 0, y: -40, width: 200, height: 100 }, viewport, 1), { rect: { x: 0, y: 0, width: 200, height: 60 }, clipped: true });
  // Larger than the page: the whole visible page.
  assert.deepEqual(captureRect({ x: -5, y: -5, width: 2000, height: 2000 }, viewport, 2), { rect: { x: 0, y: 0, width: 1600, height: 1200 }, clipped: true });
  // Padding stays inside the page.
  assert.deepEqual(captureRect({ x: 2, y: 2, width: 20, height: 20 }, viewport, 1, 6), { rect: { x: 0, y: 0, width: 28, height: 28 }, clipped: false });
  assert.equal(captureRect({ x: 0, y: 700, width: 100, height: 50 }, viewport, 1), null, 'scrolled away');
  assert.equal(captureRect({ x: NaN, y: 0, width: 1, height: 1 }, viewport, 1), null);
  assert.deepEqual(captureRect({ x: 1, y: 1, width: 10, height: 10 }, viewport, 0).rect, { x: 1, y: 1, width: 10, height: 10 }, 'bad zoom reads as 100%');
});

test('pins sit on the top-right corner, stay inside the page and hide when scrolled away', () => {
  const viewport = { width: 400, height: 300 };
  assert.deepEqual(pinPosition({ x: 100, y: 100, width: 50, height: 20 }, viewport), { left: 139, top: 89 });
  assert.deepEqual(pinPosition({ x: 380, y: 0, width: 50, height: 20 }, viewport), { left: 376, top: 2 }, 'clamped at the right and top edges');
  assert.equal(pinPosition({ x: 100, y: -200, width: 50, height: 20 }, viewport), null);
  assert.equal(pinPosition({ x: 100, y: 400, width: 50, height: 20 }, viewport), null);
  // Scrolling moves the element; the pin follows it.
  const scrolled = pinPosition({ x: 100, y: 100 - 60, width: 50, height: 20 }, viewport);
  assert.deepEqual(scrolled, { left: 139, top: 29 });
});

test('the note box opens below, flips above near the bottom, and never leaves the page', () => {
  const viewport = { width: 400, height: 300 };
  const box = { width: 288, height: 150 };
  assert.deepEqual(notePlacement({ x: 20, y: 20, width: 100, height: 30 }, box, viewport), { left: 20, top: 58, side: 'below' });
  assert.deepEqual(notePlacement({ x: 20, y: 250, width: 100, height: 30 }, box, viewport), { left: 20, top: 92, side: 'above' });
  assert.deepEqual(notePlacement({ x: 300, y: 20, width: 100, height: 30 }, box, viewport), { left: 104, top: 58, side: 'below' }, 'shifted left to fit');
  const tall = notePlacement({ x: 0, y: 10, width: 400, height: 280 }, box, viewport);
  assert.equal(tall.side, 'over');
  assert.ok(tall.top >= 0 && tall.top + box.height <= viewport.height);
});

test('theme colours reach the page only as plain colour values', () => {
  const colors = annotateColors({ accent: '#b83800', text: 'red; } body { display:none', surface: 'rgb(23, 18, 26)', line: 'url(x)' });
  assert.equal(colors.accent, '#b83800');
  assert.equal(colors.text, '#fff1e0');
  assert.equal(colors.surface, 'rgb(23, 18, 26)');
  assert.equal(colors.line, '#3a2e3d');
  const script = annotateScript(colors, 'start()');
  assert.ok(script.includes('attachShadow({ mode: \'closed\' })'));
  assert.equal(/require\(|exports\./.test(script), false, 'the page script is self-contained');
  assert.ok(ANNOTATE_WORLD !== 0 && ANNOTATE_WORLD !== 999);
});

test('Ctrl+Shift+A from the page asks the pane to toggle Annotate', () => {
  assert.equal(shortcutFor({ type: 'keyDown', key: 'A', control: true, shift: true }), 'annotate');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'a', control: true }), null, 'Ctrl+A still selects all');
});

function annotatedPage() {
  const handlers = {};
  const world = [];
  let url = 'http://localhost:3000/';
  let outbox = [];
  const captures = [];
  const view = { setBounds() {}, setVisible() {}, webContents: {
    setWindowOpenHandler() {}, on(name, fn) { handlers[name] = fn; },
    async loadURL(next) { url = next; }, getURL: () => url, getTitle: () => '', isLoading: () => false, isDestroyed: () => false,
    getZoomFactor: () => 1.25, navigationHistory: { canGoBack: () => false, canGoForward: () => false }, close() {},
    async executeJavaScriptInIsolatedWorld(id, scripts) {
      assert.equal(id, ANNOTATE_WORLD, 'never the page world');
      const code = scripts[0].code;
      world.push(code);
      if (code.includes('drain()')) { const events = outbox; outbox = []; return { events, viewport: { width: 800, height: 600 } }; }
      if (code.includes('where(')) return { rect: { x: 100, y: 50, width: 40, height: 20 }, viewport: { width: 800, height: 600 } };
      if (code.includes('escape()')) return 'exit';
      return true;
    },
    async capturePage(rect) {
      captures.push(rect);
      return { isEmpty: () => false, getSize: () => ({ width: rect.width * 2, height: rect.height * 2 }), toDataURL: () => 'data:image/png;base64,AAAA' };
    },
  } };
  const host = { contentView: { addChildView() {}, removeChildView() {} } };
  const controller = new EmbeddedBrowserController(host, () => view);
  return { controller, handlers, world, captures, push: (event) => outbox.push(event), setUrl: (next) => { url = next; } };
}

test('a note added on the page is pictured at its zoomed rect, numbered, and cleared when the page changes', async () => {
  const page = annotatedPage();
  await page.controller.open('repo', 'http://localhost:3000/', { x: 0, y: 0, width: 800, height: 600 });
  assert.equal(await page.controller.setAnnotate(true, { accent: '#ff4d00' }), true);
  assert.deepEqual(page.controller.state().annotate, { active: true, count: 0, revision: 1 });
  page.push({ type: 'add', id: 'n1', kind: 'element', note: 'Bigger', selector: 'button.cta', tagName: 'BUTTON', markup: '<button>Go</button>', styles: { color: 'red' } });
  page.push({ type: 'add', id: 'n2', kind: 'area', note: 'Cramped' });
  await page.controller.setAnnotate(false);
  // 6px padding around the element, then 125% zoom: (100-6)*1.25 = 117.5 -> 117.
  assert.deepEqual(page.captures[0], { x: 117, y: 55, width: 66, height: 40 });
  const notes = page.controller.annotations();
  assert.deepEqual(notes.map((n) => [n.id, n.kind, n.note, n.image]), [['n1', 'element', 'Bigger', 'data:image/png;base64,AAAA'], ['n2', 'area', 'Cramped', 'data:image/png;base64,AAAA']]);
  assert.ok(page.world.some((code) => code.includes('render([{"id":"n1","n":1,"note":"Bigger"},{"id":"n2","n":2,"note":"Cramped"}], false)')));
  await page.controller.updateAnnotation('n2', 'Less cramped');
  await page.controller.removeAnnotation('n1');
  assert.deepEqual(page.controller.annotations().map((n) => n.note), ['Less cramped']);
  await assert.rejects(page.controller.updateAnnotation('n1', 'x'), /already removed/);
  page.handlers['did-navigate']({}, 'http://localhost:3000/other');
  const state = page.controller.state();
  assert.equal(state.annotate.count, 0);
  assert.equal(state.annotate.active, false);
  assert.deepEqual(state.events, [{ kind: 'notice', message: 'Your note was cleared because the page changed. Turn on Annotate to add notes on this page.', tone: 'info' }]);
});

test('Annotate refuses pages that are not loaded web pages, and Escape leaves it', async () => {
  const page = annotatedPage();
  await page.controller.open('repo', 'http://localhost:3000/', { x: 0, y: 0, width: 800, height: 600 });
  page.setUrl('about:blank');
  await assert.rejects(page.controller.setAnnotate(true), /Annotate works on http and https pages/);
  page.setUrl('http://localhost:3000/');
  await page.controller.setAnnotate(true);
  const event = { prevented: false, preventDefault() { this.prevented = true; } };
  page.handlers['before-input-event'](event, { type: 'keyDown', key: 'Escape' });
  await new Promise((resolve) => setTimeout(resolve, 10));
  assert.equal(event.prevented, true);
  const state = page.controller.state();
  assert.equal(state.annotate.active, false);
  assert.deepEqual(state.events, [], 'leaving by Escape is not a request to toggle again');
  page.controller.close();
});
