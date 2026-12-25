#!/usr/bin/env node
// Updates the Android app on a running emulator, the way a person does, and checks each refusal:
//   1. a changed download is thrown away;
//   2. an app signed by somebody else is refused by Android;
//   3. Android asks for its switch; closing its installer changes nothing;
//   4. the update is installed, and the new version opens.
// On an emulator whose browser engine is too old for the console it checks that the app says so instead.
//
//   node scripts/smoke/android-update-smoke.mjs --old <apk> --new <apk> --foreign <apk> --to 2.5.3 --key <pem> --site http://127.0.0.1:8098
//
// --foreign is the new app signed with another key; --site is the built website (next start). All apps are
// debug builds that open http://localhost:8099 (NOYCE_TEST_SITE in mobile/scripts/build-apk.mjs) over adb:
// this script, which passes the website on and answers for the release files itself.
import { execFileSync } from 'node:child_process';
import { createHash, createPrivateKey, sign } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import http from 'node:http';
import path from 'node:path';

const arg = (name) => { const i = process.argv.indexOf(name); if (i < 0) throw new Error(`Missing ${name}`); return process.argv[i + 1]; };
const [oldApk, newApk, foreignApk, to, site] = [arg('--old'), arg('--new'), arg('--foreign'), arg('--to'), arg('--site')];
const key = createPrivateKey(readFileSync(arg('--key')));
const APP = 'dev.gnomcode.app';
const PORT = 8099;
const adb = (...args) => execFileSync('adb', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, timeout: 180_000 });
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const log = (line) => console.log(`${new Date().toISOString().slice(11, 19)} ${line}`);

let offered = { file: newApk, changed: false };
const server = http.createServer((req, res) => {
  if (!['/downloads/latest.json', '/noyce.apk'].includes(req.url)) {
    const { 'accept-encoding': _, ...headers } = req.headers;
    const passed = http.request(site + req.url, { method: req.method, headers }, (answer) => { res.writeHead(answer.statusCode, answer.headers); answer.pipe(res); });
    passed.on('error', () => res.destroy());
    return void req.pipe(passed);
  }
  const bytes = readFileSync(offered.file);
  const sha256 = createHash('sha256').update(bytes).digest('hex');
  if (req.url !== '/noyce.apk') {
    const asset_signature = sign(null, Buffer.from(`noyce-update-asset:v1\n${to}\nandroid\n${sha256}`), key).toString('hex');
    return void res.end(JSON.stringify({ version: to, platforms: { android: { url: `http://localhost:${PORT}/noyce.apk`, sha256, asset_signature } } }));
  }
  if (offered.changed) bytes[bytes.length >> 1] ^= 1;
  res.end(bytes);
});
await new Promise((done) => server.listen(PORT, '127.0.0.1', done));

async function until(what, check, seconds = 60) {
  const end = Date.now() + seconds * 1000;
  let last;
  while (Date.now() < end) {
    try { last = await check(); if (last) return last; } catch (error) { last = String(error.message).slice(0, 300); }
    await sleep(700);
  }
  throw new Error(`Timed out: ${what} (last: ${JSON.stringify(last)})`);
}

const installed = () => adb('shell', 'dumpsys', 'package', APP).match(/versionName=(\S+)/)?.[1];
const openApp = () => adb('shell', 'am', 'start', '-n', `${APP}/.MainActivity`);

/** Evaluates `code` in the app's page. */
async function page(code) {
  const pid = adb('shell', 'pidof', APP).trim();
  adb('forward', 'tcp:9335', `localabstract:webview_devtools_remote_${pid}`);
  const target = (await (await fetch('http://127.0.0.1:9335/json', { signal: AbortSignal.timeout(10_000) })).json()).find((it) => it.type === 'page');
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  const late = (fail) => setTimeout(() => { socket.close(); fail(new Error('the page did not answer')); }, 15_000);
  await new Promise((done, fail) => { late(fail); socket.onopen = done; socket.onerror = () => fail(new Error('no devtools')); });
  const answer = new Promise((done, fail) => { late(fail); socket.onmessage = (event) => done(JSON.parse(event.data)); });
  socket.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression: `JSON.stringify(${code})`, returnByValue: true } }));
  const { result } = await answer;
  socket.close();
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description);
  return result.result.value === undefined ? undefined : JSON.parse(result.result.value);
}
const update = () => page('window.noyceShellUpdate.status');
const state = (want, seconds) => until(`the update is ${want}`, async () => { const it = await update(); return it.state === want ? it : null; }, seconds);
/** Presses a button of the app's own update notice. */
const press = (label) => until(`the button ${label}`, () => page(`(() => { const b = [...document.querySelectorAll('[data-testid="update-notice"] button')].find((it) => it.textContent === ${JSON.stringify(label)}); b?.click(); return Boolean(b); })()`));

