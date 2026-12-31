const test = require('node:test');
const assert = require('node:assert/strict');
const {
  workspacePartition,
  isAllowedBrowserNavigation,
  isolatedBrowserWebPreferences,
  sanitizeAnnotation,
  clampBrowserBounds,
  EmbeddedBrowserController,
} = require(process.env.NOYCE_DESKTOP_TEST_DIST
  ? require('node:path').join(process.env.NOYCE_DESKTOP_TEST_DIST, 'browser.js')
  : '../dist/browser.js');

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
  second.setVisible(true);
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

test('a failed load reports a recovery and can be retried in the same tab', async () => {
  let removed = 0;
  let closed = false;
  const host = { contentView: { addChildView() {}, removeChildView() { removed++; } } };
  let tries = 0;
  const controller = new EmbeddedBrowserController(host, () => ({ setBounds() {}, setVisible() {}, webContents: {
    setWindowOpenHandler() {}, on() {}, async loadURL() { if (++tries === 1) throw new Error('ERR_CONNECTION_REFUSED'); },
    getURL: () => 'http://localhost:3000', isLoading: () => false,
    navigationHistory: { canGoBack: () => false, canGoForward: () => false }, close() { closed = true; },
  } }));
  await assert.rejects(controller.open('repo', 'http://localhost:3000', { x: 0, y: 0, width: 400, height: 400 }), /Start the development server/);
  assert.equal(removed, 0);
  assert.equal(await controller.navigate('http://localhost:3000'), 'http://localhost:3000');
  assert.equal(controller.state().error, '');
  controller.close();
  assert.equal(removed, 1);
  assert.equal(closed, true);
});

test('tab state orders and restores the selected tab', async () => {
  const { moveBrowserTab, restoreBrowserTabs } = await import('../../../web/app-ui/ui/browser-tabs.mjs');
  const tabs = [{ id: 'a', url: '' }, { id: 'b', url: 'http://localhost:3000' }];
  assert.deepEqual(restoreBrowserTabs({ tabs: moveBrowserTab(tabs, 'b', -1), active: 'b' }), {
    tabs: [tabs[1], tabs[0]], active: 'b',
  });
});

test('stopping a tab discards an in-flight proof result', async () => {
  let deliver;
  let stopped = false;
  const controller = new EmbeddedBrowserController({ contentView: { addChildView() {} } }, () => ({
    setBounds() {}, setVisible() {},
    webContents: {
      setWindowOpenHandler() {}, on() {}, async loadURL() {},
      getURL: () => 'http://localhost:3000', isLoading: () => false,
      stop() { stopped = true; },
      executeJavaScript: () => new Promise((resolve) => { deliver = resolve; }),
    },
  }));
  await controller.open('repo', 'http://localhost:3000', { x: 0, y: 0, width: 400, height: 400 });
  const proof = controller.pageProof('text');
  controller.history('stop');
  deliver('late proof');
  await assert.rejects(proof, /tab changed or was stopped/);
  assert.equal(stopped, true);
});

test('browser tabs isolate partitions by profileId without preload', async () => {
  const pDefault = workspacePartition();
  const pWork = workspacePartition('work');
  assert.equal(pDefault, 'persist:noyce-profile-default');
  assert.equal(pWork, 'persist:noyce-profile-work');
  assert.notEqual(pDefault, pWork);

  const prefs = isolatedBrowserWebPreferences('work');
  assert.equal(prefs.partition, 'persist:noyce-profile-work');
  assert.equal(prefs.preload, undefined);
  assert.equal(prefs.contextIsolation, true);
  assert.equal(prefs.nodeIntegration, false);
  assert.equal(prefs.sandbox, true);
  assert.equal(prefs.webSecurity, true);

  const partitions = [];
  let closes = 0;
  let removes = 0;
  const controller = new EmbeddedBrowserController(
    { contentView: { addChildView() {}, removeChildView() { removes++; } } },
    (opts) => {
      partitions.push(opts.webPreferences.partition);
      const view = {
        url: '',
        setBounds() {},
        setVisible() {},
        webContents: {
          setWindowOpenHandler() {},
          on() {},
          async loadURL(url) { view.url = url; },
          getURL: () => view.url,
          isLoading: () => false,
          navigationHistory: { canGoBack: () => false, canGoForward: () => false },
          close() { closes++; },
        },
      };
      return view;
    },
  );
  const first = await controller.open('repo', 'http://localhost:3000', { x: 0, y: 0, width: 400, height: 400 }, { profileId: 'default' });
  assert.equal(first.partition, 'persist:noyce-profile-default');
  const second = await controller.open('repo', 'http://localhost:3000', { x: 0, y: 0, width: 400, height: 400 }, { profileId: 'work' });
  assert.equal(second.partition, 'persist:noyce-profile-work');
  assert.deepEqual(partitions, ['persist:noyce-profile-default', 'persist:noyce-profile-work']);
  assert.equal(closes, 1);
  assert.equal(removes, 1);
});

