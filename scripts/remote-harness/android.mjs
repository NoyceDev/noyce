#!/usr/bin/env node
// Android side of the harness (CI only; needs an emulator and the local stack from run.mjs --keep-up).
//
//   node scripts/remote-harness/android.mjs build     debug APK whose console is the local one
//   node scripts/remote-harness/android.mjs measure   install, cold open, chat open, relaunch, screenshots
//
// The emulator reaches the host's services through `adb reverse`, so the app sees 127.0.0.1 (a
// secure context; WebCrypto is unavailable on http://10.0.2.2) and every service address matches
// what the desktop published. The WebView is driven over its debug socket only to seed the test
// session and read when the console is ready; timings are taken from the host clock.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { ports, repoRoot, outDir } from './config.mjs';

const mobile = path.join(repoRoot, 'mobile');
const configPath = path.join(mobile, 'capacitor.config.json');
const apk = path.join(mobile, 'dist', `noyce-android-${JSON.parse(readFileSync(path.join(mobile, 'package.json'), 'utf8')).version}-debug.apk`);
const appId = 'dev.gnomcode.app';
const adb = (...args) => execFileSync('adb', args, { encoding: 'utf8', maxBuffer: 64 << 20 }).trim();

function build() {
  const original = readFileSync(configPath, 'utf8');
  const config = JSON.parse(original);
  config.server = { url: `http://127.0.0.1:${ports.console}/console`, androidScheme: 'http', cleartext: true, allowNavigation: ['127.0.0.1'] };
  config.android = { ...config.android, webContentsDebuggingEnabled: true, allowMixedContent: true };
  try {
    writeFileSync(configPath, `${JSON.stringify(config, null, 2)}\n`);
    execFileSync(process.execPath, [path.join(mobile, 'scripts', 'build-apk.mjs'), '--debug'], { stdio: 'inherit', env: { ...process.env, ANDROID_HOME: process.env.ANDROID_HOME || process.env.ANDROID_SDK_ROOT || '' } });
  } finally {
    writeFileSync(configPath, original);
  }
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const shot = (name) => {
  mkdirSync(outDir, { recursive: true });
  writeFileSync(path.join(outDir, `android-${name}.png`), execFileSync('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 64 << 20 }));
};

// Playwright's connectOverCDP cannot attach to an Android WebView (it sends
// Browser.setDownloadBehavior, which WebView rejects), so drive the page target directly.
export const cdpDriver = {
  async connectOverCDP(base) {
    let ws = null;
    let id = 0;
    const pending = new Map();
    // The activity can be recreated right after launch, which closes the old page target;
    // reopen against the current page target whenever the socket is gone.
    const open = async () => {
      const targets = await (await fetch(`${base}/json`, { signal: AbortSignal.timeout(10_000) })).json();
      const target = targets.find((t) => t.type === 'page' && t.webSocketDebuggerUrl);
      if (!target) throw new Error('no page target');
      const sock = new WebSocket(target.webSocketDebuggerUrl);
      await new Promise((resolve, reject) => {
        const t = setTimeout(() => reject(new Error('CDP websocket open timed out')), 10_000);
        sock.onopen = () => { clearTimeout(t); resolve(); };
        sock.onerror = () => { clearTimeout(t); reject(new Error('CDP websocket failed')); };
        sock.onclose = () => { clearTimeout(t); reject(new Error('CDP websocket closed before open')); };
      });
      sock.onmessage = (ev) => {
        const msg = JSON.parse(ev.data);
        const waiter = pending.get(msg.id);
        if (!waiter) return;
        pending.delete(msg.id);
        if (msg.error) waiter.reject(new Error(msg.error.message)); else waiter.resolve(msg.result);
      };
      sock.onclose = () => { for (const w of pending.values()) w.reject(new Error('CDP websocket closed')); pending.clear(); };
      ws = sock;
    };
    try { await open(); } catch { return { contexts: () => [{ pages: () => [] }], close: async () => undefined }; }
    const send = async (method, params = {}) => {
      if (!ws || ws.readyState !== 1) await open();
      return new Promise((resolve, reject) => {
        const mine = ++id;
        const timer = setTimeout(() => { pending.delete(mine); reject(new Error(`CDP ${method} timed out`)); }, 15_000);
        pending.set(mine, { resolve: (v) => { clearTimeout(timer); resolve(v); }, reject: (e) => { clearTimeout(timer); reject(e); } });
        ws.send(JSON.stringify({ id: mine, method, params }));
      });
    };
    const evaluate = async (expression) => {
      let r;
      for (let attempt = 0; ; attempt++) {
        try {
          r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
          break;
        } catch (err) {
          // The page can be replaced under us (activity recreated, reload); reconnect and retry.
          if (attempt >= 4 || !/websocket|timed out|no page target|fetch failed/i.test(err.message)) throw err;
          await sleep(500);
        }
      }
      if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text || 'evaluate failed');
      return r.result.value;
    };
    const waitUntil = async (expression, timeout) => {
      const end = Date.now() + timeout;
      for (;;) {
        let ok = false;
        try { ok = await evaluate(expression); } catch { /* page reloading */ }
        if (ok) return;
        if (Date.now() > end) throw new Error(`timed out waiting for ${expression.slice(0, 120)}`);
        await sleep(250);
      }
    };
    const textExpr = (t) => `(document.body && document.body.innerText || '').includes(${JSON.stringify(t)})`;
    const page = {
      setStorage: async (k, v) => {
        await waitUntil("location.protocol === 'http:' && location.hostname === '127.0.0.1'", 60_000).catch(async (e) => { throw new Error(`${e.message}; at ${await evaluate('location.href').catch(() => '?')}`); });
        return evaluate(`localStorage.setItem(${JSON.stringify(k)}, ${JSON.stringify(v)})`);
      },
      reload: () => send('Page.reload').catch(() => undefined), // the socket may drop mid-reload; the next call reconnects
      waitForVisible: (sel, { timeout = 30_000 } = {}) => waitUntil(`!!document.querySelector(${JSON.stringify(sel)})?.checkVisibility({ visibilityProperty: true })`, timeout),
      waitForSelector: (sel, { timeout = 30_000 } = {}) => waitUntil(`!!document.querySelector(${JSON.stringify(sel)})`, timeout),
      snapshot: () => evaluate("JSON.stringify({ href: location.href, keys: Object.keys(localStorage), pill: (document.querySelector('[data-testid=\"active-host-pill\"]') || {}).outerHTML || null, text: (document.body ? document.body.innerText : '').slice(0, 1500) })"),
      probe: (urls) => evaluate(`(async () => { const out = {}; for (const u of ${JSON.stringify(urls)}) { try { if (u.startsWith('ws')) { out[u] = await new Promise((res) => { const w = new WebSocket(u); const t = setTimeout(() => res('timeout'), 8000); w.onopen = () => { clearTimeout(t); w.close(); res('open'); }; w.onerror = () => { clearTimeout(t); res('error'); }; }); } else { const r = await fetch(u, { signal: AbortSignal.timeout(8000) }); out[u] = r.status; } } catch (e) { out[u] = String(e); } } return JSON.stringify(out); })()`),
      evaluate,
      hasText: (t) => evaluate(textExpr(t)),
      waitForText: (t, timeout = 60_000) => waitUntil(textExpr(t), timeout),
      clickText: (t) => evaluate(`(() => { const w = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT); let best = null; while (w.nextNode()) { const e = w.currentNode; if (e.children.length === 0 && (e.textContent || '').includes(${JSON.stringify(t)})) { best = e; break; } } if (!best) return false; (best.closest('button, a, [role=button], [role=link], li') || best).click(); return true; })()`),
    };
    return { contexts: () => [{ pages: () => [page] }], close: async () => { ws?.close(); } };
  },
};

export function findWebViewSocket(unixOutput, pid, packagePids = []) {
  if (typeof unixOutput !== 'string') return null;
  const candidates = new Set();
  if (pid) candidates.add(String(pid).trim());
  for (const p of packagePids) {
    if (p) candidates.add(String(p).trim());
  }
  for (const candidatePid of candidates) {
    if (!/^\d+$/.test(candidatePid)) continue;
    const exact = `webview_devtools_remote_${candidatePid}`;
    const re = new RegExp(`(?:^|[\\s@])${exact}(?=$|\\s)`);
    if (re.test(unixOutput)) return exact;
  }
  return null;
}

export async function attachWithRetry(chromium, {
  adbFn = adb,
  sleepFn = sleep,
  logFn = (msg) => console.error(msg),
  attempts = 180,
  delayMs = 500,
} = {}) {
  let lastPid = '';
  let lastSocket = null;
  let lastError = '';
  for (let i = 0; i < attempts; i++) {
    try {
      const pids = adbFn('shell', 'pidof', appId).trim().split(/\s+/).filter(Boolean);
      lastPid = pids[0] || '';
      // The emulator can kill the app when a system process it depends on restarts; start it again.
      if (!lastPid && i > 0 && i % 8 === 0) adbFn('shell', 'am', 'start', '-n', `${appId}/.MainActivity`);
      const unix = adbFn('shell', 'cat', '/proc/net/unix');
      lastSocket = findWebViewSocket(unix, lastPid, pids);
      if (lastSocket) {
        try { adbFn('forward', '--remove', 'tcp:9222'); } catch { /* not yet forwarded */ }
        adbFn('forward', 'tcp:9222', `localabstract:${lastSocket}`);
        const browser = await chromium.connectOverCDP('http://127.0.0.1:9222');
        const page = browser.contexts()[0]?.pages()[0];
        if (page) return { browser, page };
        await browser.close();
        lastError = 'CDP connected with no open page';
      } else {
        lastError = 'webview_devtools_remote socket not present';
      }
    } catch (err) {
      lastError = err instanceof Error ? err.message : String(err);
    }
    if (i % 10 === 0) {
      logFn(`[android-harness] waiting for WebView (${i + 1}/${attempts}): pid=${lastPid || 'none'} socket=${lastSocket || 'none'} reason=${lastError}`);
    }
    await sleepFn(delayMs);
  }
  logFn(`[android-harness] attach timed out: pid=${lastPid || 'none'} socket=${lastSocket || 'none'} reason=${lastError}`);
  throw new Error('could not attach to the app WebView');
}

function dumpLogcat() {
  try {
    const log = adb('logcat', '-d');
    mkdirSync(outDir, { recursive: true });
    writeFileSync(path.join(outDir, 'android-logcat-full.log'), `${log}\n`);
    const keep = /AndroidRuntime|FATAL|dev\.gnomcode|chromium|Capacitor|Console/;
    const filtered = log.split('\n').filter((l) => keep.test(l)).join('\n');
    writeFileSync(path.join(outDir, 'android-logcat.log'), `${filtered}\n`);
    console.error('[android-harness] filtered logcat:\n' + filtered.split('\n').slice(-150).join('\n'));
  } catch (err) {
    console.error('[android-harness] failed to read adb logcat:', err instanceof Error ? err.message : err);
  }
}

// A chat is titled by its first prompt, so the seeded chat is found by the seed prompt
// (Home shows it as `Continue "<prompt>"`, the Chats list as a row).
export async function openSeededChat(page, state, { sleepFn = sleep } = {}) {
  const title = state.seedPrompt;
  if (typeof title !== 'string' || !title) throw new Error('state.json has no seedPrompt to find the seeded chat by');
  await page.waitForText(state.seedReply, 15_000).catch(async () => {
    await page.clickText('Not now');
    await page.clickText(title);
    await page.waitForText(state.seedReply, 20_000).catch(async () => {
      await page.clickText('Chats');
      await sleepFn(1000);
      await page.clickText(title);
      await page.waitForText(state.seedReply, 40_000);
    });
  });
}

/** Console pages the WebView debug socket lists (every WebView of the app process, shown or not). */
export async function pageTargets(base = 'http://127.0.0.1:9222') {
  const targets = await (await fetch(`${base}/json`, { signal: AbortSignal.timeout(10_000) })).json();
  return targets.filter((t) => t.type === 'page');
}

/**
 * A relaunch must leave exactly one console page, a new one. A page the old activity left running
 * holds the Remote link and pairs as a second phone, so the one on screen cannot connect.
 */
export async function expectOnePageAfter(relaunch, { list = pageTargets, sleepFn = sleep, timeoutMs = 30_000 } = {}) {
  const before = new Set((await list()).map((t) => t.id));
  relaunch();
  const end = Date.now() + timeoutMs;
  let pages = [];
  for (;;) {
    pages = await list().catch(() => pages);
    if (pages.length === 1 && !before.has(pages[0].id)) return pages[0];
    if (Date.now() > end) break;
    await sleepFn(500);
  }
  throw new Error(`expected one new console page after the relaunch, found ${pages.length}: ${JSON.stringify(pages.map((t) => ({ id: t.id, old: before.has(t.id), description: t.description })))}`);
}

const pid = () => { try { return adb('shell', 'pidof', appId); } catch { return ''; } };
const onScreen = () => adb('shell', 'dumpsys', 'activity', 'activities').split('\n').some((l) => /(topResumedActivity|mResumedActivity)/.test(l) && l.includes(appId));
async function until(what, look, timeoutMs = 15_000) {
  const end = Date.now() + timeoutMs;
  while (!look()) {
    if (Date.now() > end) throw new Error(`timed out waiting until ${what}`);
    await sleep(250);
  }
}

/** Swiping back closes the chat, then leaves the app without ending it: it is there again at once. */
async function swipeBack(page, state, ready) {
  const before = pid();
  adb('shell', 'input', 'keyevent', 'KEYCODE_BACK');
  // The list is in the page behind an open chat too: only a visible one means the chat closed.
  await page.waitForVisible('[aria-label="Projects and chats"]', { timeout: 15_000 });
  if (!onScreen()) throw new Error('swiping back from a chat left the app');
  for (let i = 0; i < 4 && onScreen(); i++) { adb('shell', 'input', 'keyevent', 'KEYCODE_BACK'); await sleep(1500); }
  if (onScreen()) throw new Error('swiping back never left the app');
  await sleep(10_000);
  const t0 = Date.now();
  adb('shell', 'am', 'start', '-n', `${appId}/.MainActivity`);
  await until('the app is back', onScreen);
  await page.waitForSelector(ready, { timeout: 30_000 });
  if (pid() !== before) throw new Error('the app started again after a swipe back');
  return Date.now() - t0;
}

/** The notification of "Stay connected", and the app still at work behind another one. */
async function stayConnected(page, ready) {
  const service = () => adb('shell', 'dumpsys', 'activity', 'services', `${appId}/.StayConnectedService`);
  const posted = () => adb('shell', 'dumpsys', 'notification', '--noredact');
  const choose = (mode) => page.evaluate(`localStorage.setItem('noyce-stay-connected', '${mode}'), window.dispatchEvent(new Event('noyce-stay-changed')), true`);
  adb('shell', 'pm', 'grant', appId, 'android.permission.POST_NOTIFICATIONS');
  if (/isForeground=true/.test(service())) throw new Error('it is on before anybody chose it');
  await choose('always');
  await until('the notification is there', () => /isForeground=true/.test(service()) && /Connected to /.test(posted()));
  adb('shell', 'cmd', 'statusbar', 'expand-notifications');
  await sleep(1500);
  shot('stay-connected');
  adb('shell', 'cmd', 'statusbar', 'collapse');
  // What it says while an agent works, asked of the app itself: a live update from Android 16.
  const status = { face: 'working', title: 'Codex is working', text: 'Fix the cart', chip: '3 of 7', url: '/console', live: true, done: 3, of: 7 };
  await page.evaluate(`Capacitor.Plugins.WidgetBridge.setStatus({ json: ${JSON.stringify(JSON.stringify(status))} }).then((it) => it.on)`);
  await until('it says who works', () => posted().includes('Codex is working'));
  adb('shell', 'input', 'keyevent', 'KEYCODE_HOME');
  await sleep(3000);
  shot('live-update');
  adb('shell', 'cmd', 'statusbar', 'expand-notifications');
  await sleep(1500);
  shot('live-update-open');
  adb('shell', 'cmd', 'statusbar', 'collapse');
  const promoted = /PROMOTED_ONGOING/.test(posted());
  writeFileSync(path.join(outDir, 'android-notification.json'), JSON.stringify({ promoted, sdk: adb('shell', 'getprop', 'ro.build.version.sdk_full').trim(), notification: posted() }, null, 2));
  if (!promoted) throw new Error('Android did not promote the status to a live update');
  await sleep(30_000);
  if (!(await page.evaluate(`!!document.querySelector(${JSON.stringify(ready)})`))) throw new Error('the link did not hold in the background');
  adb('shell', 'am', 'start', '-n', `${appId}/.MainActivity`);
  await until('the app is back', onScreen);
  await choose('off');
  await until('the notification is gone', () => !/isForeground=true/.test(service()));
}

const current = { page: null };
async function measure() {
  try {
    const state = JSON.parse(readFileSync(path.join(outDir, 'state.json'), 'utf8'));
    const chromium = cdpDriver;
    for (const port of [ports.api, ports.relay, ports.console]) adb('reverse', `tcp:${port}`, `tcp:${port}`);
    // A slow machine makes Android say "System UI isn't responding" over the app, and that box takes every press.
    adb('shell', 'settings', 'put', 'global', 'hide_error_dialogs', '1');
    adb('shell', 'am', 'broadcast', '-a', 'android.intent.action.CLOSE_SYSTEM_DIALOGS');
    adb('install', '-r', apk);
    const key = `sb-${new URL(state.supabaseUrl).hostname.split('.')[0]}-auth-token`;
    const ready = '[data-testid="active-host-pill"][data-state="ready"]';
    const timings = { platform: 'android-emulator' };

    // First launch: sign in the test user (storage seed) and let the phone pair with the desktop.
    adb('shell', 'am', 'start', '-n', `${appId}/.MainActivity`);
    console.error('[android-harness] launched, attaching');
    let { browser, page } = await attachWithRetry(chromium);
    current.page = page;
    console.error('[android-harness] attached, seeding session');
    await page.setStorage(key, JSON.stringify(state.session));
    await page.reload();
    await page.waitForSelector(ready, { timeout: 120_000 });
    shot('paired');
    await browser.close();

    // Cold open: process killed, launched again, clock stops when the console reports ready.
    adb('shell', 'am', 'force-stop', appId);
    await sleep(1000);
    const t0 = Date.now();
    adb('shell', 'am', 'start', '-n', `${appId}/.MainActivity`);
    ({ browser, page } = await attachWithRetry(chromium));
    current.page = page;
    await page.waitForSelector(ready, { timeout: 120_000 });
    timings.coldOpenToReadyMs = Date.now() - t0;
    shot('cold-open');

    // Chat open: the seeded chat is the first conversation in the list.
    const t1 = Date.now();
    await openSeededChat(page, state);
    timings.chatOpenMs = Date.now() - t1;
    shot('chat-open');

    timings.backAfterSwipeMs = await swipeBack(page, state, ready);
    await stayConnected(page, ready);

    // Relaunch: the app does not handle a font size change itself, so Android recreates the activity.
    try {
      await expectOnePageAfter(() => adb('shell', 'settings', 'put', 'system', 'font_scale', '1.15'));
      await page.waitForSelector(ready, { timeout: 120_000 });
      shot('relaunched');
    } finally {
      adb('shell', 'settings', 'put', 'system', 'font_scale', '1.0');
    }
    await browser.close();
    writeFileSync(path.join(outDir, 'android-timings.json'), `${JSON.stringify(timings, null, 2)}\n`);
    console.log(JSON.stringify(timings));
  } catch (err) {
    try { shot('failure'); } catch { /* emulator gone */ }
    try { console.error('[android-harness] page targets:', JSON.stringify((await pageTargets()).map((t) => ({ id: t.id, url: t.url, description: t.description })))); } catch { /* no debug socket */ }
    try { console.error('[android-harness] page snapshot:', await current.page?.snapshot()); } catch (e) { console.error('[android-harness] snapshot failed:', e instanceof Error ? e.message : e); }
    try {
      const st = JSON.parse(readFileSync(path.join(outDir, 'state.json'), 'utf8'));
      // The relay is probed over WebSocket only: the console's CSP allows no plain HTTP to it, so a
      // fetch of its /health always reads "Failed to fetch" from the page.
      console.error('[android-harness] probe:', await current.page?.probe([`${st.supabaseUrl}/auth/v1/health`, `${st.relayUrl}/harness-probe-room-0000?role=phone`]));
    } catch (e) { console.error('[android-harness] probe failed:', e instanceof Error ? e.message : e); }
    dumpLogcat();
    throw err;
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const command = process.argv[2];
  if (command === 'build') build();
  else if (command === 'measure') await measure().catch((err) => { console.error('[android-harness] failed:', err instanceof Error ? err.stack : err); process.exit(1); });
  else { console.error('usage: android.mjs build|measure'); process.exit(2); }
}
