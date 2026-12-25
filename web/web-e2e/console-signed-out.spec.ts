import { test, expect } from '@playwright/test';

// The Android app opens this page too, so a crash here is a phone app that shows nothing.
test('the console asks a signed-out person to sign in', async ({ page }) => {
  const crashes: string[] = [];
  page.on('pageerror', (error) => crashes.push(error.message));
  await page.goto('/console');
  await expect(page.locator('.signin-screen').getByRole('link', { name: /sign in/i }).or(page.locator('.signin-screen').getByRole('button', { name: /sign in/i })).first()).toBeVisible();
  expect(crashes).toEqual([]);
});