test('annotation notes from the page are bounded, typed and lose script bodies', () => {
  const hugeMarkup = '<div>' + 'a'.repeat(3000) + '<script>alert(1)</script></div>';
  const note = sanitizeAnnotation({
    id: 'n1', kind: 'element', note: '  Make it bigger  ', selector: 'main > div.card', tagName: 'DIV',
    markup: '<div><script>steal()</script>' + hugeMarkup, styles: { color: 'rgb(0, 0, 0)', 'bad key!': 'x', display: 'flex' },
  }, 'http://localhost:3000/');
  assert.ok(note);
  assert.equal(note.tagName, 'div');
  assert.equal(note.note, 'Make it bigger');
  assert.ok(note.markup.length <= 2000);
  assert.equal(note.markup.includes('steal()'), false);
  assert.deepEqual(Object.keys(note.styles), ['color', 'display']);
  assert.equal(sanitizeAnnotation({ id: 'bad id!', kind: 'area', note: 'x' }, ''), null);
  assert.equal(sanitizeAnnotation({ id: 'n2', kind: 'area', note: '   ' }, ''), null);
  assert.equal(sanitizeAnnotation({ id: 'n3', kind: 'element', note: 'x', selector: 'a', tagName: '<img>' }, ''), null);
  assert.deepEqual(sanitizeAnnotation({ id: 'n4', kind: 'area', note: 'Too cramped' }, 'https://a.test/'), { id: 'n4', kind: 'area', note: 'Too cramped', url: 'https://a.test/' });
  assert.deepEqual(clampBrowserBounds({ x: -10, y: 5, width: 50, height: 9000 }), {
    x: 0, y: 5, width: 120, height: 4096,
  });
});

test('a page takes the round corners of the panel around it, and square ones when it says none', async () => {
  assert.equal(clampBrowserBounds({ x: 0, y: 0, width: 400, height: 400, radius: 15.4 }).radius, 15);
  assert.equal(clampBrowserBounds({ x: 0, y: 0, width: 400, height: 400, radius: 900 }).radius, 64);
  assert.equal('radius' in clampBrowserBounds({ x: 0, y: 0, width: 400, height: 400, radius: 'wide' }), false);
  const { controller, view } = fakePage();
  const corners = [];
  view.setBorderRadius = (radius) => corners.push(radius);
  await controller.open('repo', 'http://localhost:3000', { x: 0, y: 0, width: 400, height: 400, radius: 15 });
  controller.setBounds({ x: 0, y: 0, width: 400, height: 400 });
  assert.deepEqual(corners, [15, 0]);
});

