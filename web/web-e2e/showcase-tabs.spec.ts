import { test, expect, devices } from '@playwright/test';

// On a phone the feature tabs scroll sideways. Android drew the scrollbar over the orange
// underline of the active tab; the strip must scroll with nothing covering that underline.
const { defaultBrowserType: _browser, ...phone } = devices['Pixel 7'];
test.use({ ...phone });

test('phone feature tabs scroll without a scrollbar over the active underline', async ({ page }) => {
  await page.goto('/features');
  const strip = page.getByRole('tablist', { name: 'Features' });
  await strip.scrollIntoViewIfNeeded();
  const last = strip.getByRole('tab', { name: 'Workers' });
  await last.click();
  await expect(last).toHaveAttribute('aria-selected', 'true');

  await expect.poll(async () => {
    return strip.evaluate((el: HTMLElement) => {
      const tab = el.querySelector<HTMLElement>('[aria-selected="true"]')!;
      const bar = tab.querySelector<HTMLElement>('.pm-show-bar')!.getBoundingClientRect();
      const box = el.getBoundingClientRect();
      const css = getComputedStyle(el);
      const scrollbar = el.offsetHeight - el.clientHeight - parseFloat(css.borderTopWidth) - parseFloat(css.borderBottomWidth);
      return {
        overflows: el.scrollWidth > el.clientWidth,
        scrollbarWidth: css.scrollbarWidth,
        scrollbar,
        underlineClear: bar.bottom <= box.bottom - scrollbar + 0.5,
        inView: bar.left >= box.left - 1 && bar.right <= box.right + 1,
      };
    });
  }).toEqual({ overflows: true, scrollbarWidth: 'none', scrollbar: 0, underlineClear: true, inView: true });

  // Still scrolls sideways with the scrollbar hidden.
  const moved = await strip.evaluate((el: HTMLElement) => { const before = el.scrollLeft; el.scrollLeft = 0; return before - el.scrollLeft; });
  expect(moved).toBeGreaterThan(0);
});

for (const width of [390, 820, 1440]) test(`the phone clip plays on a phone, not in the laptop, and the page keeps its height at ${width}`, async ({ page }) => {
  await page.setViewportSize({ width, height: 900 });
  await page.goto('/features');
  const stage = page.locator('.pm-show-stage');
  const laptop = stage.locator('.nl-device');
  const phone = stage.locator('.jk-iphone');
  const tab = (name: string) => page.getByRole('tab', { name });
  await tab('Workspace').click();
  await expect(laptop).toBeVisible();
  await expect(phone).toBeHidden();
  const before = (await stage.boundingBox())!.height;
  await tab('Phone remote').click();
  await expect(phone).toBeVisible();
  await expect(laptop).toBeHidden();
  await expect(phone.locator('video')).toHaveJSProperty('videoWidth', 786);
  expect((await stage.boundingBox())!.height).toBe(before);
  // The clip fills the screen of the phone from edge to edge.
  const [clip, screen] = [await phone.locator('video').boundingBox(), await phone.locator('.ap').boundingBox()];
  expect(Math.abs(clip!.width - screen!.width)).toBeLessThan(1);
});
