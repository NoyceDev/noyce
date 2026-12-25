const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const dist = (name) => require(process.env.NOYCE_DESKTOP_TEST_DIST
  ? path.join(process.env.NOYCE_DESKTOP_TEST_DIST, name) : `../dist/${name}`);
const { ZoomStore, PermissionStore, CookieClock, DownloadList, JsonFile, stepZoom, shortcutFor, setShellKeys, classifyLoadError, contextMenuItems, siteKey, BROWSER_PARTITION, DEFAULT_BROWSER_PROFILE_ID, normalizeBrowserProfileId, partitionForProfile } = dist('browser-profile.js');

const made = [];
const tempDir = () => { made.push(fs.mkdtempSync(path.join(os.tmpdir(), 'noyce-profile-'))); return made.at(-1); };
const tempFile = (name) => path.join(tempDir(), name);
test.after(() => { for (const dir of made) fs.rmSync(dir, { recursive: true, force: true }); });

test('the default profile partition matches noyce-profile-default and custom profiles isolate cleanly', () => {
  assert.equal(DEFAULT_BROWSER_PROFILE_ID, 'default');
  assert.equal(BROWSER_PARTITION, 'persist:noyce-profile-default');
  assert.equal(partitionForProfile(undefined), 'persist:noyce-profile-default');
  assert.equal(partitionForProfile(''), 'persist:noyce-profile-default');
  assert.equal(partitionForProfile('default'), 'persist:noyce-profile-default');
  assert.equal(partitionForProfile('work'), 'persist:noyce-profile-work');
  assert.equal(normalizeBrowserProfileId('client-acme_1'), 'client-acme_1');
  for (const bad of ['../evil', 'bad__id', 'Upper', 'has space', 123]) {
    assert.throws(() => normalizeBrowserProfileId(bad), /Invalid browser profile/);
  }
});

test('zoom steps like Chrome, is remembered per site and survives a restart', () => {
  assert.equal(stepZoom(1, 'in'), 1.1);
  assert.equal(stepZoom(1, 'out'), 0.9);
  assert.equal(stepZoom(5, 'in'), 5);
  const file = tempFile('zoom.json');
  const zoom = new ZoomStore(new JsonFile(file, () => ({})));
  assert.equal(zoom.step('https://a.test/x', 'in'), 1.1);
  assert.equal(zoom.get('https://a.test/other'), 1.1);
  assert.equal(zoom.get('https://b.test/'), 1);
  const reopened = new ZoomStore(new JsonFile(file, () => ({})));
  assert.equal(reopened.get('https://a.test/'), 1.1);
  assert.equal(reopened.step('https://a.test/', 'reset'), 1);
  assert.equal(new ZoomStore(new JsonFile(file, () => ({}))).get('https://a.test/'), 1);
});

test('a corrupt settings file reads as empty instead of breaking the browser', () => {
  const file = tempFile('zoom.json');
  fs.writeFileSync(file, '{not json');
  assert.equal(new ZoomStore(new JsonFile(file, () => ({}))).get('https://a.test/'), 1);
});

test('permissions ask once, then remember the decision per origin', () => {
  const file = tempFile('permissions.json');
  const permissions = new PermissionStore(new JsonFile(file, () => ({})));
  assert.equal(permissions.check('https://a.test', 'geolocation'), 'ask');
  assert.equal(permissions.check('https://a.test', 'serial'), 'deny');
  assert.equal(permissions.check('https://a.test', 'clipboard-sanitized-write'), 'allow');
  permissions.remember('https://a.test', 'geolocation', 'deny');
  const reopened = new PermissionStore(new JsonFile(file, () => ({})));
  assert.equal(reopened.check('https://a.test', 'geolocation'), 'deny');
  assert.equal(reopened.check('https://b.test', 'geolocation'), 'ask');
});

test('cookie clock lists only cookies first seen inside the cleared range', () => {
  const clock = new CookieClock(new JsonFile(null, () => ({})));
  clock.note(CookieClock.key({ domain: 'a.test', path: '/', name: 'old' }), 10);
  clock.note(CookieClock.key({ domain: 'a.test', path: '/', name: 'new' }), 100);
  clock.note(CookieClock.key({ domain: 'a.test', path: '/', name: 'new' }), 5);
  assert.deepEqual(clock.since(50), ['a.test|/|new']);
  clock.forget('a.test|/|new');
  assert.deepEqual(clock.since(0), ['a.test|/|old']);
});

test('download list tracks progress, finishes once and keeps newest first', () => {
  const list = new DownloadList();
  list.add({ id: '1', name: 'a.zip', path: '/tmp/a.zip', total: 100, time: 1 });
  list.add({ id: '2', name: 'b.zip', path: '/tmp/b.zip', total: 0, time: 2 });
  list.update('1', { received: 40 });
  assert.deepEqual(list.list().map((entry) => entry.id), ['2', '1']);
  assert.equal(list.get('1').received, 40);
  list.update('1', { state: 'cancelled' });
  list.update('1', { state: 'completed', received: 100 });
  assert.equal(list.get('1').state, 'cancelled');
  list.clearFinished();
  assert.deepEqual(list.list().map((entry) => entry.id), ['2']);
});