function fakePage(hooks) {
  const handlers = {};
  const calls = [];
  const view = { setBounds() {}, setVisible() {}, webContents: {
    setWindowOpenHandler(fn) { handlers.open = fn; },
    on(name, fn) { handlers[name] = fn; },
    async loadURL(url) { view.url = url; }, getURL: () => view.url || '', getTitle: () => 'Title', isLoading: () => false,
    navigationHistory: { canGoBack: () => true, canGoForward: () => false },
    setZoomFactor: (v) => calls.push(['zoom', v]), findInPage: (...a) => calls.push(['find', ...a]),
    stopFindInPage: (a) => calls.push(['stopFind', a]), print: (_o, cb) => { calls.push(['print']); cb(false, 'no printer'); },
    isDevToolsOpened: () => false, openDevTools: (o) => calls.push(['devtools', o.mode]), inspectElement: (x, y) => calls.push(['inspect', x, y]),
    close() {}, stop() {}, reload: () => calls.push(['reload']), isDestroyed: () => false,
    session: { async fetch(url) {
      calls.push(['fetch', url]);
      if (url.endsWith('missing.png')) return { ok: false, headers: new Map(), arrayBuffer: async () => new ArrayBuffer(0) };
      const html = url.endsWith('page.png');
      return { ok: true, headers: new Map([['content-type', html ? 'text/html' : 'image/png; charset=binary']]), arrayBuffer: async () => new Uint8Array([137, 80, 78, 71]).buffer };
    } },
  } };
  const controller = new EmbeddedBrowserController({ contentView: { addChildView() {}, removeChildView() {} } }, () => view, hooks);
  return { controller, handlers, calls, view };
}
const box = { x: 0, y: 0, width: 400, height: 400 };

test('target=_blank becomes tab event, OAuth new-window popup preserves partition opener, and unsafe ones are refused', async () => {
  const { controller, handlers } = fakePage();
  await controller.open('repo', 'http://localhost:3000', box, { profileId: 'work' });
  assert.deepEqual(handlers.open({ url: 'https://a.test/popup' }), { action: 'deny' });
  const oauth = handlers.open({ url: 'https://github.com/login/oauth/authorize', disposition: 'new-window' });
  assert.equal(oauth.action, 'allow');
  assert.equal(oauth.overrideBrowserWindowOptions.webPreferences.partition, 'persist:noyce-profile-work');
  assert.equal(oauth.overrideBrowserWindowOptions.webPreferences.sandbox, true);
  assert.equal(oauth.overrideBrowserWindowOptions.webPreferences.preload, undefined);
  // Popup child window blocks unsafe navigation/redirect attempts.
  const popupHandlers = {};
  handlers['did-create-window']({ webContents: { on(name, fn) { popupHandlers[name] = fn; } } });
  let prevented = false;
  popupHandlers['will-navigate']({ preventDefault() { prevented = true; } }, 'file:///etc/passwd');
  assert.equal(prevented, true);
  let redirectPrevented = false;
  popupHandlers['will-redirect']({ isMainFrame: true, url: 'javascript:alert(1)', preventDefault() { redirectPrevented = true; } });
  assert.equal(redirectPrevented, true);

  handlers.open({ url: 'file:///etc/passwd' });
  const state = controller.state();
  assert.deepEqual(state.events[0], { kind: 'tab', url: 'https://a.test/popup' });
  assert.match(state.events[1].message, /unsupported address/);
  assert.deepEqual(controller.state().events, []);
});

test('did-fail-load exposes structured error codes/categories for Offline, DNS, Refused, SSL, and Timeout', async () => {
  const { controller, handlers } = fakePage();
  await controller.open('repo', 'http://localhost:3000', box);
  handlers['did-fail-load']({}, -106, 'net::ERR_INTERNET_DISCONNECTED', 'https://noyce.dev', true);
  const offline = controller.state();
  assert.equal(offline.errorCategory, 'offline');
  assert.equal(offline.errorCode, 'ERR_INTERNET_DISCONNECTED');
  assert.equal(offline.failedUrl, 'https://noyce.dev');
  handlers['did-fail-load']({}, -105, 'net::ERR_NAME_NOT_RESOLVED', 'https://missing.test', true);
  assert.equal(controller.state().errorCategory, 'dns');
  handlers['did-fail-load']({}, -118, 'net::ERR_CONNECTION_TIMED_OUT', 'https://slow.test', true);
  assert.equal(controller.state().errorCategory, 'timeout');
  handlers['did-fail-load']({}, -202, 'net::ERR_CERT_AUTHORITY_INVALID', 'https://selfsigned.test', true);
  assert.equal(controller.state().errorCategory, 'ssl');
});

