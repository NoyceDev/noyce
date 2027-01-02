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

for (const [width, height] of [[1440, 900], [1600, 1000], [1440, 600], [390, 844]]) test(`"Try it here" shows the laptop from its top at ${width} x ${height}`, async ({ page }) => {
  await page.setViewportSize({ width, height });
  await page.goto('/');
  await page.getByRole('link', { name: 'Try it here' }).click();
  await expect(page).toHaveURL(/#demo$/);
  const laptop = page.locator('#demo > *').first();
  const header = (await page.locator('header').first().boundingBox())!.height;
  // It stays there while the pictures above it load.
  for (const wait of [300, 1500]) {
    await page.waitForTimeout(wait);
    const box = (await laptop.boundingBox())!;
    const [above, below] = [box.y - header, height - box.y - box.height];
    expect(above).toBeGreaterThanOrEqual(0);
    if (above + below >= 32) expect(Math.abs(above - below)).toBeLessThan(18); // at most 8 px off the middle, and one for where a phone's scroll rounds
    else expect(above).toBeLessThan(40);
  }
});