test('keyboard shortcuts map to browser actions only with the right modifiers', () => {
  assert.equal(shortcutFor({ type: 'keyDown', key: 'f', control: true }), 'find');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'F', meta: true }), 'find');
  assert.equal(shortcutFor({ type: 'keyDown', key: '=', control: true }), 'zoom-in');
  assert.equal(shortcutFor({ type: 'keyDown', key: '-', control: true }), 'zoom-out');
  assert.equal(shortcutFor({ type: 'keyDown', key: '0', control: true }), 'zoom-reset');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'p', control: true }), 'quick-open');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'P', control: true, shift: true }), 'commands');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'k', meta: true }), 'search');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'r', control: true }), 'reload');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'R', meta: true, shift: true }), 'hard-reload');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'F5' }), 'reload');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'ArrowLeft', alt: true }), 'back');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'ArrowRight', alt: true }), 'forward');
  assert.equal(shortcutFor({ type: 'keyDown', key: 't', control: true }), 'new-tab');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'w', meta: true }), 'close-tab');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'l', control: true }), 'focus-address');
  assert.equal(shortcutFor({ type: 'keyDown', key: 'F12' }), 'devtools');
  assert.equal(shortcutFor({ type: 'keyUp', key: 'f', control: true }), null);
  assert.equal(shortcutFor({ type: 'keyDown', key: 'f' }), null);

  assert.equal(classifyLoadError('net::ERR_INTERNET_DISCONNECTED').category, 'offline');
  assert.equal(classifyLoadError('net::ERR_NAME_NOT_RESOLVED').category, 'dns');
  assert.equal(classifyLoadError('net::ERR_CONNECTION_REFUSED').category, 'refused');
  assert.equal(classifyLoadError('net::ERR_CERT_DATE_INVALID').category, 'ssl');
  assert.equal(classifyLoadError('net::ERR_TIMED_OUT').category, 'timeout');
});

test('context menu offers link, clipboard and inspect actions and refuses unsafe links', () => {
  const labels = (params) => contextMenuItems(params).filter((item) => item.label).map((item) => item.label);
  assert.deepEqual(labels({ linkURL: 'https://a.test/x', selectionText: 'hi' }), ['Open link in new tab', 'Copy link address', 'Copy', 'Back', 'Forward', 'Reload', 'Inspect']);
  assert.deepEqual(labels({ linkURL: 'javascript:alert(1)' }), ['Back', 'Forward', 'Reload', 'Inspect']);
  assert.ok(labels({ isEditable: true }).includes('Paste'));
  assert.equal(contextMenuItems({ canGoBack: true }).find((item) => item.action === 'back').enabled, true);
  assert.equal(siteKey('https://a.test:8080/x'), 'a.test:8080');
});

test('a burst of new cookies is saved as one atomic write, and quit flushes what is waiting', async () => {
  const file = tempFile('cookies-seen.json');
  const store = new JsonFile(file, () => ({}));
  const clock = new CookieClock(store);
  for (let i = 0; i < 50; i += 1) clock.note(`a.test|/|c${i}`, 1000 + i);
  assert.equal(fs.existsSync(file), false, 'nothing is rewritten per cookie');
  clock.flush();
  const saved = JSON.parse(fs.readFileSync(file, 'utf8'));
  assert.equal(Object.keys(saved).length, 50);
  assert.equal(fs.existsSync(`${file}.tmp`), false, 'the temporary file is renamed into place');
  clock.note('a.test|/|late', 2000);
  const late = () => JSON.parse(fs.readFileSync(file, 'utf8'))['a.test|/|late'];
  assert.equal(late(), undefined, 'a later change waits for the burst to end');
  // Polled, not one fixed sleep: a busy CI runner can take longer than the debounce to finish the write.
  for (let waited = 0; late() === undefined && waited < 10_000; waited += 50) await new Promise((resolve) => setTimeout(resolve, 50));
  assert.equal(late(), 2000, 'a later change is saved soon without a flush');
  assert.equal(store.lastError, null);
});

test('a failed save is reported instead of silently ignored', () => {
  const dir = tempDir();
  // A folder where the file should be makes every save fail.
  const file = path.join(dir, 'zoom.json');
  fs.mkdirSync(`${file}.tmp`);
  const store = new JsonFile(file, () => ({}));
  store.write({ 'a.test': 1.5 });
  assert.ok(store.lastError, 'the failure is kept for the caller to show');
});

test('the keys a person set replace the default ones for a page in the browser pane', () => {
  const press = (key, extra) => shortcutFor({ type: 'keyDown', key, ...extra });
  setShellKeys([
    { action: 'search', key: 'J', control: true, meta: false, alt: false, shift: false },
    { action: 'commands', key: 'Y', control: false, meta: false, alt: true, shift: false },
    { action: 'quick-open', key: 'N', control: false, meta: false, alt: false, shift: false },
  ]);
  assert.equal(press('j', { control: true }), 'search');
  // Another alphabet on the same key.
  assert.equal(press('о', { control: true, code: 'KeyJ' }), 'search');
  assert.equal(press('y', { alt: true }), 'commands');
  // The defaults are the person's no longer, and a bare letter stays with the page.
  assert.equal(press('k', { control: true }), null);
  assert.equal(press('p', { control: true }), null);
  assert.equal(press('a', { control: true, shift: true }), null);
  assert.equal(press('n'), null);
  // The browser's own keys stay.
  assert.equal(press('r', { control: true }), 'reload');
  assert.throws(() => setShellKeys([{ action: 'reload', key: 'x', control: true, meta: false, alt: false, shift: false }]));
  assert.throws(() => setShellKeys('x'));
  setShellKeys([]);
  assert.equal(press('k', { control: true }), null);
});
