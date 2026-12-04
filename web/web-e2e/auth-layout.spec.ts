import { test, expect } from '@playwright/test';

for (const width of [1440, 390]) {
  test(`authentication fields align at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.goto('/auth');
    for (const mode of ['Sign in', 'Create account']) {
      await page.getByRole('group', { name: 'Account action' }).getByRole('button', { name: mode, exact: true }).click();
      const email = page.locator('#auth-email');
      const password = page.locator('#auth-password');
      const a = (await email.boundingBox())!;
      const b = (await password.boundingBox())!;
      expect(Math.abs(a.width - b.width)).toBeLessThan(1);
      expect(Math.abs(a.height - b.height)).toBeLessThan(1);
      await password.fill('example-password');
      const eye = (await page.getByRole('button', { name: 'Show', exact: true }).boundingBox())!;
      expect(Math.abs(eye.height - b.height)).toBeLessThan(1);
      await page.getByRole('button', { name: 'Show', exact: true }).click();
      await expect(password).toHaveAttribute('type', 'text');
      await page.getByRole('button', { name: 'Hide', exact: true }).click();
      await expect(password).toHaveAttribute('type', 'password');
    }
    await page.getByRole('button', { name: 'Reset password', exact: true }).click();
    await expect(page.locator('#auth-email')).toBeVisible();
    await expect(page.locator('#auth-password')).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  });
}
