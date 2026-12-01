const test = require('node:test');
const assert = require('node:assert/strict');
const {
  workspacePartition,
  isAllowedBrowserNavigation,
  isolatedBrowserWebPreferences,
  sanitizeInspectedElement,
  clampBrowserBounds,
} = require('../dist/browser.js');

test('browser navigation allows http/https and rejects file, script, and embedded credentials', () => {
  assert.equal(isAllowedBrowserNavigation('http://localhost:3000/app'), true);
  assert.equal(isAllowedBrowserNavigation('https://example.com/docs'), true);
  assert.equal(isAllowedBrowserNavigation('file:///etc/passwd'), false);
  assert.equal(isAllowedBrowserNavigation('javascript:alert(1)'), false);
  assert.equal(isAllowedBrowserNavigation('data:text/html,<script>alert(1)</script>'), false);
  assert.equal(isAllowedBrowserNavigation('https://user:pass@example.com/'), false);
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