/**
 * Presses what Android itself shows, by its text or its class, until it is gone: a dialog that slides in
 * misses a tap, and Android's installer ignores the taps of this emulator, so then the keyboard does it.
 */
async function tap(match, { once = false } = {}) {
  let taps = 0;
  await until(`${match} is on the screen and can be pressed`, async () => {
    // The file of the last look stays when a look fails.
    adb('shell', 'rm', '-f', '/sdcard/ui.xml');
    adb('shell', 'uiautomator', 'dump', '/sdcard/ui.xml');
    const node = adb('exec-out', 'cat', '/sdcard/ui.xml').match(/<node [^>]*>/g)?.find((it) => match.test(it));
    if (!node) return taps > 0;
    if (taps < 2) {
      const [x1, y1, x2, y2] = node.match(/bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/).slice(1).map(Number);
      adb('shell', 'input', 'tap', String((x1 + x2) >> 1), String((y1 + y2) >> 1));
      taps += 1;
    } else {
      adb('shell', 'input', 'keyevent', /focused="true"/.test(node) ? 'ENTER' : 'TAB');
    }
    await sleep(1500);
    return once;
  }, 90);
}
const shot = (name) => { if (process.env.SMOKE_OUT) { mkdirSync(process.env.SMOKE_OUT, { recursive: true }); writeFileSync(path.join(process.env.SMOKE_OUT, `${name}.png`), execFileSync('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 64 * 1024 * 1024 })); } };

const UPDATE = /text="(Update|Install|Update anyway)"/i;
const CANCEL = /text="Cancel"/i;
let failed = '';
try {
  adb('reverse', `tcp:${PORT}`, `tcp:${PORT}`);
  try { adb('uninstall', APP); } catch { /* not installed */ }
  offered = { file: newApk, changed: true };
  adb('install', oldApk);
  const from = installed();
  openApp();
  // Android 11's own browser engine is older than the console needs; phones get a newer one from the Play Store.
  if (await until('the app shows a page', () => page('Number(/Chrome\\/(\\d+)/.exec(navigator.userAgent)[1])')) < 111) {
    await until('the app says what to update', () => page("document.body.innerText.includes('Update Android System WebView')"));
    shot('old-webview');
    log('PASS a phone with an old browser engine is told how to update it');
    process.exit(0);
  }
  await until('the app has its updater', () => page('Boolean(window.noyceShellUpdate)'));
  await sleep(6000);
  await page('void window.noyceShellUpdate.check({ manual: true })');
  const refused = await state('error');
  if (!/damaged or changed/.test(refused.error)) throw new Error(refused.error);
  log('PASS a changed download is thrown away');

  offered = { file: foreignApk, changed: false };
  await page('void window.noyceShellUpdate.check({ manual: true })');
  const foreign = await until('the other key is refused', async () => { const it = await update(); return it.state === 'error' && /another source/.test(it.error) && it; }, 90);
  if (installed() !== from) throw new Error('An app signed by somebody else was installed');
  log(`PASS an app signed with another key is refused before Android is asked (${foreign.error})`);

  offered = { file: newApk, changed: false };
  await page('void window.noyceShellUpdate.check({ manual: true })');
  await state('ready', 90);
  shot('1-ready');
  await press('Install');
  await state('allow');
  shot('2-allow');
  await press('Open the switch');
  await tap(/checkable="true"/, { once: true });
  await sleep(1000);
  shot('3-switch');
  adb('shell', 'input', 'keyevent', 'BACK');
  await tap(CANCEL);
  const closed = await until('closing the installer is explained', async () => { const it = await update(); return it.state === 'ready' && it.error && it; });
  if (!/Nothing was changed/.test(closed.error) || installed() !== from) throw new Error(closed.error);
  shot('4-cancelled');
  log("PASS closing Android's installer changes nothing and the update stays ready");

  await press('Install');
  await tap(UPDATE);
  await until('the new version is installed', () => installed() === to, 120);
  openApp();
  await until('the new version opens', async () => (await update()).current === to, 90);
  shot('5-updated');
  log(`PASS ${from} is now ${to}`);
} catch (error) {
  failed = error.stack;
  console.error(`FAIL ${failed}`);
  try { shot('failed'); console.error(JSON.stringify(await page('[location.href, document.body.innerText.slice(0, 300), window.noyceShellUpdate?.status]'))); } catch { /* the app is not open */ }
}
try {
  const said = adb('shell', 'logcat', '-d', '-v', 'time').split('\n');
  if (process.env.SMOKE_OUT) writeFileSync(path.join(process.env.SMOKE_OUT, 'logcat.txt'), said.join('\n'));
  const telling = /AndroidRuntime|ActivityManager.*(Killing|Force stopping|died|crash)|PackageInstaller|INSTALL_|obscur|untrusted touch|Dropping/i;
  if (failed) console.error(said.filter((it) => telling.test(it)).slice(-60).join('\n'));
} catch { /* no phone */ }
server.close();
process.exit(failed ? 1 : 0);
