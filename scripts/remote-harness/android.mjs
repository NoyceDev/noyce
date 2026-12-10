#!/usr/bin/env node
// Android side of the harness (CI only; needs an emulator and the local stack from run.mjs --keep-up).
//
//   node scripts/remote-harness/android.mjs build     debug APK whose console is the local one
//   node scripts/remote-harness/android.mjs measure   install, cold open, chat open, screenshots
//
// The emulator reaches the host's services through `adb reverse`, so the app sees 127.0.0.1 (a
// secure context; WebCrypto is unavailable on http://10.0.2.2) and every service address matches
// what the desktop published. The WebView is driven over its debug socket only to seed the test
// session and read when the console is ready; timings are taken from the host clock.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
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

async function attach(chromium) {
  for (let i = 0; i < 100; i++) {
    try {
      const pid = adb('shell', 'pidof', appId).split(/\s+/)[0];
      if (pid) {
        adb('forward', 'tcp:9222', `localabstract:webview_devtools_remote_${pid}`);
        const browser = await chromium.connectOverCDP('http://127.0.0.1:9222');
        const page = browser.contexts()[0]?.pages()[0];
        if (page) return { browser, page };
        await browser.close();
      }
    } catch { /* WebView not up yet */ }
    await sleep(200);
  }
  throw new Error('could not attach to the app WebView');
}

async function measure() {
  const state = JSON.parse(readFileSync(path.join(outDir, 'state.json'), 'utf8'));
  const { chromium } = createRequire(path.join(repoRoot, 'web', 'package.json'))('@playwright/test');
  for (const port of [ports.api, ports.relay, ports.console]) adb('reverse', `tcp:${port}`, `tcp:${port}`);
  adb('install', '-r', apk);
  const key = `sb-${new URL(state.supabaseUrl).hostname.split('.')[0]}-auth-token`;
  const ready = '[data-testid="active-host-pill"][data-state="ready"]';
  const timings = { platform: 'android-emulator' };

  // First launch: sign in the test user (storage seed) and let the phone pair with the desktop.
  adb('shell', 'am', 'start', '-n', `${appId}/.MainActivity`);
  let { browser, page } = await attach(chromium);
  await page.evaluate(([k, v]) => localStorage.setItem(k, v), [key, JSON.stringify(state.session)]);
  await page.reload();
  await page.waitForSelector(ready, { state: 'attached', timeout: 120_000 });
  shot('paired');
  await browser.close();

  // Cold open: process killed, launched again, clock stops when the console reports ready.
  adb('shell', 'am', 'force-stop', appId);
  await sleep(1000);
  const t0 = Date.now();
  adb('shell', 'am', 'start', '-n', `${appId}/.MainActivity`);
  ({ browser, page } = await attach(chromium));
  await page.waitForSelector(ready, { state: 'attached', timeout: 120_000 });
  timings.coldOpenToReadyMs = Date.now() - t0;
  shot('cold-open');

  // Chat open: the seeded chat is the first conversation in the list.
  const t1 = Date.now();
  await page.getByText(state.seedReply, { exact: false }).first().waitFor({ timeout: 60_000 }).catch(async () => {
    await page.getByText(state.seedChatTitle, { exact: false }).first().click();
    await page.getByText(state.seedReply, { exact: false }).first().waitFor({ timeout: 60_000 });
  });
  timings.chatOpenMs = Date.now() - t1;
  shot('chat-open');
  await browser.close();
  writeFileSync(path.join(outDir, 'android-timings.json'), `${JSON.stringify(timings, null, 2)}\n`);
  console.log(JSON.stringify(timings));
}

const command = process.argv[2];
if (command === 'build') build();
else if (command === 'measure') await measure();
else { console.error('usage: android.mjs build|measure'); process.exit(2); }
