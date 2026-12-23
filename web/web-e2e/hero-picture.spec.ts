import { test, expect } from '@playwright/test';

// The laptop at the top of the home page holds a picture. The app itself runs further down, at "Try it here".
for (const width of [390, 1440]) test(`the top of the home page shows a picture, not the running app, at ${width}`, async ({ page }) => {
  await page.setViewportSize({ width, height: 900 });
  await page.goto('/');
  const hero = page.locator('.nl-hero');
  const picture = hero.getByRole('img', { name: /Switch to Codex/ });
  await expect(picture).toBeVisible();
  await expect.poll(() => picture.evaluate((it: HTMLImageElement) => it.naturalWidth)).toBeGreaterThan(0);
  await expect(page.locator('#demo iframe')).toHaveCount(1); // the page is running
  await expect(hero.locator('iframe')).toHaveCount(0);
});
