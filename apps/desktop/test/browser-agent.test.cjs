const test = require('node:test');
const assert = require('node:assert/strict');
const { SENSITIVE_SOURCE, agentScript, keyInput, PageLog, viewportEmulation } = require(process.env.NOYCE_DESKTOP_TEST_DIST
  ? require('node:path').join(process.env.NOYCE_DESKTOP_TEST_DIST, 'browser-agent.js')
  : '../dist/browser-agent.js');

const sensitive = new Function(`${SENSITIVE_SOURCE}; return sensitive;`)();
const field = (attributes, extra = {}) => ({
  tagName: 'INPUT', type: attributes.type || 'text', name: attributes.name || '', id: attributes.id || '', labels: extra.labels || [],
  getAttribute: (key) => attributes[key] ?? null,
});

test('agents may not type into payment, bank or code fields', () => {
  assert.equal(sensitive(field({ autocomplete: 'cc-number' })), true);
  assert.equal(sensitive(field({ autocomplete: 'one-time-code' })), true);
  assert.equal(sensitive(field({ name: 'cardNumber' })), true);
  assert.equal(sensitive(field({ placeholder: 'CVV' })), true);
  assert.equal(sensitive(field({ id: 'iban' })), true);
  assert.equal(sensitive(field({}, { labels: [{ textContent: 'Security code' }] })), true);
  assert.equal(sensitive({ tagName: 'IFRAME', getAttribute: () => null }), true);
});

test('ordinary and password fields stay usable', () => {
  assert.equal(sensitive(field({ type: 'password', name: 'password', autocomplete: 'current-password' })), false);
  assert.equal(sensitive(field({ type: 'password', autocomplete: 'new-password' }, { labels: [{ textContent: 'Password' }] })), false);
  assert.equal(sensitive(field({ name: 'email', autocomplete: 'email' })), false);
  assert.equal(sensitive(field({ placeholder: 'Search' })), false);
  assert.equal(sensitive(field({ name: 'company' })), false);
  assert.equal(sensitive(null), false);
});

test('every page step compiles to a script', () => {
  for (const step of ['snapshot', 'locate', 'focus', 'select', 'scroll', 'present', 'active']) {
    const code = agentScript(step, { action: 'click', target: { selector: 'a[title="x\'y"]' }, value: '"', text: '`${x}`' });
    assert.doesNotThrow(() => new Function(code), step);
  }
});

test('only the allowed keys map to input events', () => {
  assert.deepEqual(keyInput('Shift+Tab'), { keyCode: 'Tab', modifiers: ['shift'] });
  assert.deepEqual(keyInput('ArrowDown'), { keyCode: 'Down', modifiers: [] });
  assert.equal(keyInput('a'), null);
});

test('the page log keeps the 50 newest entries', () => {
  const log = new PageLog();
  for (let i = 0; i < 60; i++) log.add('console', `error ${i}`);
  const list = log.list();
  assert.equal(list.length, 50);
  assert.equal(list[49].message, 'error 59');
});

test('a page asked for a phone size lays out at that size and scales down to fit the pane', () => {
  const phone = viewportEmulation({ width: 600, height: 700 }, { width: 390, height: 844 });
  assert.deepEqual(phone.viewSize, { width: 390, height: 844 });
  assert.equal(phone.screenPosition, 'mobile');
  assert.equal(phone.scale, Math.round((700 / 844) * 1000) / 1000);
  const wide = viewportEmulation({ width: 900, height: 700 }, { width: 1600, height: 900 });
  assert.equal(wide.screenPosition, 'desktop');
  assert.ok(wide.scale < 1 && wide.scale > 0.5);
  // A size that fits is shown at full scale, never enlarged.
  assert.equal(viewportEmulation({ width: 1200, height: 900 }, { width: 800, height: 600 }).scale, 1);
});
