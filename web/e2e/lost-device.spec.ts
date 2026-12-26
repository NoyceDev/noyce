import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

// "Lost a device?": nothing is removed before the person has seen what happens and what to end
// first, what could not be done is said, and at the end it says what stays on the device.
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/lost-device.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

type Page = import('@playwright/test').Page;
type Sent = Record<string, unknown>;
const id = (letter: string) => letter.repeat(32);
async function open(page: Page, width: number, query: string, scheme: 'light' | 'dark' = 'light') {
  await page.emulateMedia({ colorScheme: scheme });
  await page.setViewportSize({ width, height: 900 });
  await page.route('https://lost-device.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: `<!doctype html><html lang="en" data-theme="${scheme}"><title>Lost a device</title><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><main id="root" class="set-content"></main><script src="/fixture.js"></script></html>` });
  });
  await page.goto(`https://lost-device.test/?${query}`);
}
const sent = (page: Page) => page.evaluate(() => (window as unknown as { __sent: Sent[] }).__sent);
const fits = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
const clean = async (page: Page) => expect((await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze()).violations.map((it) => `${it.id}: ${it.nodes.map((node) => node.target).join(', ')}`)).toEqual([]);

for (const [width, scheme] of [[1280, 'light'], [320, 'dark']] as const) {
  test(`a lost computer goes in one step, then off Jake, and what stays on it is said, at ${width} px`, async ({ page }) => {
    await open(page, width, 'start=fresh', scheme);
    const dialog = page.getByRole('alertdialog');
    await page.getByRole('button', { name: 'Choose device' }).click();
    await expect(dialog.getByRole('heading')).toHaveText('Which device did you lose?');
    const go = dialog.getByRole('button', { name: 'Continue' });
    await expect(go).toBeDisabled();
    // One line for the computer that is in Remote and in Jake; this computer is not offered.
    await expect(dialog.getByRole('radio')).toHaveCount(3);
    await expect(dialog.getByRole('radio', { name: /^desk/ })).toHaveCount(0);
    await dialog.getByRole('radio', { name: /^laptop/ }).check();
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`pick-${width}.png`) });
    await go.click();

    // What to end first, what happens, and Cancel under the finger. Nothing has happened yet.
    await expect(dialog.getByRole('heading')).toHaveText('Remove laptop everywhere?');
    await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused();
    await expect(dialog).toContainText('You sign in again on your other devices.');
    await expect(dialog.getByRole('link', { name: 'GitHub sessions' })).toHaveAttribute('href', 'https://github.com/settings/sessions');
    await expect(dialog.getByRole('link', { name: 'Google devices' })).toHaveAttribute('href', 'https://myaccount.google.com/device-activity');
    expect(await sent(page)).toEqual([]);
    await clean(page);
    await page.screenshot({ path: test.info().outputPath(`sure-${width}.png`) });
    await dialog.getByRole('button', { name: 'Remove it everywhere' }).click();

    // Then Jake: who stays is asked, and the new recovery code is shown.
    await expect(dialog.getByRole('heading')).toHaveText('Stop laptop from reading Jake?');
    expect(await sent(page)).toEqual([{ name: 'laptop', desktop: id('2'), jake: id('b') }, { type: 'jake_devices', op: 'remove', device: id('b') }]);
    await expect(dialog.getByRole('checkbox')).toHaveCount(2);
    await dialog.getByRole('button', { name: 'Remove', exact: true }).click();
    await expect(dialog.getByLabel('Recovery code')).toHaveText('NEW1-AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
    await dialog.getByRole('button', { name: 'I saved it' }).click();
    await expect(dialog).toHaveCount(0);
    expect((await sent(page)).map((it) => it.op)).toEqual([undefined, 'remove', 'remove', 'recovery_saved']);

    // What Noyce cannot take back, each with the page where it is ended.
    await expect(page.getByText('laptop is signed out and off Remote. Every other device signs in again.')).toBeVisible();
    await expect(page.getByRole('button', { name: 'What is still on it' })).toHaveAttribute('aria-expanded', 'true');
    for (const name of ['Claude account', 'OpenAI help', 'Google devices', 'GitHub', 'GitLab', 'Bitbucket', 'Jira', 'Linear', 'Slack', 'Discord', 'Spotify']) {
      await expect(page.getByRole('link', { name, exact: true })).toHaveAttribute('href', /^https:\/\//);
    }
    await expect(page.getByText('With your recovery code he comes back')).toBeVisible();
    await expect(page.getByText('that withdraws it on all your computers.')).toBeVisible();
    expect(await fits(page)).toBe(true);
    await clean(page);
    await page.screenshot({ path: test.info().outputPath(`after-${width}.png`), fullPage: true });
  });
}

