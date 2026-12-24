import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { mkdir, rm, writeFile } from 'node:fs/promises';
import { seedDemo } from '../e2e/demo-data';
import { type Daemon, startDaemon } from '../e2e/daemon';
import { seedRepo } from './repo';
import { test as base, type Locator, type Page } from '@playwright/test';

// Shared helpers for the README clips: a fixed clock, a visible cursor and human-paced moves.
export const BASE = process.env.NOYCE_README_URL || 'http://127.0.0.1:3000';
const FROZEN = new Date('2026-12-05T10:30:00');

export type Shape = { width: number; height: number; scale?: number };

// A real daemon on a scratch home, started only by clips that ask for it (NOYCE_README_SCRATCH holds
// the throwaway home and repos). Never the owner's ~/.noyce.
export const test = base.extend<{ shape: Shape }, { daemon: Daemon; fresh: Daemon }>({
  daemon: [
    async ({}, use) => {
      const daemon = await startDaemon({ seedWith: seedScratch });
      await use(daemon);
      await daemon.stop();
    },
    { scope: 'worker' },
  ],
  fresh: [
    async ({}, use) => {
      const daemon = await startDaemon({ seedWith: seedScratch, setup: 'fresh' });
      await use(daemon);
      await daemon.stop();
    },
    { scope: 'worker' },
  ],
  shape: [{ width: 1280, height: 800 }, { option: true }],
  page: async ({ browser, shape }, use, testInfo) => {
    const context = await browser.newContext({
      viewport: { width: shape.width, height: shape.height },
      deviceScaleFactor: shape.scale ?? 1,
      colorScheme: 'dark',
      hasTouch: shape.width < 700,
    });
    const page = await context.newPage();
    t0 = Date.now() / 1000;
    marked = 0;
    page.setDefaultTimeout(8000);
    // Lossless screencast frames (not Playwright's low-bitrate video): static regions stay
    // bit-identical from frame to frame, which is what lets the final animations stay small.
    const out = process.env.NOYCE_README_OUT || './readme-record/out';
    const frames = `${out}/frames-${testInfo.title}`;
    await rm(frames, { recursive: true, force: true });
    await mkdir(frames, { recursive: true });
    const cdp = await context.newCDPSession(page);
    const shots: { file: string; t: number }[] = [];
    cdp.on('Page.screencastFrame', (frame) => {
      if (!shots.length) firstFrame = frame.metadata.timestamp ?? Date.now() / 1000;
      const file = `${frames}/${String(shots.length).padStart(5, '0')}.png`;
      shots.push({ file, t: frame.metadata.timestamp ?? Date.now() / 1000 });
      writeFileSync(file, Buffer.from(frame.data, 'base64'));
      cdp.send('Page.screencastFrameAck', { sessionId: frame.sessionId }).catch(() => {});
    });
    await cdp.send('Page.startScreencast', { format: 'png', everyNthFrame: 1 });
    await page.clock.setFixedTime(FROZEN);
    await page.addInitScript(() => {
      const add = () => {
        if (document.getElementById('rr-cursor') || !document.body) return;
        const dot = document.createElement('div');
        dot.id = 'rr-cursor';
        dot.style.cssText = 'position:fixed;left:-40px;top:-40px;width:18px;height:18px;margin:-9px 0 0 -9px;border-radius:50%;background:rgba(255,255,255,.55);border:2px solid #C9F24B;z-index:2147483647;pointer-events:none;transition:transform .08s';
        document.body.appendChild(dot);
        addEventListener('mousemove', (e) => { dot.style.left = e.clientX + 'px'; dot.style.top = e.clientY + 'px'; }, true);
        addEventListener('mousedown', () => { dot.style.transform = 'scale(.7)'; }, true);
        addEventListener('mouseup', () => { dot.style.transform = 'scale(1)'; }, true);
      };
      addEventListener('DOMContentLoaded', add);
      setInterval(add, 500);
    });
    await use(page);
    await writeFile(`${process.env.NOYCE_README_OUT || './readme-record/out'}/${testInfo.title}.json`, JSON.stringify({ start: Math.max(0, marked - firstFrame) }));
    await cdp.send('Page.stopScreencast').catch(() => {});
    await page.close();
    // Constant 30 fps lossless master from the timed frames.
    const end = Date.now() / 1000;
    const list = shots.map((x, i) => `file '${x.file}'\nduration ${Math.max(0.01, (shots[i + 1]?.t ?? end) - x.t).toFixed(4)}`).join('\n');
    writeFileSync(`${frames}/list.txt`, list + `\nfile '${shots[shots.length - 1]?.file}'\n`);
    execFileSync('ffmpeg', ['-v', 'error', '-y', '-f', 'concat', '-safe', '0', '-i', `${frames}/list.txt`, '-vf', 'fps=30', '-c:v', 'ffv1', '-an', `${out}/${testInfo.title}.mkv`]);
    await rm(frames, { recursive: true, force: true });
    await context.close();
  },
});

