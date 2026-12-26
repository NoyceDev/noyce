import path from 'node:path';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

// Settings > Jake > Computers and phones, one list of where he lives and who can read him: a new device is let in with the code from its own screen
// and one yes. A removal shows every device that stays and asks whether all of them are the
// person's own; nothing is said to be removed before the computer said so.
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
/** The removals that were asked to be done: the ones that say who stays. */
const removals = async (page: Page) => (await sent(page, 'remove')).filter((r) => r.keep).map((r) => (r.keep as { id: string }[]).map((it) => it.id[0]).join(''));
const fits = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
const ONLY_JAKE = 'This removed it from Jake only: its sign-in to your Noyce account, Remote and connected services are separate.';
const FROM_SITE = 'This page comes from noyce.dev, so a phone or browser trusts that site with Jake. A computer with Noyce installed does not.';

for (const width of [1440, 320]) {
  test(`a device is let in with its code and one yes, and removed with a new recovery code, at ${width} px`, async ({ page }) => {
    await open(page, width);
    // The first computer: it says what a phone or browser trusts, and its recovery code is shown
    // once and stays until it is saved.
    await expect(page.getByText('so it trusts that site with Jake; a computer with Noyce installed does not')).toBeVisible();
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

    // Removing it shows who stays and asks. Leaving the question removes nothing.
    await page.getByRole('button', { name: 'Remove flex-pilot-vcn' }).click();
    await expect(dialog.getByRole('heading')).toHaveText('Stop flex-pilot-vcn from reading Jake?');
    await expect(dialog).toContainText('you get a new recovery code');
    const stays = dialog.getByRole('group', { name: 'Are all of these yours?' });
    await expect(stays.getByRole('listitem')).toHaveText([/^desk\s*Computer, this computer\./]);
    // This computer is not in doubt, and cannot be unticked.
    await expect(stays.getByRole('checkbox', { name: /^desk/ })).toBeDisabled();
    await expect(stays.getByRole('checkbox', { name: /^desk/ })).toBeChecked();
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`who-stays-${width}.png`), fullPage: true });
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    expect(await removals(page)).toEqual([]);
    await expect(page.getByText('flex-pilot-vcn', { exact: true })).toBeVisible();

    await page.getByRole('button', { name: 'Remove flex-pilot-vcn' }).click();
    await dialog.getByRole('button', { name: 'Remove', exact: true }).click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByText('Your recovery code has changed', { exact: true })).toBeVisible();
    await expect(page.getByLabel('Recovery code')).toHaveText('NEW2-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
    await expect(page.getByText('flex-pilot-vcn', { exact: true })).toHaveCount(0);
    // It says what the removal did, when the other devices get the key, and what it did not do.
    await expect(page.getByRole('status').filter({ hasText: 'was removed' })).toHaveText(`flex-pilot-vcn was removed from Jake's devices. Each device that stays gets the new key when it next looks. ${ONLY_JAKE} If you lost it, use Remove a device everywhere.`);
    expect(await removals(page)).toEqual(['a']);
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`removed-${width}.png`), fullPage: true });
  });
}

