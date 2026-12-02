const test = require('node:test');
const assert = require('node:assert/strict');
const {
  workspacePartition,
  isAllowedBrowserNavigation,
  isolatedBrowserWebPreferences,
  sanitizeInspectedElement,
  clampBrowserBounds,
  EmbeddedBrowserController,
} = require('../dist/browser.js');

test('independent browser panes retain their views and can hide behind app dialogs', async () => {
  const views = [];
  const host = { contentView: { addChildView() {}, removeChildView() {} } };
  const createView = () => {
    const view = { visible: true, url: '', closed: false, setBounds() {}, setVisible(value) { this.visible = value; } };
    view.webContents = { setWindowOpenHandler() {}, on() {}, async loadURL(url) { view.url = url; }, getURL: () => view.url, close: () => { view.closed = true; }, isLoading: () => false, navigationHistory: { canGoBack: () => false, canGoForward: () => false } };
    views.push(view);
    return view;
  };
  const first = new EmbeddedBrowserController(host, createView);
  const second = new EmbeddedBrowserController(host, createView);
  await first.open('repo', 'http://localhost:3000', { x: 0, y: 0, width: 400, height: 400 });
  await second.open('repo', 'http://localhost:3001', { x: 400, y: 0, width: 400, height: 400 });
  first.setVisible(false);
  assert.equal(views[0].visible, false);
  assert.equal(views[1].visible, true);
  assert.equal(second.state().url, 'http://localhost:3001');
  first.close();
  assert.equal(views[1].closed, false);
});

test('browser navigation allows http/https and rejects file, script, and embedded credentials', () => {
  assert.equal(isAllowedBrowserNavigation('http://localhost:3000/app'), true);
  assert.equal(isAllowedBrowserNavigation('https://example.com/docs'), true);
  assert.equal(isAllowedBrowserNavigation('file:///etc/passwd'), false);
  assert.equal(isAllowedBrowserNavigation('javascript:alert(1)'), false);
  assert.equal(isAllowedBrowserNavigation('data:text/html,<script>alert(1)</script>'), false);
  assert.equal(isAllowedBrowserNavigation('https://user:pass@example.com/'), false);
});

test('a failed browser load removes its native view instead of covering the app', async () => {
  let removed = 0;
  let closed = false;
  const host = { contentView: { addChildView() {}, removeChildView() { removed++; } } };
  const controller = new EmbeddedBrowserController(host, () => ({ setBounds() {}, webContents: {
    setWindowOpenHandler() {}, on() {}, async loadURL() { throw new Error('ERR_CONNECTION_REFUSED'); }, close() { closed = true; },
  } }));
  await assert.rejects(controller.open('repo', 'http://localhost:3000', { x: 0, y: 0, width: 400, height: 400 }));
  assert.equal(removed, 1);
  assert.equal(closed, true);
});

test('workspace partitions are isolated per workspace and never expose preload', () => {
  const p1 = workspacePartition('/repo/alpha');
  const p2 = workspacePartition('/repo/beta');
  assert.notEqual(p1, p2);
  assert.ok(p1.startsWith('persist:gnomcode-browser-'));

  const prefs = isolatedBrowserWebPreferences('/repo/alpha');
  assert.equal(prefs.preload, undefined);
  assert.equal(prefs.contextIsolation, true);
  assert.equal(prefs.nodeIntegration, false);
  assert.equal(prefs.sandbox, true);
  assert.equal(prefs.webSecurity, true);
});

test('inspected element payload is bounded and strips script tags', () => {
  const hugeMarkup = '<div>' + 'a'.repeat(3000) + '<script>alert(1)</script></div>';
  const el = sanitizeInspectedElement({
    selector: 'main > div.card',
    tagName: 'DIV',
    markup: hugeMarkup,
    styles: { color: 'rgb(0, 0, 0)', display: 'flex' },
    rect: { x: -5, y: 10, width: 200, height: 80 },
  });
  assert.ok(el);
  assert.equal(el.tagName, 'div');
  assert.ok(el.markup.length <= 1500);
  assert.equal(el.markup.includes('<script>'), false);
  assert.deepEqual(clampBrowserBounds({ x: -10, y: 5, width: 50, height: 9000 }), {
    x: 0, y: 5, width: 120, height: 4096,
  });
});