test('an account that does not answer: what is owed stays in view and is sent again', async ({ page }) => {
  await open(page, 390, 'start=down');
  const dialog = page.getByRole('alertdialog');
  await page.getByRole('button', { name: 'Choose device' }).click();
  await dialog.getByRole('radio', { name: /^Another device/ }).check();
  await dialog.getByRole('button', { name: 'Continue' }).click();
  await dialog.getByRole('button', { name: 'Remove it everywhere' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByText('Not finished: My lost device')).toBeVisible();
  await expect(page.getByText('Your account could not be reached.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'What is still on it' })).toHaveCount(0);
  await page.evaluate(() => (window as unknown as { __back: () => void }).__back());
  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(page.getByText('Not finished: My lost device')).toHaveCount(0);
  expect(await sent(page)).toEqual([{ name: 'My lost device' }, { name: 'My lost device' }]);
});

test('two computers of one name: which of Jake\u2019s it is has to be said', async ({ page }) => {
  await open(page, 390, 'start=twins');
  const dialog = page.getByRole('alertdialog');
  await page.getByRole('button', { name: 'Choose device' }).click();
  await dialog.getByRole('radio', { name: /^desktop.*last seen 2h/ }).check();
  const go = dialog.getByRole('button', { name: 'Continue' });
  await expect(go).toBeDisabled();
  await dialog.getByRole('group', { name: 'Which of Jake\u2019s computers is desktop?' }).getByRole('radio', { name: 'None of these' }).check();
  await go.click();
  // It does not read Jake, so nothing is said about him.
  await expect(dialog).not.toContainText('Jake');
  await dialog.getByRole('button', { name: 'Remove it everywhere' }).click();
  await expect(page.getByText('desktop is signed out and off Remote.')).toBeVisible();
  // It never read Jake, so nothing is said about the sign-ins the computers share.
  await expect(page.getByText('Files and chats')).toBeVisible();
  await expect(page.getByText('Sign-ins your computers share')).toHaveCount(0);
  expect(await sent(page)).toEqual([{ name: 'desktop', desktop: id('2') }]);
});

for (const width of [1280, 320]) {
  test(`who waits is let in with the code on its own screen, or kept out, at ${width} px`, async ({ page }) => {
    await open(page, width, 'start=after');
    const dialog = page.getByRole('alertdialog');
    await expect(page.getByText('so it closed Remote')).toBeVisible();
    await expect(page.getByLabel('Code of Phone 9999')).toHaveText('M1Q7X-2ABCD');
    await page.getByRole('button', { name: 'Let Phone 9999 in' }).click();
    await expect(dialog).toContainText('Is M1Q7X-2ABCD on the screen of the device in your hand?');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    expect(await sent(page)).toEqual([]);
    await page.getByRole('button', { name: 'Let Phone 9999 in' }).click();
    await dialog.getByRole('button', { name: 'Let it in' }).click();
    await page.getByRole('button', { name: 'Keep Phone 9999 out' }).click();
    await page.getByRole('button', { name: 'Let Phone 0f0f open tower' }).click();
    await dialog.getByRole('button', { name: 'Let it in' }).click();
    await expect(page.getByLabel('Code of Phone 0f0f')).toHaveCount(0);
    expect(await sent(page)).toEqual([
      { type: 'let_in', device_id: id('9'), code: 'M1Q7X-2ABCD' }, { type: 'remove_device', device_id: id('9') },
      { type: 'vouch', computer: id('e'), device_id: id('f'), code: 'CDXHP-WZ2BM' },
    ]);
    expect(await fits(page)).toBe(true);
    await clean(page);
    await page.screenshot({ path: test.info().outputPath(`waiting-${width}.png`), fullPage: true });
  });
}

test('Jake\u2019s own removal offers the whole step with that device picked, and a tap is large enough', async ({ page }) => {
  await open(page, 390, 'start=jake');
  const dialog = page.getByRole('alertdialog');
  await page.getByRole('button', { name: 'Remove laptop' }).click();
  await expect(dialog).toContainText('Lost or stolen? This takes it off Jake only.');
  await dialog.getByRole('button', { name: 'Remove it everywhere' }).click();
  await expect(dialog.getByRole('heading')).toHaveText('Which device did you lose?');
  await expect(dialog.getByRole('radio', { name: /^laptop/ })).toBeChecked();
  for (const row of await dialog.locator('label').all()) expect((await row.boundingBox())!.height).toBeGreaterThanOrEqual(44);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  expect((await sent(page)).filter((it) => !it.op)).toEqual([]);
});

test('an account without the step shows nothing of it', async ({ page }) => {
  await open(page, 390, 'start=old');
  await page.waitForTimeout(300);
  await expect(page.getByText('Lost a device?')).toHaveCount(0);
});
