import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

const { findWebViewSocket, attachWithRetry, openSeededChat, expectOnePageAfter } = await import('./android.mjs');
const { prepareBuildWww } = await import('../../mobile/scripts/build-apk.mjs');

test('findWebViewSocket matches pid-specific socket at token boundary and rejects foreign sockets', () => {
  const unix = [
    '0000000000000000: 00000002 00000000 00010000 0001 01 12345 @webview_devtools_remote_4321',
    '0000000000000000: 00000002 00000000 00010000 0001 01 12346 @webview_devtools_remote_43210',
    '0000000000000000: 00000002 00000000 00010000 0001 01 12347 @other_socket',
  ].join('\n');
  assert.equal(findWebViewSocket(unix, '4321'), 'webview_devtools_remote_4321');
  assert.equal(findWebViewSocket(unix, '432'), null);
  assert.equal(findWebViewSocket(unix, '9999'), null);
  assert.equal(findWebViewSocket(unix, '9999', ['9999', '4321']), 'webview_devtools_remote_4321');
  assert.equal(findWebViewSocket('no sockets here', '4321'), null);
});

test('attachWithRetry waits for socket, forwards, connects, and logs diagnostics on failure', async () => {
  let calls = 0;
  const logs = [];
  const forwarded = [];
  const fakeAdb = (...args) => {
    if (args[1] === 'pidof') return '4321';
    if (args[1] === 'cat') {
      calls += 1;
      return calls >= 2 ? '@webview_devtools_remote_4321' : '';
    }
    if (args[0] === 'forward') {
      forwarded.push(args);
      return '';
    }
    return '';
  };
  const fakeChromium = {
    connectOverCDP: async () => ({
      contexts: () => [{ pages: () => [{ ok: true }] }],
      close: async () => undefined,
    }),
  };
  const res = await attachWithRetry(fakeChromium, {
    adbFn: fakeAdb,
    sleepFn: async () => undefined,
    logFn: (m) => logs.push(m),
    attempts: 5,
    delayMs: 1,
  });
  assert.equal(res.page.ok, true);
  assert.equal(calls, 2);
  assert.ok(forwarded.some((a) => a.includes('localabstract:webview_devtools_remote_4321')));

  await assert.rejects(
    attachWithRetry(fakeChromium, {
      adbFn: (...args) => (args[1] === 'pidof' ? '' : ''),
      sleepFn: async () => undefined,
      logFn: (m) => logs.push(m),
      attempts: 2,
      delayMs: 1,
    }),
    /could not attach to the app WebView/,
  );
  assert.ok(logs.some((l) => /webview_devtools_remote/.test(l) || /pid=/.test(l)));
});

test('prepareBuildWww writes patched index.html to build copy without modifying tracked mobile/www/index.html', () => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'noyce-apk-www-'));
  try {
    const www = path.join(tmp, 'www');
    const buildWww = path.join(tmp, '.build-www');
    mkdirSync(www, { recursive: true });
    const origHtml = '<meta name="noyce-version" content="0.0.0"><meta name="noyce-update-key" content="">';
    writeFileSync(path.join(www, 'index.html'), origHtml);
    writeFileSync(path.join(tmp, 'app-ui.js'), '/* js */');
    writeFileSync(path.join(tmp, 'app.css'), '/* css */');

    prepareBuildWww({
      wwwDir: www,
      buildDir: buildWww,
      appJsPath: path.join(tmp, 'app-ui.js'),
      appCssPath: path.join(tmp, 'app.css'),
      version: '2.1.2',
      pubKey: 'abcd',
    });

    assert.equal(readFileSync(path.join(www, 'index.html'), 'utf8'), origHtml);
    const builtHtml = readFileSync(path.join(buildWww, 'index.html'), 'utf8');
    assert.match(builtHtml, /content="2\.1\.2"/);
    assert.match(builtHtml, /content="abcd"/);
    assert.equal(readFileSync(path.join(buildWww, 'app-ui.js'), 'utf8'), '/* js */');
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('openSeededChat opens the chat whose title is the seed prompt the stack writes to state.json', async () => {
  // Same keys stack.mjs writes: the chat is titled by its first prompt.
  const state = { seedPrompt: 'Harness seed message', seedReply: 'Fake reply to: Harness seed message' };
  const clicks = [];
  let open = false;
  const page = {
    clickText: async (t) => {
      clicks.push(t);
      if (typeof t === 'string' && 'Continue "Harness seed message"'.includes(t)) open = true;
      return open;
    },
    waitForText: async (t) => {
      if (!(open && t === state.seedReply)) throw new Error(`timed out waiting for ${t}`);
    },
  };
  await openSeededChat(page, state, { sleepFn: async () => undefined });
  assert.ok(clicks.includes('Harness seed message'), `clicked ${JSON.stringify(clicks)}`);

  await assert.rejects(openSeededChat(page, { seedReply: state.seedReply }), /seedPrompt/);
});

test('expectOnePageAfter passes only when the relaunch leaves one new console page', async () => {
  const page = (id) => ({ id, type: 'page' });
  const run = (after) => {
    let relaunched = false;
    return expectOnePageAfter(() => { relaunched = true; }, {
      list: async () => (relaunched ? after : [page('old')]),
      sleepFn: async () => undefined,
      timeoutMs: 20,
    });
  };
  assert.equal((await run([page('new')])).id, 'new');
  // The old activity's page still running next to the new one (the CI failure of PR 719).
  await assert.rejects(run([page('old'), page('new')]), /found 2/);
  // No relaunch happened: the check must not pass on the old page.
  await assert.rejects(run([page('old')]), /found 1/);
});