test('title, favicon and per-site zoom are reported and zoom shortcuts are remembered', async () => {
  const { ZoomStore, JsonFile } = require(process.env.NOYCE_DESKTOP_TEST_DIST
    ? require('node:path').join(process.env.NOYCE_DESKTOP_TEST_DIST, 'browser-profile.js') : '../dist/browser-profile.js');
  const zoom = new ZoomStore(new JsonFile(null, () => ({})));
  const { controller, handlers, calls } = fakePage({ zoom });
  await controller.open('repo', 'http://localhost:3000', box);
  handlers['page-favicon-updated']({}, ['http://localhost:3000/icon.png']);
  await new Promise((resolve) => setImmediate(resolve));
  let prevented = false;
  handlers['before-input-event']({ preventDefault() { prevented = true; } }, { type: 'keyDown', key: '=', control: true });
  assert.equal(prevented, true);
  const state = controller.state();
  assert.equal(state.title, 'Title');
  // Read through the browser profile and handed over as a data URL: the app page may not load other sites' images.
  assert.equal(state.favicon, 'data:image/png;base64,iVBORw==');
  assert.deepEqual(calls.find((call) => call[0] === 'fetch'), ['fetch', 'http://localhost:3000/icon.png']);
  assert.equal(state.zoom, 1.1);
  handlers['did-navigate']({}, 'http://localhost:3000/next');
  assert.deepEqual(calls.filter((call) => call[0] === 'zoom').pop(), ['zoom', 1.1]);
  handlers['before-input-event']({ preventDefault() {} }, { type: 'keyDown', key: 'f', control: true });
  assert.deepEqual(controller.state().events, [{ kind: 'find' }]);
});

test('find in page searches, steps through matches and clears', async () => {
  const { controller, handlers, calls } = fakePage();
  await controller.open('repo', 'http://localhost:3000', box);
  controller.findInPage('needle');
  controller.findInPage('needle', false, true);
  handlers['found-in-page']({}, { matches: 3, activeMatchOrdinal: 2, finalUpdate: true });
  assert.deepEqual(controller.state().find, { query: 'needle', matches: 3, active: 2 });
  controller.stopFind();
  assert.deepEqual(calls.filter((call) => call[0] === 'find'), [['find', 'needle', { forward: true, findNext: false }], ['find', 'needle', { forward: false, findNext: true }]]);
  assert.deepEqual(controller.state().find, { query: '', matches: 0, active: 0 });
});

test('print reports a recoverable notice and devtools open detached', async () => {
  const { controller, calls } = fakePage();
  await controller.open('repo', 'http://localhost:3000', box);
  controller.print();
  controller.toggleDevTools();
  assert.match(controller.state().events[0].message, /printer reported "no printer"/);
  assert.deepEqual(calls.filter((call) => call[0] === 'devtools'), [['devtools', 'detach']]);
});

test('the page context menu opens links as tabs, copies them and inspects', async () => {
  let choice = 'open-link';
  const copied = [];
  const { controller, handlers, calls } = fakePage({ popupMenu: async () => choice, writeClipboard: (text) => copied.push(text) });
  await controller.open('repo', 'http://localhost:3000', box);
  const params = { linkURL: 'https://a.test/x', selectionText: '', isEditable: false, editFlags: {}, x: 4, y: 5 };
  const run = async () => { handlers['context-menu']({}, params); await new Promise((resolve) => setImmediate(resolve)); };
  await run();
  choice = 'copy-link'; await run();
  choice = 'inspect'; await run();
  choice = 'reload'; await run();
  assert.deepEqual(controller.state().events, [{ kind: 'tab', url: 'https://a.test/x' }]);
  assert.deepEqual(copied, ['https://a.test/x']);
  assert.deepEqual(calls.filter((call) => call[0] === 'inspect' || call[0] === 'reload'), [['inspect', 4, 5], ['reload']]);
});

test('agent page proof reads page text and a picture only, never cookies, storage or password fields', () => {
  const source = require('node:fs').readFileSync(require('node:path').join(__dirname, '../src/browser.ts'), 'utf8');
  const proof = source.slice(source.indexOf('async pageProof'), source.indexOf('private async inWorld'));
  for (const forbidden of ['cookie', 'localStorage', 'sessionStorage', 'indexedDB', 'password', '.value']) assert.equal(proof.includes(forbidden), false, forbidden);
});