for (const scheme of ['light', 'dark'] as const) {
  test(`a removal shows who stays as this computer knows them, the doubtful ones first, and takes out what is unticked, at 320 px, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page, 320, 'three');
    // What the list in the account calls a device differently is said on its row.
    await expect(page.getByText(/The list in your account calls it "Lost phone" since /)).toBeVisible();
    await page.getByRole('button', { name: 'Remove Lost phone' }).click();
    const dialog = page.getByRole('alertdialog');
    const stays = dialog.getByRole('group', { name: 'Are all of these yours?' });
    const rows = stays.getByRole('listitem');
    // The tablet was first seen at the same moment as the phone that goes: it could have been
    // added by it, so it comes first and is marked. The others are not.
    await expect(rows).toHaveCount(3);
    await expect(rows.nth(0)).toContainText('Tablet');
    await expect(rows.nth(0)).toContainText('Check this one: Lost phone could have added it.');
    await expect(rows.nth(1)).toContainText('Laptop');
    await expect(rows.nth(1)).toContainText(/Computer\. First seen here .+\. The list in your account calls it "Lost phone" since /);
    await expect(rows.nth(2)).toContainText('Computer, this computer.');
    await expect(stays.getByText('Check this one')).toHaveCount(1);
    await expect(stays).toContainText('A device you untick is removed too.');
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`who-stays-320-${scheme}.png`), fullPage: true });

    // Each row is large enough for a finger, and the keyboard reaches and changes it.
    const tablet = stays.getByRole('checkbox', { name: /^Tablet/ });
    expect((await rows.nth(0).locator('label').boundingBox())!.height).toBeGreaterThanOrEqual(44);
    await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused();
    await tablet.focus();
    await page.keyboard.press('Space');
    await expect(tablet).not.toBeChecked();
    await page.keyboard.press('Space');
    await expect(tablet).toBeChecked();
    await tablet.uncheck();

    // Removed: the phone, and the tablet that was not confirmed. The next key is for the rest.
    await dialog.getByRole('button', { name: 'Remove', exact: true }).click();
    await expect(page.getByLabel('Recovery code')).toHaveText('NEW1-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
    expect(await removals(page)).toEqual(['da']);
    for (const name of ['Lost phone', 'Tablet']) await expect(page.getByText(name, { exact: true })).toHaveCount(0);
    await expect(page.getByText('Laptop', { exact: true })).toBeVisible();
    await expect(page.getByText(`Lost phone was removed from Jake's devices.`)).toBeVisible();
    expect(await fits(page)).toBe(true);
  });
}

