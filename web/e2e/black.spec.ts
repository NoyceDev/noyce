import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';

// The dark theme on every main screen: black, with no blue left in a surface, and text that reads
// at 4.5:1 or better, with Noyce's accent and with two of the person's own.
const shots = process.env.NOYCE_BLACK_SHOTS;

/** Dark surfaces and lines on screen that lean blue: the old petrol-black was up to 15 bluer than red. */
const blueSurfaces = (page: Page) => page.evaluate(() => {
  const found = new Set<string>();
  const probe = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
  const rgb = (color: string) => { probe.clearRect(0, 0, 1, 1); probe.fillStyle = color; probe.fillRect(0, 0, 1, 1); return probe.getImageData(0, 0, 1, 1).data; };
  for (const el of document.querySelectorAll('body, body *')) {
    if (!el.checkVisibility() || el.closest('.jake-mark, [class*="jake"], [class*="setup"], svg')) continue;
    const style = getComputedStyle(el);
    const colors = [['background', style.backgroundColor]];
    if (parseFloat(style.borderTopWidth) > 0) colors.push(['border', style.borderTopColor]);
    for (const [part, color] of colors) {
      const [r, g, b, a] = rgb(color);
      if (a > 25 && Math.max(r, g, b) < 72 && b - r > 6) found.add(`${el.tagName.toLowerCase()}.${el.className} ${part} ${color}`);
    }
  }
  return [...found];
});

const screens: [string, (page: Page, phone: boolean) => Promise<void>][] = [
  ['home', async () => undefined],
  ['menu', async (page, phone) => { if (phone) await page.getByRole('button', { name: /^(Show sidebar|Pin sidebar open|Back to chats)$/ }).click(); await page.getByRole('button', { name: 'Filter and sort chats' }).click(); }],
  ['chat', async (page, phone) => { if (phone) await page.getByRole('button', { name: /^(Show sidebar|Pin sidebar open|Back to chats)$/ }).click(); await page.locator('.chat-row').first().click(); }],
  ['insights', async (page) => { await page.evaluate(() => { location.hash = '#/insights'; }); }],
  ['automations', async (page) => { await page.evaluate(() => { location.hash = '#/automations'; }); }],
  ['settings', async (page) => { await page.evaluate(() => { location.hash = '#settings'; }); }],
];

for (const width of [1280, 390]) for (const accent of [null, '#ff0000', '#facc15']) {
  test(`every main screen is black and readable at ${width}px with ${accent ?? 'the default accent'}`, async ({ page, openApp }) => {
    test.setTimeout(100_000);
    await page.setViewportSize({ width, height: width === 390 ? 844 : 820 });
    if (accent) await page.addInitScript((a) => localStorage.setItem('noyce-look-dark', JSON.stringify({ accent: a })), accent);
    for (const [name, open] of screens) {
      await openApp('');
      await open(page, width === 390);
      await page.waitForTimeout(350);
      if (shots) await page.screenshot({ path: `${shots}/${name}-${width}-${accent?.slice(1) ?? 'default'}.png` });
      expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor), name).toBe('rgb(0, 0, 0)');
      if (!accent) expect(await blueSurfaces(page), name).toEqual([]);
      const { violations } = await new AxeBuilder({ page }).withRules(['color-contrast']).analyze();
      expect(violations.flatMap((v) => v.nodes.map((n) => `${name}: ${n.target} ${n.any[0]?.message}`))).toEqual([]);
    }
  });
}
