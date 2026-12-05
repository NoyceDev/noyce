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
  await expect(banner).toContainText('Phone Remote needs an account');

  // Clicking Sign in opens Settings directly on the Account section.
  await banner.getByRole('button', { name: 'Sign in' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('heading', { level: 1 })).toHaveText('Account');
  await expect(dialog.locator('.notice')).toContainText('This desktop is signed out');

  // Devices and phone also shows the signed-out status and links back to Account.
  await dialog.getByRole('button', { name: 'Devices and phone' }).click();
  await expect(dialog.getByRole('heading', { level: 1 })).toHaveText('Devices and phone');
  await expect(dialog.locator('.notice')).toContainText('Phone Remote needs an account');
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

test('a wrong password explains what failed and how to recover', async ({ page, openApp }) => {
  await page.route('**/api/v1/auth/session', (route) => route.fulfill({ status: 200, contentType: 'application/json', json: { paired: false, email: null } }));
  await page.route('**/api/v1/auth/signin', (route) => route.fulfill({ status: 401, contentType: 'application/json', json: { message: 'Email or password did not match' } }));
  await openApp();
  await page.locator('.account-banner').getByRole('button', { name: 'Sign in' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Email').fill('dev@example.com');
  await dialog.getByLabel('Password').fill('wrong');
  await dialog.getByRole('button', { name: 'Sign in' }).click();
  await expect(dialog.locator('.error')).toContainText('Could not sign in: Email or password did not match');
  await expect(dialog.locator('.error')).toContainText('reset your password');
});

test('a failing account status check says so and Retry recovers', async ({ page, openApp }) => {
  let fail = true;
  await page.route('**/api/v1/auth/session', (route) => fail
    ? route.fulfill({ status: 500, contentType: 'application/json', json: { message: 'boom' } })
    : route.fulfill({ status: 200, contentType: 'application/json', json: { paired: true, email: 'dev@example.com' } }));
  await openApp();
  const banner = page.locator('.account-banner');
  await expect(banner).toContainText('Could not read your account status');
  fail = false;
  await banner.getByRole('button', { name: 'Retry' }).click();
  await expect(page.locator('.account-banner')).toHaveCount(0);
});

test('signing out while the app is open shows the banner', async ({ page, openApp }) => {
  let paired = true;
  await page.route('**/api/v1/auth/session', async (route) => {
    if (route.request().method() === 'DELETE') { paired = false; await route.fulfill({ status: 200, contentType: 'application/json', json: {} }); return; }
    await route.fulfill({ status: 200, contentType: 'application/json', json: paired ? { paired: true, email: 'dev@example.com' } : { paired: false, email: null } });
  });
  await openApp();
  await expect(page.locator('.account-banner')).toHaveCount(0);
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Account' }).click();
  await dialog.getByRole('button', { name: 'Sign out' }).click();
  await page.keyboard.press('Escape');
  await expect(page.locator('.account-banner')).toContainText('This desktop is signed out');
});

test('sign-in failures explain connection, server and credential problems separately', async ({ page, openApp }) => {
  await page.route('**/api/v1/auth/session', async (route) => {
    await route.fulfill({ status: 200, contentType: 'application/json', json: { paired: false, email: null } });
  });
  let mode: 'network' | 'server' | 'bad' = 'network';
  await page.route('**/api/v1/auth/signin', async (route) => {
    if (mode === 'network') await route.abort('failed');
    else if (mode === 'server') await route.fulfill({ status: 500, contentType: 'text/plain', body: 'oops' });
    else await route.fulfill({ status: 401, contentType: 'application/json', json: { error: 'invalid credentials' } });
  });
  await openApp();
  await page.locator('.account-banner').getByRole('button', { name: 'Sign in' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Email').fill('dev@example.com');
  await dialog.getByLabel('Password').fill('pw');
  const submit = dialog.getByRole('button', { name: 'Sign in' });
  await submit.click();
  await expect(dialog.locator('.error')).toContainText('could not reach the sign-in service');
  await expect(dialog.locator('.error')).not.toContainText('Check your email and password');
  mode = 'server';
  await submit.click();
  await expect(dialog.locator('.error')).toContainText('returned an error (500)');
  await expect(dialog.locator('.error')).not.toContainText('..');
  mode = 'bad';
  await submit.click();
  await expect(dialog.locator('.error')).toContainText('Check your email and password');
});

test('the signed-out banner can be closed, and stays closed after a reload', async ({ page, openApp }) => {
  await page.route('**/api/v1/auth/session', (route) => route.request().method() === 'GET'
    ? route.fulfill({ status: 200, contentType: 'application/json', json: { paired: false, email: null } })
    : route.continue());
  await openApp();
  const banner = page.locator('.account-banner');
  await expect(banner).toContainText('This desktop is signed out');
  await banner.getByRole('button', { name: 'Close' }).click();
  await expect(banner).toHaveCount(0);
  await page.reload();
  await expect(page.locator('.titlebar')).toBeVisible();
  await expect(page.locator('.account-banner')).toHaveCount(0);
});