test('a removal the account did not answer is not said to be done, and the same button finishes it', async ({ page }) => {
  await open(page, 390, 'lost');
  await page.getByRole('button', { name: 'Remove Lost phone' }).click();
  const dialog = page.getByRole('alertdialog');
  await dialog.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(dialog).toHaveCount(0);
  // The device stays on the list, marked, and nothing says removed or shows a new code.
  await expect(page.getByText('Not finished yet. Noyce tries again when it is online.')).toBeVisible();
  await expect(page.getByText('Phone. Being removed.')).toBeVisible();
  await expect(page.getByText('Lost phone', { exact: true })).toBeVisible();
  await expect(page.getByText('was removed')).toHaveCount(0);
  await expect(page.getByLabel('Recovery code')).toHaveCount(0);
  await page.screenshot({ path: test.info().outputPath('removal-not-finished.png'), fullPage: true });

  // Pressed again, it finishes that removal: it asks nothing new and removes nothing else.
  await page.getByRole('button', { name: 'Remove Lost phone' }).click();
  await expect(page.getByLabel('Recovery code')).toHaveText('NEW1-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
  await expect(dialog).toHaveCount(0);
  await expect(page.getByText('Lost phone', { exact: true })).toHaveCount(0);
  await expect(page.getByText('Not finished yet.')).toHaveCount(0);
  await expect(page.getByText(`Lost phone was removed from Jake's devices.`)).toBeVisible();
  expect(await removals(page)).toEqual(['fda']);
  for (const name of ['Laptop', 'Tablet']) await expect(page.getByText(name, { exact: true })).toBeVisible();
});

for (const [width, scheme] of [[320, 'dark'], [1280, 'light']] as const) {
  test(`one that was reported lost does not stay by itself when another device is taken off, at ${width} px, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page, width, 'reported');
    const ask = async () => {
      await page.getByRole('button', { name: 'Remove Lost phone' }).click();
      return page.getByRole('alertdialog');
    };
    let dialog = await ask();
    const laptop = () => dialog.getByRole('checkbox', { name: /^Laptop/ });
    await expect(laptop()).not.toBeChecked();
    await expect(dialog.getByRole('listitem').filter({ hasText: 'Laptop' })).toContainText('It was reported lost. Tick it only if you have it back.');
    await expect(dialog.getByText('It was reported lost.')).toHaveCount(1);
    for (const name of [/^Tablet/, /^desk/]) await expect(dialog.getByRole('checkbox', { name })).toBeChecked();
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`reported-lost-${width}.png`), fullPage: true });
    // The person can keep it. Asked anew, it is not ticked again.
    await laptop().check();
    await expect(laptop()).toBeChecked();
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    dialog = await ask();
    await expect(laptop()).not.toBeChecked();
    await dialog.getByRole('button', { name: 'Remove', exact: true }).click();
    await expect(page.getByLabel('Recovery code')).toHaveText('NEW1-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
    expect(await removals(page)).toEqual(['fa']);
  });
}

test('a removal is asked again when another device changed the list meanwhile, and a device that knows the others only since lately says so', async ({ page }) => {
  await open(page, 390, 'again');
  await page.getByRole('button', { name: 'Remove Lost phone' }).click();
  const dialog = page.getByRole('alertdialog');
  await dialog.getByRole('button', { name: 'Remove', exact: true }).click();
  // Nothing was removed: the question is there again, with why.
  await expect(dialog.getByRole('alert')).toHaveText('Another of your devices changed Jake\'s devices at the same moment. Look at the list again.');
  await expect(page.getByLabel('Recovery code')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(page.getByLabel('Recovery code')).toBeVisible();
  expect(await removals(page)).toEqual(['fda', 'fda']);

  // A computer that came back with the recovery code had nobody to ask about the others.
  await open(page, 390, 'alone');
  await page.getByRole('button', { name: 'Remove Lost phone' }).click();
  await expect(dialog).toContainText(/This computer knows the others only since .+\. If you can, remove from one you have used longer\./);
});

test('a recovery code that was not saved is said quietly until a new one is', async ({ page }) => {
  await open(page, 390, 'unsaved');
  await expect(page.getByText('Your recovery code is not marked as saved. If you wrote it down, say so. If you did not see it, make a new one.')).toBeVisible();
  await page.getByRole('button', { name: 'New code' }).click();
  const dialog = page.getByRole('alertdialog');
  // The old code is not said to be gone before the new one is there.
  await expect(dialog).toContainText('The one you have keeps working until the new one is shown.');
  await dialog.getByRole('button', { name: 'Make a new code' }).click();
  await expect(page.getByLabel('Recovery code')).toHaveText('NEW1-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
  await page.getByRole('button', { name: 'I saved it' }).click();
  await expect(page.getByText('With it and your account, Jake comes back when every device is gone.')).toBeVisible();

  // Written down before, and only never said so: one press, and no new code is made.
  await open(page, 390, 'unsaved');
  await page.getByRole('button', { name: 'I saved it' }).click();
  await expect(page.getByText('With it and your account, Jake comes back when every device is gone.')).toBeVisible();
  expect(await sent(page, 'recovery_new')).toEqual([]);
});

test('starting over is told apart from removing a device, says what it deletes and needs its words typed', async ({ page }) => {
  await open(page, 390, 'ready');
  // Only the copy in the account goes: every computer keeps what it has.
  await expect(page.getByText('Deletes Jake from your account: every key, every list of his devices and everything sealed with them. Nothing on a computer is deleted.')).toBeVisible();
  await page.getByRole('button', { name: 'Start over' }).click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toContainText('To remove only one device, use Remove next to it.');
  await expect(dialog).toContainText('Each computer keeps its own copy');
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

test('a computer that was removed or cannot follow says the ways back, and never to add it again just like that, at 320 px', async ({ page }) => {
  await open(page, 320, 'removed');
  await expect(page.getByText('This computer was removed')).toBeVisible();
  // A removal the person did not make is looked at on a second device first.
  await expect(page.getByText('If that was not you, look at Computers and phones on a second device first, and remove there what is not yours.')).toBeVisible();
  for (const name of ['Show a code', 'Recovery code', 'Start over']) await expect(page.getByRole('button', { name })).toBeVisible();
  expect(await fits(page)).toBe(true);

  await open(page, 320, 'cannot');
  await expect(page.getByText('This computer can no longer follow Jake')).toBeVisible();
  await expect(page.getByText('It keeps what it has.')).toBeVisible();
  await expect(page.getByText('Ways back: a code from a device that has him, your recovery code, or Start over.')).toBeVisible();
  // Nothing here offers to remove a device to get out of it.
  await expect(page.getByRole('button', { name: /^Remove / })).toHaveCount(0);
  expect(await fits(page)).toBe(true);
  await page.screenshot({ path: test.info().outputPath('cannot-320.png'), fullPage: true });
});

for (const width of [1280, 320]) {
  test(`a computer that another device took off keeps what he had until the person deletes it, at ${width} px`, async ({ page }) => {
    await open(page, width, 'removed');
    await expect(page.getByText('are still on this computer, and no other device can read them')).toBeVisible();
    await expect(page.getByText('He lives here.')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Start over' })).toBeVisible();
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`taken-off-${width}.png`), fullPage: true });
    const button = page.getByRole('button', { name: 'Delete what he left here' });
    await button.click();
    const dialog = page.getByRole('alertdialog');
    await expect(dialog).toContainText('do not come back');
    await page.screenshot({ path: test.info().outputPath(`delete-${width}.png`), fullPage: true });
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    expect(await sent(page, 'forget')).toEqual([]);
    await button.click();
    await dialog.getByRole('button', { name: 'Delete it' }).click();
    await expect(button).toHaveCount(0);
    expect(await sent(page, 'forget')).toHaveLength(1);
  });
}

for (const scheme of ['light', 'dark'] as const) {
  test(`after a lost device a computer asks about a key it did not take, and either answer ends the question, at 320 px, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page, 320, 'asks-lost');
    await expect(page.getByText('Tablet made a new key for Jake')).toBeVisible();
    await expect(page.getByRole('status').filter({ hasText: 'It was reported lost.' })).toContainText('This computer did not take the key. It keeps what it has until you answer.');
    // The question is the way on: nothing here passes it by with a code.
    await expect(page.getByText('This computer can no longer follow Jake')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Show a code' })).toHaveCount(0);
    for (const name of ['Take Tablet off Jake', 'That was me, with Tablet']) {
      const box = await page.getByRole('button', { name }).boundingBox();
      expect(box!.height).toBeGreaterThanOrEqual(44);
    }
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`asks-320-${scheme}.png`), fullPage: true });

    // Taking it off asks who stays, with what it could have let in marked.
    await page.getByRole('button', { name: 'Take Tablet off Jake' }).focus();
    await page.keyboard.press('Enter');
    const dialog = page.getByRole('alertdialog');
    await expect(dialog.getByRole('heading')).toHaveText('Stop Tablet from reading Jake?');
    await expect(dialog.getByRole('listitem').first()).toContainText('Check this one: Tablet could have added it.');
    await dialog.getByRole('checkbox', { name: /^Lost phone/ }).uncheck();
    await dialog.getByRole('button', { name: 'Remove', exact: true }).click();
    await expect(page.getByText('Tablet made a new key for Jake')).toHaveCount(0);
    expect(await removals(page)).toEqual(['da']);
    await expect(page.getByText('desk (this computer)')).toBeVisible();

    // It was the person: one question, and leaving it changes nothing.
    await open(page, 320, 'asks');
    await expect(page.getByRole('status').filter({ hasText: 'this computer does not know whether this one is yours' })).toBeVisible();
    await page.getByRole('button', { name: 'That was me, with Tablet' }).click();
    await expect(dialog.getByRole('heading')).toHaveText('Is Tablet yours, and in your hands?');
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`trust-320-${scheme}.png`), fullPage: true });
    await page.keyboard.press('Escape');
    expect(await sent(page, 'trust')).toEqual([]);
    await page.getByRole('button', { name: 'That was me, with Tablet' }).click();
    await dialog.getByRole('button', { name: 'It is mine' }).click();
    await expect(page.getByText('Tablet made a new key for Jake')).toHaveCount(0);
    expect((await sent(page, 'trust')).map((r) => r.device)).toEqual(['f'.repeat(32)]);

    // From a phone it is said and cannot be answered.
    await open(page, 320, 'phone-asks');
    await expect(page.getByText('That computer did not take a new key from Tablet')).toBeVisible();
    await expect(page.getByRole('button', { name: /Tablet/ })).toHaveCount(0);
    expect(await fits(page)).toBe(true);
  });
}

