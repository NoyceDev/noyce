#!/usr/bin/env node
// Drives the installed macOS desktop app on a CI runner (real Apple hardware) and checks the fixes
// for issues #578 (menu bar icon size), #579 (noyce command on PATH), #580 (title bar in full screen)
// and #581 (Report a problem checkboxes). Screenshots go to --out for a person to look at.
//
//   node scripts/smoke/desktop-mac-smoke.mjs --app /Applications/Noyce.app --out smoke-shots --version 2.0.1
//
// Needs playwright-core resolvable (npm i --no-save playwright-core). The packaged app's fuses block
// --inspect, so Playwright attaches over Chromium's remote debugging port instead.
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { chromium } from 'playwright-core';

const arg = (name, fallback) => { const i = process.argv.indexOf(name); return i > 0 ? process.argv[i + 1] : fallback; };
const app = arg('--app', '/Applications/Noyce.app');
const out = path.resolve(arg('--out', 'smoke-shots'));
const version = arg('--version', '');
mkdirSync(out, { recursive: true });

const failures = [];
const check = (ok, message) => { console.log(`${ok ? 'PASS' : 'FAIL'}: ${message}`); if (!ok) failures.push(message); };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sh = (cmd, args, opts = {}) => execFileSync(cmd, args, { encoding: 'utf8', ...opts }).trim();

// #578: the menu bar icon is an 18 pt template image with a Retina copy.
const resources = path.join(app, 'Contents', 'Resources');
for (const [name, size] of [['noyce-trayTemplate.png', 18], ['noyce-trayTemplate@2x.png', 36]]) {
  const file = path.join(resources, name);
  if (!existsSync(file)) { check(false, `${name} is in the app`); continue; }
  const dims = sh('sips', ['-g', 'pixelWidth', '-g', 'pixelHeight', file]);
  check(dims.includes(`pixelWidth: ${size}`) && dims.includes(`pixelHeight: ${size}`), `${name} is ${size}x${size}`);
}

const port = 9333;
const child = spawn(path.join(app, 'Contents', 'MacOS', 'noyce-desktop'), [`--remote-debugging-port=${port}`], { stdio: 'ignore', detached: true });
let browser;
try {
  for (let i = 0; i < 60 && !browser; i++) {
    try { browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`); } catch { await sleep(1000); }
  }
  if (!browser) throw new Error('The desktop app did not open its debugging port within 60 s.');
  let page;
  for (let i = 0; i < 60 && !page; i++) {
    page = browser.contexts().flatMap((c) => c.pages()).find((p) => /127\.0\.0\.1/.test(p.url()));
    if (!page) await sleep(1000);
  }
  if (!page) throw new Error('The app window never loaded the local console.');
  await page.locator('.titlebar').waitFor({ timeout: 60000 });
  await sleep(6000); // past the one-time "Use Noyce from your terminal?" offer, so it shows in the screenshot
  sh('screencapture', ['-x', path.join(out, '1-desktop-menu-bar.png')]);

  // #580: the title bar reserves room for the traffic lights only outside full screen.
  const padding = () => page.locator('.titlebar').evaluate((el) => parseFloat(getComputedStyle(el).paddingLeft));
  check(await padding() >= 80, `windowed title bar leaves room for the window buttons (${await padding()} px)`);
  // The Browser domain lives on the browser-level session; the page session gives the target id.
  const { targetInfo } = await (await page.context().newCDPSession(page)).send('Target.getTargetInfo');
  const cdp = await browser.newBrowserCDPSession();
  const { windowId } = await cdp.send('Browser.getWindowForTarget', { targetId: targetInfo.targetId });
  await cdp.send('Browser.setWindowBounds', { windowId, bounds: { windowState: 'fullscreen' } });
  await page.waitForFunction(() => document.documentElement.classList.contains('gc-desktop-fullscreen'), null, { timeout: 15000 }).catch(() => {});
  await sleep(1500);
  await page.screenshot({ path: path.join(out, '2-fullscreen-titlebar.png'), clip: { x: 0, y: 0, width: 900, height: 60 } });
  check(await padding() < 40, `full-screen title bar starts at the edge (${await padding()} px)`);
  await cdp.send('Browser.setWindowBounds', { windowId, bounds: { windowState: 'normal' } });
  await sleep(1500);

  // #581: Report a problem checkboxes keep their size.
  await page.getByRole('button', { name: 'Report a problem' }).first().click();
  const dialog = page.getByRole('dialog');
  for (const name of ['Include Noyce logs', 'Include device details']) {
    const box = await dialog.getByRole('checkbox', { name }).boundingBox();
    check(Boolean(box) && box.width <= 24, `"${name}" checkbox is ${box ? Math.round(box.width) : '?'} px wide`);
  }
  await page.screenshot({ path: path.join(out, '3-report-a-problem.png') });

  // #579: Settings > General adds the noyce command, and a new login shell finds it.
  await dialog.getByRole('button', { name: 'General' }).click();
  const add = dialog.getByRole('button', { name: 'Add command' });
  await add.waitFor({ timeout: 15000 });
  await page.screenshot({ path: path.join(out, '4-settings-before.png') });
  await add.click();
  await dialog.getByText('Added', { exact: true }).waitFor({ timeout: 20000 });
  await page.screenshot({ path: path.join(out, '5-settings-after.png') });
  const reported = sh('/bin/zsh', ['-lc', 'command -v noyce && noyce --version']);
  check(reported.includes('/usr/local/bin/noyce'), `a new shell finds noyce at /usr/local/bin/noyce`);
  check(!version || reported.includes(`noyce ${version}`), `noyce --version prints ${version || 'a version'} (${reported.split('\n').pop()})`);
} catch (error) {
  check(false, error.message);
} finally {
  try { sh('screencapture', ['-x', path.join(out, '9-final.png')]); } catch { /* best effort */ }
  await browser?.close().catch(() => {});
  try { process.kill(-child.pid); } catch { /* already gone */ }
}

writeFileSync(path.join(out, 'result.txt'), failures.length ? failures.join('\n') : 'all checks passed');
if (failures.length) { console.error(`${failures.length} check(s) failed`); process.exit(1); }
console.log('all macOS desktop checks passed');