test('a site icon that is missing, not an image or unsafe leaves the tab with no icon', async () => {
  const { controller, handlers } = fakePage();
  await controller.open('repo', 'http://localhost:3000', box);
  for (const icons of [['http://localhost:3000/missing.png'], ['http://localhost:3000/page.png'], ['file:///etc/icon.png'], ['data:text/html,<script>x</script>']]) {
    handlers['page-favicon-updated']({}, icons);
    await new Promise((resolve) => setImmediate(resolve));
    assert.equal(controller.state().favicon, '', icons[0]);
  }
  handlers['page-favicon-updated']({}, ['data:image/svg+xml,<svg/>']);
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(controller.state().favicon, 'data:image/svg+xml,<svg/>');
});

test('hideWithSnapshot captures before hiding and cancels hide if shown again mid-capture', async () => {
  const order = [];
  let resolveCapture;
  const view = {
    visible: true,
    setBounds() {},
    setVisible(value) { this.visible = value; order.push(`visible:${value}`); },
    webContents: {
      setWindowOpenHandler() {}, on() {}, async loadURL() {}, getURL: () => 'http://localhost:3000',
      isLoading: () => false, navigationHistory: { canGoBack: () => false, canGoForward: () => false },
      close() {},
      capturePage() {
        order.push('capture');
        return new Promise((resolve) => {
          resolveCapture = () => resolve({ isEmpty: () => false, toJPEG: () => Buffer.from('jpg') });
        });
      },
    },
  };
  const host = { contentView: { addChildView() {}, removeChildView() {} } };
  const controller = new EmbeddedBrowserController(host, () => view);
  await controller.open('repo', 'http://localhost:3000', { x: 0, y: 0, width: 400, height: 400 });
  order.length = 0;

  const hiding = controller.hideWithSnapshot();
  resolveCapture();
  const shot = await hiding;
  assert.equal(shot, `data:image/jpeg;base64,${Buffer.from('jpg').toString('base64')}`);
  assert.equal(view.visible, false);
  assert.deepEqual(order, ['capture', 'visible:false']);

  // If setVisible(true) arrives before capturePage finishes, the stale hide must not hide the view.
  controller.setVisible(true);
  const staleHide = controller.hideWithSnapshot();
  controller.setVisible(true);
  resolveCapture();
  await staleHide;
  assert.equal(view.visible, true);
});

