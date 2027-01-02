#!/usr/bin/env node
// Drives the installed macOS desktop app on a CI runner (real Apple hardware) and checks the fixes
// for issues #578 (menu bar icon size), #579 (noyce command on PATH), #580 (title bar in full screen)
// and #581 (Report a problem checkboxes). Screenshots go to --out for a person to look at.
//
//   node scripts/smoke/desktop-mac-smoke.mjs --app /Applications/Noyce.app --out smoke-shots --version 2.0.1
//
// Needs playwright-core resolvable (npm i --no-save playwright-core@1.64.1, the version ci.yml installs). The packaged app's fuses block
// --inspect, so Playwright attaches over Chromium's remote debugging port instead.
// CI installs playwright-core next to this script (npm i --prefix scripts/smoke playwright-core@1).
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import os from 'node:os';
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
for (const [name, size] of [['jake-tray/watching-0Template.png', 18], ['jake-tray/watching-0Template@2x.png', 36]]) {
  const file = path.join(resources, name);
  if (!existsSync(file)) { check(false, `${name} is in the app`); continue; }
  const dims = sh('sips', ['-g', 'pixelWidth', '-g', 'pixelHeight', file]);
  check(dims.includes(`pixelWidth: ${size}`) && dims.includes(`pixelHeight: ${size}`), `${name} is ${size}x${size}`);
}

// A hang must fail the job with screenshots, not wait for the runner's six-hour limit.
setTimeout(() => {
  try { sh('screencapture', ['-x', path.join(out, '9-timeout.png')]); } catch { /* best effort */ }
  writeFileSync(path.join(out, 'result.txt'), 'timed out after 5 minutes');
  console.error('FAIL: the smoke test did not finish within 5 minutes');
  process.exit(1);
}, 5 * 60 * 1000).unref();

// The one-time "Use Noyce from your terminal?" offer is a sheet on macOS and blocks the window;
// mark it as shown so the test drives Settings instead. (Its screenshot is not needed here.)
// The desktop keeps its data under its pre-rename id, gnomcode-desktop.
{
  const dir = path.join(os.homedir(), 'Library', 'Application Support', 'gnomcode-desktop');
  mkdirSync(dir, { recursive: true });
  writeFileSync(path.join(dir, 'cli-offered'), 'offered');
}

const port = 9333;
// No update check and no price list download: this run asks the website for nothing.
const child = spawn(path.join(app, 'Contents', 'MacOS', 'noyce-desktop'), [`--remote-debugging-port=${port}`], { stdio: 'ignore', detached: true, env: { ...process.env, NOYCE_AUTO_UPDATE: '0' } });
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
  await sleep(3000);
  // A fresh install opens the setup wizard; skip it so the rest of the app can be reached.
  const setup = page.locator('.setup-backdrop');
  if (await setup.isVisible().catch(() => false)) {
    await setup.getByRole('button', { name: /^Close setup/ }).click();
    await setup.waitFor({ state: 'hidden', timeout: 10000 }).catch(() => {});
  }
  sh('screencapture', ['-x', path.join(out, '1-desktop-menu-bar.png')]);

  // #580: the title bar reserves room for the traffic lights only outside full screen.
  const padding = () => page.locator('.titlebar').evaluate((el) => parseFloat(getComputedStyle(el).paddingLeft));
  check(await padding() >= 80, `windowed title bar leaves room for the window buttons (${await padding()} px)`);
  // Enter native full screen the way a person does, through the window itself (System Events),
  // falling back to the Ctrl+Cmd+F shortcut. Each attempt has a time limit so nothing can hang.
  const osa = (script) => { try { sh('osascript', ['-e', script], { timeout: 20000 }); return true; } catch (e) { console.log(`osascript: ${String(e.stderr || e.message).trim()}`); return false; } };
  const fullScreen = (on) => osa(`tell application "System Events" to tell (first process whose name is "Noyce") to set value of attribute "AXFullScreen" of window 1 to ${on}`)
    || osa(`tell application "System Events" to tell (first process whose name is "Noyce") to keystroke "f" using {control down, command down}`);
  osa('tell application "Noyce" to activate');
  fullScreen(true);
  await page.waitForFunction(() => document.documentElement.classList.contains('gc-desktop-fullscreen'), null, { timeout: 15000 }).catch(() => {});
  await sleep(1500);
  await page.screenshot({ path: path.join(out, '2-fullscreen-titlebar.png'), clip: { x: 0, y: 0, width: 900, height: 60 } });
  check(await padding() < 40, `full-screen title bar starts at the edge (${await padding()} px)`);
  fullScreen(false);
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
  // Stop the app and everything it started (helpers, the daemon). On arm64 runners 2.1.1 outlived
  // SIGTERM and the live child kept this script from exiting, so escalate and say so in the log.
  const alive = () => { try { process.kill(-child.pid, 0); return true; } catch { return false; } };
  try { process.kill(-child.pid, 'SIGTERM'); } catch { /* already gone */ }
  for (let i = 0; i < 20 && alive(); i++) await sleep(500);
  if (alive()) {
    console.log('NOTE: the desktop app ignored SIGTERM for 10 s; sending SIGKILL');
    try { process.kill(-child.pid, 'SIGKILL'); } catch { /* already gone */ }
  }
  child.unref();
}

writeFileSync(path.join(out, 'result.txt'), failures.length ? failures.join('\n') : 'all checks passed');
if (failures.length) { console.error(`${failures.length} check(s) failed`); process.exit(1); }
console.log('all macOS desktop checks passed');
process.exit(0);
