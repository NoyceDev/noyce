import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';

// Being signed out matters for phone access only, so it is said on the Remote button and in
// Settings. No banner takes a row of the window for it.
const remoteButton = (page: Page) => page.getByTestId('desktop-remote-toggle');
const signIn = async (page: Page) => {
  await remoteButton(page).click();
  await page.getByRole('dialog', { name: 'Remote access' }).getByRole('button', { name: 'Sign in' }).click();
};

test('a signed-out desktop says so on the Remote button only, and signing in there clears it without a restart', async ({ page, openApp }) => {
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

  await expect(remoteButton(page)).toHaveAccessibleName('Remote: Signed out');
  await expect(page.locator('.app > .notice')).toHaveCount(0);

  // Sign in opens Settings directly on the Account section.
  await signIn(page);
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
  await expect(remoteButton(page)).not.toHaveAccessibleName('Remote: Signed out');
});

test('a signed-in desktop says nothing about signing in', async ({ page, openApp }) => {
  await page.route('**/api/v1/auth/session', async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      json: { paired: true, email: 'dev@example.com' },
    });
  });

  await openApp();

  await expect(page.getByRole('heading', { level: 1 })).toContainText('What are we building');
  await expect(remoteButton(page)).not.toHaveAccessibleName('Remote: Signed out');

  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Devices and phone' }).click();
  await expect(dialog.locator('.notice')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Account' }).click();
  await expect(dialog).toContainText('dev@example.com');
  await expect(dialog.locator('.notice')).toHaveCount(0);
});

test('a wrong password explains what failed and how to recover', async ({ page, openApp }) => {
  await page.route('**/api/v1/auth/session', (route) => route.fulfill({ status: 200, contentType: 'application/json', json: { paired: false, email: null } }));
  await page.route('**/api/v1/auth/signin', (route) => route.fulfill({ status: 401, contentType: 'application/json', json: { message: 'Email or password did not match' } }));
  await openApp();
  await signIn(page);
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
  await remoteButton(page).click();
  const remote = page.getByRole('dialog', { name: 'Remote access' });
  await expect(remote).toContainText('Could not read your account status');
  fail = false;
  await remote.getByRole('button', { name: 'Retry' }).click();
  await expect(remote).not.toContainText('Could not read your account status');
});

test('signing out while the app is open shows on the Remote button', async ({ page, openApp }) => {
  let paired = true;
  await page.route('**/api/v1/auth/session', async (route) => {
    if (route.request().method() === 'DELETE') { paired = false; await route.fulfill({ status: 200, contentType: 'application/json', json: {} }); return; }
    await route.fulfill({ status: 200, contentType: 'application/json', json: paired ? { paired: true, email: 'dev@example.com' } : { paired: false, email: null } });
  });
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Account' }).click();
  await dialog.getByRole('button', { name: 'Sign out' }).click();
  await page.getByRole('alertdialog', { name: 'Sign out on this computer?' }).getByRole('button', { name: 'Sign out' }).click();
  await page.keyboard.press('Escape');
  await expect(remoteButton(page)).toHaveAccessibleName('Remote: Signed out');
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
  await signIn(page);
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
