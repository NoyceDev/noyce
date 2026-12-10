import { expect, test } from './fixtures';

// Phase 6 UI pass: per screen and width, nothing overflows sideways and the shared patterns hold.
// Screenshots go to test-results/ui-pass so a person can look at them.
const WIDTHS = [375, 768, 1280] as const;
const SCREENS = [['home', '#/'], ['insights', '#/insights'], ['settings', '#/settings']] as const;

for (const width of WIDTHS) {
  for (const [name, hash] of SCREENS) {
    test(`${name} fits a ${width} px window`, async ({ page, openApp }, info) => {
      await page.setViewportSize({ width, height: width < 500 ? 812 : 900 });
      await openApp(hash);
      await page.waitForTimeout(400);
      expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: info.outputPath(`../ui-pass/${name}-${width}.png`) });
    });
  }
}

test('Settings is a full page on desktop, not a small modal', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await openApp('#settings');
  const box = await page.getByRole('dialog').boundingBox();
  expect(box?.width ?? 0).toBeGreaterThan(1200);
  expect(box?.height ?? 0).toBeGreaterThan(780);
});

test('a switch that is on is not the brand orange, and a disabled primary is neutral', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await openApp('#settings');
  const colors = await page.evaluate(() => {
    const root = getComputedStyle(document.documentElement);
    const probe = document.createElement('button');
    probe.className = 'btn primary';
    probe.disabled = true;
    document.body.append(probe);
    const disabledBg = getComputedStyle(probe).backgroundColor;
    probe.remove();
    return { accent: root.getPropertyValue('--accent').trim(), toggle: root.getPropertyValue('--toggle-on').trim(), disabledBg };
  });
  expect(colors.toggle).not.toBe(colors.accent);
  expect(colors.disabledBg).not.toBe('rgb(255, 77, 0)');
});

test('the light theme is neutral rather than beige', async ({ page, openApp }) => {
  await page.emulateMedia({ colorScheme: 'light' });
  await openApp('');
  const canvas = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--canvas').trim());
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(canvas.slice(i, i + 2), 16));
  expect(Math.max(r, g, b) - Math.min(r, g, b)).toBeLessThanOrEqual(12);
});