test('console logs failed fetch and XHR requests for the matching tab only', async () => {
  let onCompleted = null;
  let onErrorOccurred = null;
  const session = {
    webRequest: {
      onCompleted(cb) { onCompleted = cb; },
      onErrorOccurred(cb) { onErrorOccurred = cb; },
    },
  };
  let nextId = 1;
  const makeView = () => {
    const id = nextId++;
    return {
      setBounds() {},
      setVisible() {},
      webContents: {
        id,
        session,
        setWindowOpenHandler() {},
        on() {},
        async loadURL() {},
        getURL: () => 'http://localhost:3000',
        isLoading: () => false,
        isDestroyed: () => false,
        navigationHistory: { canGoBack: () => false, canGoForward: () => false },
        insertCSS: async () => '',
        removeInsertedCSS: async () => {},
        close() {},
      },
    };
  };
  const host = { contentView: { addChildView() {}, removeChildView() {} } };
  const first = new EmbeddedBrowserController(host, makeView);
  const second = new EmbeddedBrowserController(host, makeView);
  await first.open('repo', 'http://localhost:3000', { x: 0, y: 0, width: 400, height: 400 });
  await second.open('repo', 'http://localhost:3001', { x: 400, y: 0, width: 400, height: 400 });
  assert.equal(typeof onCompleted, 'function');
  assert.equal(typeof onErrorOccurred, 'function');

  onCompleted({ webContentsId: 1, resourceType: 'xhr', method: 'POST', statusCode: 500, url: 'http://localhost:3000/api/save' });
  onCompleted({ webContentsId: 1, resourceType: 'xhr', method: 'GET', statusCode: 200, url: 'http://localhost:3000/api/ok' });
  onErrorOccurred({ webContentsId: 1, resourceType: 'xhr', method: 'GET', error: 'net::ERR_CONNECTION_REFUSED', url: 'http://localhost:3000/api/down' });
  onErrorOccurred({ webContentsId: 1, resourceType: 'xhr', method: 'GET', error: 'net::ERR_ABORTED', url: 'http://localhost:3000/api/cancel' });
  onCompleted({ webContentsId: 2, resourceType: 'xhr', method: 'GET', statusCode: 404, url: 'http://localhost:3001/missing' });
  // Query and fragment can hold tokens, signatures and OAuth codes: only origin and path are logged.
  onCompleted({ webContentsId: 1, resourceType: 'fetch', method: 'GET', statusCode: 401, url: 'https://api.example.com/v1/me?access_token=SECRET1&sig=abc#frag-SECRET2' });
  onErrorOccurred({ webContentsId: 1, resourceType: 'fetch', method: 'GET', error: 'net::ERR_FAILED', url: 'https://user:pw@api.example.com/cb?code=SECRET3' });

  const firstConsole = await first.agentAct({ action: 'console' });
  assert.equal(firstConsole.messages.length, 4);
  assert.equal(firstConsole.messages[2].source, 'https://api.example.com/v1/me');
  assert.equal(firstConsole.messages[3].source, 'https://api.example.com/cb');
  assert.ok(!JSON.stringify(firstConsole).match(/SECRET|access_token|user:pw|sig=/));
  assert.equal(firstConsole.messages[0].kind, 'network');
  assert.match(firstConsole.messages[0].message, /POST.*500/);
  assert.equal(firstConsole.messages[0].source, 'http://localhost:3000/api/save');
  assert.match(firstConsole.messages[1].message, /ERR_CONNECTION_REFUSED/);

  const secondConsole = await second.agentAct({ action: 'console' });
  assert.equal(secondConsole.messages.length, 1);
  assert.equal(secondConsole.messages[0].source, 'http://localhost:3001/missing');
});

test('a load cut short by the page or by Back leaves no stale error, and Reload after a failed load retries the failed address', async () => {
  const { controller, handlers, calls } = fakePage();
  await controller.open('repo', 'http://localhost:3000/', box);
  const view = controller.view;
  // The page (a link, window.location) or Back starts another navigation while ours is pending; ours rejects as aborted.
  let reject;
  view.webContents.loadURL = () => new Promise((_resolve, fail) => { reject = fail; });
  // Our own navigation (normalized by Chromium) is not mistaken for the page's.
  const own = controller.navigate('http://localhost:3000');
  handlers['did-start-navigation']({ url: 'http://localhost:3000/', isMainFrame: true, isSameDocument: false });
  reject(new Error('ERR_CONNECTION_REFUSED (-102) loading http://localhost:3000'));
  await assert.rejects(own);
  const typed = controller.navigate('http://localhost:3000/typed');
  handlers['did-start-navigation']({ url: 'http://localhost:3000/clicked', isMainFrame: true, isSameDocument: false });
  view.url = 'http://localhost:3000/clicked';
  reject(new Error('ERR_ABORTED (-3) loading http://localhost:3000/typed'));
  assert.equal(await typed, 'http://localhost:3000/clicked');
  assert.equal(controller.state().error, '');
  assert.equal(controller.state().url, 'http://localhost:3000/clicked');

  view.webContents.navigationHistory.goBack = () => {};
  const back = controller.navigate('http://localhost:3000/again');
  controller.history('back');
  view.url = 'http://localhost:3000/';
  reject(new Error('ERR_ABORTED (-3) loading http://localhost:3000/again'));
  await back;
  assert.equal(controller.state().error, '');
  assert.equal(controller.state().failedUrl, '');

  // A failed load shows its address; Reload retries that address, not the page before it.
  view.webContents.loadURL = async (url) => { calls.push(['load', url]); view.url = url; };
  handlers['did-fail-load']({}, -102, 'net::ERR_CONNECTION_REFUSED', 'http://localhost:9/down', true);
  controller.history('reload');
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(calls.filter(([name]) => name === 'load' || name === 'reload'), [['load', 'http://localhost:9/down']]);
});
