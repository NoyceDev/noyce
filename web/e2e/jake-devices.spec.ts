import path from 'node:path';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

// Settings > Jake > Who can read him: a new device is let in with the code from its own screen
// and one yes, and what changes who reads Jake is asked first.
const GOOD = 'BGNTZ-49EKR-X27CH-P9XA1';
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/jake-devices.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

type Page = import('@playwright/test').Page;
async function open(page: Page, width: number, start = 'none') {
  await page.setViewportSize({ width, height: 900 });
  await page.route('https://jake-devices.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><div id="root" class="set-content"></div><script src="/fixture.js"></script>' });
  });
  await page.goto(`https://jake-devices.test/?start=${start}`);
}
const sent = (page: Page, op: string) => page.evaluate((name) => (window as unknown as { __requests: Record<string, unknown>[] }).__requests.filter((r) => r.op === name), op);
const fits = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);

for (const width of [1440, 320]) {
  test(`a device is let in with its code and one yes, and removed with a new recovery code, at ${width} px`, async ({ page }) => {
    await open(page, width);
    // The first computer: its recovery code is shown once and stays until it is saved.
    await page.getByRole('button', { name: 'Set up' }).click();
    await expect(page.getByText('Your recovery code', { exact: true })).toBeVisible();
    await expect(page.getByLabel('Recovery code')).toHaveText('NEW1-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`recovery-code-${width}.png`), fullPage: true });
    await page.getByRole('button', { name: 'I saved it' }).click();
    await expect(page.getByLabel('Recovery code')).toHaveCount(0);
    await expect(page.getByText('desk (this computer)')).toBeVisible();

    // A code no waiting device has: said next to the field, nothing to pick from, nothing changed.
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    const field = page.getByRole('textbox', { name: 'Code the new device shows' });
    await expect(field).toBeFocused();
    await field.fill('aaaaa-aaaaa-aaaaa-aaaaa');
    await field.press('Enter');
    await expect(page.getByRole('alert')).toHaveText('This code does not belong to a device that is waiting.');
    await expect(field).toBeFocused();
    await expect(field).toHaveAttribute('aria-invalid', 'true');

    // The right code names its device and asks once. Nothing is let in before the yes.
    await field.fill(GOOD.toLowerCase());
    await field.press('Enter');
    const dialog = page.getByRole('alertdialog');
    await expect(dialog.getByRole('heading')).toHaveText('Let flex-pilot-vcn read Jake?');
    expect(await sent(page, 'approve')).toEqual([]);
    await page.screenshot({ path: test.info().outputPath(`let-in-${width}.png`), fullPage: true });
    await dialog.getByRole('button', { name: 'Let it read' }).click();
    await expect(page.getByText('flex-pilot-vcn can read Jake now.')).toBeVisible();
    await expect(page.getByText('flex-pilot-vcn', { exact: true })).toBeVisible();
    expect((await sent(page, 'approve')).map((r) => r.code)).toEqual([GOOD]);

    // Removing it is asked, and says what it does to the recovery code.
    await page.getByRole('button', { name: 'Remove flex-pilot-vcn' }).click();
    await expect(dialog.getByRole('heading')).toHaveText('Stop flex-pilot-vcn from reading Jake?');
    await expect(dialog).toContainText('you get a new recovery code');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    expect(await sent(page, 'remove')).toEqual([]);
    await page.getByRole('button', { name: 'Remove flex-pilot-vcn' }).click();
    await dialog.getByRole('button', { name: 'Remove' }).click();
    await expect(page.getByText('Your recovery code has changed', { exact: true })).toBeVisible();
    await expect(page.getByLabel('Recovery code')).toHaveText('NEW2-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
    await expect(page.getByText('flex-pilot-vcn', { exact: true })).toHaveCount(0);
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`removed-${width}.png`), fullPage: true });
  });
}

