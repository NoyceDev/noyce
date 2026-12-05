import { writeFile } from 'node:fs/promises';
import { test as base, type Locator, type Page } from '@playwright/test';

// Shared helpers for the README clips: a fixed clock, a visible cursor and human-paced moves.
export const BASE = process.env.NOYCE_README_URL || 'http://127.0.0.1:3000';
const FROZEN = new Date('2026-12-05T10:30:00');

export type Shape = { width: number; height: number };

export const test = base.extend<{ shape: Shape }>({
  shape: [{ width: 1280, height: 800 }, { option: true }],
  page: async ({ browser, shape }, use, testInfo) => {
    const context = await browser.newContext({
      viewport: shape,
      deviceScaleFactor: 1,
      colorScheme: 'dark',
      recordVideo: { dir: (process.env.NOYCE_README_OUT || './readme-record/out') + '/video-tmp', size: shape },
      hasTouch: shape.width < 700,
    });
    const page = await context.newPage();
    t0 = Date.now();
    marked = 0;
    page.setDefaultTimeout(8000);
    await page.clock.setFixedTime(FROZEN);
    await page.addInitScript(() => {
      const add = () => {
        if (document.getElementById('rr-cursor') || !document.body) return;
        const dot = document.createElement('div');
        dot.id = 'rr-cursor';
        dot.style.cssText = 'position:fixed;left:-40px;top:-40px;width:18px;height:18px;margin:-9px 0 0 -9px;border-radius:50%;background:rgba(255,255,255,.55);border:2px solid #ff4d00;z-index:2147483647;pointer-events:none;transition:transform .08s';
        document.body.appendChild(dot);
        addEventListener('mousemove', (e) => { dot.style.left = e.clientX + 'px'; dot.style.top = e.clientY + 'px'; }, true);
        addEventListener('mousedown', () => { dot.style.transform = 'scale(.7)'; }, true);
        addEventListener('mouseup', () => { dot.style.transform = 'scale(1)'; }, true);
      };
      addEventListener('DOMContentLoaded', add);
      setInterval(add, 500);
    });
    await use(page);
    await writeFile(`${process.env.NOYCE_README_OUT || './readme-record/out'}/${testInfo.title}.json`, JSON.stringify({ start: marked }));
    const video = page.video();
    await page.close();
    await video?.saveAs(`${process.env.NOYCE_README_OUT || './readme-record/out'}/${testInfo.title}.webm`);
    await context.close();
  },
});

export async function openDemo(page: Page, hash = '') {
  await page.goto(`${BASE}/demo?theme=dark${hash}`);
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

/** Open a pane from the overview list, then hide the sidebar and overview and shrink the chat above it. */
export async function featurePane(page: Page, row: RegExp, separator: string | RegExp) {
  await page.getByRole('button', { name: row }).first().click();
  await hold(page, 700);
  await page.getByRole('button', { name: 'Hide sidebar' }).click();
  await page.getByRole('button', { name: 'Hide overview' }).click();
  await hold(page, 700);
  const handle = page.getByRole('separator', { name: separator });
  const box = await handle.boundingBox();
  if (box) {
    await page.mouse.move(box.x + box.width / 2, box.y + 4);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2, 100, { steps: 15 });
    await page.mouse.up();
  }
  await hold(page, 600);
}

export async function hideChrome(page: Page) {
  await page.getByRole('button', { name: 'Hide sidebar' }).click();
  await hold(page, 400);
}

let t0 = 0;
let marked = 0;
/** Call when the screen is ready: the clip starts here (seconds after the recording began). */
export function mark() {
  marked = (Date.now() - t0) / 1000;
}