test('a phone without his key sees who reads him, changes nothing and shows its own code, at 320 px', async ({ page }) => {
  await open(page, 320, 'phone-none');
  await expect(page.getByText('This device cannot read Jake yet')).toBeVisible();
  await expect(page.getByText('Show a code here and type it on a computer that has him.')).toBeVisible();
  // Where a phone or browser asks to join, it says whom it trusts with Jake.
  await expect(page.getByText(FROM_SITE)).toBeVisible();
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

test('a phone that has his key lets a device in and removes it after the same question, and never starts over, at 320 px', async ({ page }) => {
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
  const stays = dialog.getByRole('group', { name: 'Are all of these yours?' });
  // The phone itself, and the computer that makes the new key for it: both stay.
  await expect(stays.getByRole('checkbox', { name: /^Phone cccc/ })).toBeDisabled();
  await expect(stays.getByRole('listitem').filter({ hasText: 'Phone cccc' })).toContainText('Phone, this device.');
  await expect(stays.getByRole('checkbox', { name: /^desk/ })).toBeDisabled();
  await expect(stays.getByRole('listitem').filter({ hasText: 'desk' })).toContainText('Computer, makes the new key. First seen here');
  expect(await fits(page)).toBe(true);
  await page.screenshot({ path: test.info().outputPath('phone-who-stays-320.png'), fullPage: true });
  await dialog.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(page.getByLabel('Recovery code')).toHaveText('NEW1-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
  await expect(page.getByText(ONLY_JAKE)).toBeVisible();
  expect(await removals(page)).toEqual(['ca']);
  expect(await fits(page)).toBe(true);
  await page.screenshot({ path: test.info().outputPath('phone-ready-320.png'), fullPage: true });
});

test('a phone that is a step behind or cannot follow says so in its own words, in light and dark', async ({ page }) => {
  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page, 320, 'phone-behind');
    await expect(page.getByText('This device does not have the newest key yet')).toBeVisible();
    await expect(page.getByText('It looks again by itself. If this stays, show a code here and type it on a computer that has him.')).toBeVisible();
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

    await open(page, 320, 'phone-cannot');
    await expect(page.getByText('This device can no longer follow Jake')).toBeVisible();
    await expect(page.getByText('If that was not you, look at Computers and phones on a second device first')).toBeVisible();
    await expect(page.getByRole('button', { name: /^Remove / })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Show a code' })).toBeVisible();
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`phone-cannot-${scheme}.png`), fullPage: true });
  }
});

