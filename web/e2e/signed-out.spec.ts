import { expect, test } from './fixtures';

test('signed-out desktop shows a calm banner, opens Account sign-in, and clears without restart after sign-in', async ({ page, openApp }) => {
  let signedIn = false;
  await page.route('**/api/v1/auth/session', async (route) => {
    if (route.request().method() === 'GET') {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        json: signedIn
          ? { paired: true, email: 'dev@example.com' }
          : { paired: false, email: null },
      });
      return;
    }
    await route.continue();
  });
  await page.route('**/api/v1/auth/signin', async (route) => {
    signedIn = true;
    await route.fulfill({ status: 200, contentType: 'application/json', json: { success: true } });
  });

  await openApp();

  const banner = page.locator('.account-banner');
  await expect(banner).toBeVisible();
  await expect(banner).toContainText('This desktop is signed out');
  await expect(banner).toContainText('Phone Remote and cloud sync of usage totals are paused');

  // Clicking Sign in opens Settings directly on the Account section.
  await banner.getByRole('button', { name: 'Sign in' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('heading', { level: 1 })).toHaveText('Account');
  await expect(dialog.locator('.notice')).toContainText('This desktop is signed out');

  // Devices and phone also shows the signed-out status and links back to Account.
  await dialog.getByRole('button', { name: 'Devices and phone' }).click();
  await expect(dialog.getByRole('heading', { level: 1 })).toHaveText('Devices and phone');
  await expect(dialog.locator('.notice')).toContainText('Phone Remote and cloud sync of usage totals are paused');
  await dialog.locator('.notice').getByRole('button', { name: 'Sign in' }).click();
  await expect(dialog.getByRole('heading', { level: 1 })).toHaveText('Account');

  // Signing in via email clears the banner and updates Account without restarting or reloading.
  await dialog.getByLabel('Email').fill('dev@example.com');
  await dialog.getByLabel('Password').fill('correct-horse-battery-staple');
  await dialog.getByRole('button', { name: 'Sign in' }).click();
  await expect(dialog).toContainText('dev@example.com');
  await expect(dialog.locator('.notice')).toHaveCount(0);

  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(page.locator('.account-banner')).toHaveCount(0);
});

test('signed-in desktop does not show the signed-out banner', async ({ page, openApp }) => {
  await page.route('**/api/v1/auth/session', async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      json: { paired: true, email: 'dev@example.com' },
    });
  });

  await openApp();

  await expect(page.getByRole('heading', { level: 1 })).toContainText('What are we building');
  await expect(page.locator('.account-banner')).toHaveCount(0);

  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Devices and phone' }).click();
  await expect(dialog.locator('.notice')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Account' }).click();
  await expect(dialog).toContainText('dev@example.com');
  await expect(dialog.locator('.notice')).toHaveCount(0);
});

test('signed-out banner fits on a 390px phone screen without horizontal overflow', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route('**/api/v1/auth/session', async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      json: { paired: false, email: null },
    });
  });

  await openApp();

  const banner = page.locator('.account-banner');
  await expect(banner).toBeVisible();
  const box = await banner.boundingBox();
  expect(box && box.x >= 0 && box.x + box.width <= 390).toBe(true);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
});