test('a recovery code that was not saved is said quietly until a new one is', async ({ page }) => {
  await open(page, 390, 'unsaved');
  await expect(page.getByText('Your recovery code has changed. Save the new one.')).toBeVisible();
  await page.getByRole('button', { name: 'New code' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Make a new code' }).click();
  await expect(page.getByLabel('Recovery code')).toHaveText('NEW1-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
  await page.getByRole('button', { name: 'I saved it' }).click();
  await expect(page.getByText('With it and your account, Jake comes back when every device is gone.')).toBeVisible();
});

test('starting over is told apart from removing a device and needs its words typed', async ({ page }) => {
  await open(page, 390, 'ready');
  await page.getByRole('button', { name: 'Start over' }).click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toContainText('To remove only one device, use Remove next to it.');
  const go = dialog.getByRole('button', { name: 'Start over' });
  await expect(go).toBeDisabled();
  await dialog.getByRole('textbox').fill('start');
  await expect(go).toBeDisabled();
  await dialog.getByRole('textbox').fill('Start over');
  await go.click();
  await expect(page.getByLabel('Recovery code')).toBeVisible();
  expect((await sent(page, 'start_over')).map((r) => r.confirm)).toEqual(['start over']);
});

test('a new computer shows its code, how long it holds and how to stop, at 320 px', async ({ page }) => {
  await open(page, 320, 'other');
  await expect(page.getByText('This computer cannot read Jake yet')).toBeVisible();
  await page.getByRole('button', { name: 'Show a code' }).click();
  await expect(page.getByLabel('Code for this device')).toHaveText('M1Q7X-2ABCD-EFGH3-JK4N5');
  await expect(page.getByText('Holds for 10 minutes.')).toBeVisible();
  await expect(page.getByRole('img', { name: 'The same code as a picture to scan' })).toBeVisible();
  expect(await fits(page)).toBe(true);
  await page.screenshot({ path: test.info().outputPath('code-320.png'), fullPage: true });
  await page.getByRole('button', { name: 'Cancel' }).click();
  await expect(page.getByLabel('Code for this device')).toHaveCount(0);
});

test('a phone without his key sees who reads him, changes nothing and shows its own code, at 320 px', async ({ page }) => {
  await open(page, 320, 'phone-none');
  await expect(page.getByText('This device cannot read Jake yet')).toBeVisible();
  await expect(page.getByText('Show a code here and type it on a computer that has him.')).toBeVisible();
  await expect(page.getByText('desk', { exact: true })).toBeVisible();
  for (const name of [/^Remove /, 'Add', 'New code', 'Start over', 'Recovery code']) await expect(page.getByRole('button', { name })).toHaveCount(0);
  expect(await fits(page)).toBe(true);
  await page.screenshot({ path: test.info().outputPath('phone-none-320.png'), fullPage: true });

  await page.getByRole('button', { name: 'Show a code' }).click();
  await expect(page.getByLabel('Code for this device')).toHaveText('M1Q7X-2ABCD-EFGH3-JK4N5');
  await expect(page.getByText('Holds for 10 minutes.')).toBeVisible();
  // The picture is for a computer's screen, where a phone scans it. A phone's code is typed.
  await expect(page.getByRole('img')).toHaveCount(0);
  expect(await fits(page)).toBe(true);
  await page.screenshot({ path: test.info().outputPath('phone-code-320.png'), fullPage: true });
  await page.getByRole('button', { name: 'Cancel' }).click();
  await expect(page.getByRole('button', { name: 'Show a code' })).toBeVisible();
  expect((await sent(page, 'join')).length + (await sent(page, 'cancel')).length).toBe(2);
});

test('a phone that has his key lets a device in and removes it, and never starts over, at 320 px', async ({ page }) => {
  await open(page, 320, 'phone-ready');
  await expect(page.getByText('Phone cccc (this device)')).toBeVisible();
  await expect(page.getByText('desk', { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Start over' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Show a code' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  const field = page.getByRole('textbox', { name: 'Code the new device shows' });
  await field.fill(GOOD);
  await field.press('Enter');
  const dialog = page.getByRole('alertdialog');
  await dialog.getByRole('button', { name: 'Let it read' }).click();
  await expect(page.getByText('flex-pilot-vcn can read Jake now.')).toBeVisible();
  await page.getByRole('button', { name: 'Remove flex-pilot-vcn' }).click();
  await dialog.getByRole('button', { name: 'Remove' }).click();
  await expect(page.getByLabel('Recovery code')).toHaveText('NEW1-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
  expect(await fits(page)).toBe(true);
  await page.screenshot({ path: test.info().outputPath('phone-ready-320.png'), fullPage: true });
});

test('a phone with an old key says so and asks for a new code, in light and dark', async ({ page }) => {
  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page, 320, 'phone-behind');
    await expect(page.getByText('This device has an old key')).toBeVisible();
    await expect(page.getByText('A device was removed, and this one did not get the new key.')).toBeVisible();
    await expect(page.getByRole('button', { name: /^Remove / })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Add', exact: true })).toHaveCount(0);
    const show = page.getByRole('button', { name: 'Show a code' });
    await expect(show).toBeVisible();
    // Reached with the keyboard, and large enough for a finger.
    await show.focus();
    await expect(show).toBeFocused();
    expect((await show.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`phone-behind-${scheme}.png`), fullPage: true });
  }
});