for (const width of [1440, 320]) {
  test(`one list says where he lives, takes another order and keeps phones apart, at ${width} px`, async ({ page }) => {
    await open(page, width, 'two');
    const rows = page.locator('.set-row');
    // His computers first, in their order, whatever order the account lists them in.
    await expect(page.getByText('desk (this computer)')).toBeVisible();
    const text = await rows.allInnerTexts();
    const row = (name: string) => text.findIndex((it) => it.startsWith(name));
    expect(row('desk (this computer)')).toBeLessThan(row('flex-pilot-vcn'));
    expect(row('flex-pilot-vcn')).toBeLessThan(row('Phone cccc'));
    const vm = rows.filter({ hasText: 'flex-pilot-vcn' }).first();
    await expect(rows.filter({ hasText: 'desk (this computer)' })).toContainText('He lives here now.');
    await expect(vm).toContainText('Takes over when the ones above it are off.');
    await expect(rows.filter({ hasText: 'Phone cccc' })).toContainText('he never runs on it');
    await expect(page.getByRole('button', { name: /first$/ })).toHaveCount(1);
    await expect(page.getByText('Only your devices can read him.')).toBeVisible();
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`one-list-${width}.png`), fullPage: true });

    // The advice is given once.
    await page.getByRole('button', { name: 'Got it' }).click();
    await expect(page.getByText('Pick a computer that stays on')).toHaveCount(0);
    await page.reload();
    await expect(page.getByText('desk (this computer)')).toBeVisible();
    await expect(page.getByText('Pick a computer that stays on')).toHaveCount(0);

    await page.getByRole('switch', { name: 'Stay on desk' }).click();
    expect((await sent(page, 'settings')).map((r) => r.settings)).toEqual([{ stay: true }]);
    await expect(vm).toContainText('Waits. He stays on desk.');

    const first = page.getByRole('button', { name: 'Put flex-pilot-vcn first' });
    await first.focus();
    if (width === 320) expect((await first.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    await first.press('Enter');
    await expect(page.getByRole('button', { name: 'Put desk first' })).toBeVisible();
    expect((await sent(page, 'first_computer')).map((r) => r.computer)).toEqual(['b'.repeat(32)]);
  });
}