export async function openDemo(page: Page, hash = '') {
  await page.goto(`${BASE}/demo?theme=black${hash}`);
  await page.getByText('What are we building today?').waitFor();
  await hold(page, 700);
}

export const hold = (page: Page, ms = 800) => page.waitForTimeout(ms);

let pos = { x: 640, y: 400 };
/** Glide the cursor to the middle of an element and click it. */
export async function click(page: Page, target: Locator, pause = 700) {
  await target.scrollIntoViewIfNeeded();
  const box = await target.boundingBox();
  if (!box) throw new Error('target not visible');
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  await page.mouse.move(x, y, { steps: 22 });
  pos = { x, y };
  await page.waitForTimeout(150);
  await page.mouse.down();
  await page.mouse.up();
  await page.waitForTimeout(pause);
}

export async function glide(page: Page, target: Locator, pause = 500) {
  const box = await target.boundingBox();
  if (!box) throw new Error('target not visible');
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2, { steps: 22 });
  await page.waitForTimeout(pause);
}

export async function typeSlow(page: Page, text: string, delay = 55) {
  await page.keyboard.type(text, { delay });
  await page.waitForTimeout(500);
}

/** Open the chat, close the sidebar and the overview so the featured pane is what the clip shows. */
export async function openChat(page: Page, { overview = false } = {}) {
  await openDemo(page);
  await page.getByText('Build the checkout flow').first().click();
  await hold(page, 900);
  if (overview) return;
}

/** Open a pane from the overview list, then make it a tab with the chat so it fills the frame (no squeezed chat strip). */
export async function featurePane(page: Page, row: RegExp, label: string) {
  await page.getByRole('button', { name: row }).first().click();
  await hold(page, 700);
  await tabPane(page, label);
}

/** Hide the sidebar and overview, then make an open pane a tab with the chat. */
export async function tabPane(page: Page, label: string) {
  await unpinSidebar(page);
  await page.getByRole('button', { name: 'Hide overview' }).click();
  await hold(page, 500);
  await movePane(page, label, 'Tab with', 'Chat');
}

export async function hideChrome(page: Page) {
  await unpinSidebar(page);
  await hold(page, 400);
}

/** Unpin the sidebar, then move the pointer away from the edge so it does not peek back open. */
export async function unpinSidebar(page: Page) {
  await page.getByRole('button', { name: 'Unpin sidebar' }).click();
  const size = page.viewportSize() ?? { width: 1280, height: 800 };
  pos = { x: size.width / 2, y: size.height / 2 };
  await page.mouse.move(pos.x, pos.y);
}

let t0 = 0;
let firstFrame = 0;
let marked = 0;
/** Call when the screen is ready: the clip starts here (seconds after the recording began). */
export function mark() {
  marked = Date.now() / 1000;
}

async function seedScratch(home: string) {
  await seedDemo(home);
  await seedRepo(home);
}

/** Open the real app on the scratch daemon, with the same frozen clock and cursor as demo clips. */
export async function openDaemon(page: Page, daemon: Daemon, hash = '') {
  // The scratch desktop has no account, so hide the sign-in banner that would sit over every screen.
  await page.context().addInitScript((black) => {
    const css = document.createElement('style');
    css.textContent = `.account-banner{display:none!important}${black}`;
    document.addEventListener('DOMContentLoaded', () => { document.head.appendChild(css); document.documentElement.dataset.black = ''; });
  }, readFileSync(path.join(__dirname, '../components/demo-black.css'), 'utf8'));
  // The status bar names this computer: show a made-up name, never the recording machine's own.
  await page.route('**/api/v1/host', (route) => route.fulfill({ json: { name: 'devbox' } }));
  await page.goto(`${daemon.consoleUrl}${hash}`);
  await page.locator('.app').waitFor();
  await hold(page, 900);
}

/** The Move pane menu: put one open pane beside, above, below or as a tab with another. */
export async function movePane(page: Page, pane: string, placement: string, target: string) {
  await page.getByLabel('Move workspace pane').click();
  await page.getByRole('combobox', { name: 'Pane' }).click();
  await page.getByRole('option', { name: new RegExp(pane, 'i') }).first().click();
  await page.getByRole('combobox', { name: 'Placement' }).click();
  await page.getByRole('option', { name: placement }).click();
  await page.getByRole('combobox', { name: 'Target' }).click();
  await page.getByRole('option', { name: target, exact: true }).click();
  await page.getByRole('button', { name: 'Move pane' }).click();
  await hold(page, 600);
}
