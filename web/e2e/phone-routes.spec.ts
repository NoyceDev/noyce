import { expect, test } from './fixtures';

test('a typed #/settings link opens Settings on a 375 px phone', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 375, height: 812 });
  await openApp('#/settings');
  await expect(page.getByRole('heading', { name: /settings/i }).first()).toBeVisible();
});

for (const width of [375, 400]) {
  test(`Insights tables fit a ${width} px phone`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height: 812 });
    // The fixture chats are older than 30 days.
    await page.addInitScript(() => localStorage.setItem('noyce-app-range', 'all'));
    await openApp('#/insights');
    await expect(page.getByRole('heading', { name: 'By agent' })).toBeVisible();
    const over = await page.evaluate(() => {
      const w = document.documentElement.clientWidth;
      return [...document.querySelectorAll('.table')].map((t) => t.getBoundingClientRect().right - w).filter((d) => d > 0.5);
    });
    expect(over).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
  });
}
