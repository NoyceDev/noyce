// Settings > Computer use on a phone: the page is in the phone's settings, the lists fit a narrow
// screen, and the phone takes a permission away. What only the computer may change has no control.
import path from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { componentFixture } from './component-fixture';
import { AxeBuilder } from './fixtures';

let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/computer-use-phone.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });
test.use({ hasTouch: true, isMobile: true, viewport: { width: 360, height: 740 } });

const LONG_APP = 'com.example.averylongprogramnamewithnospacesorhyphensinit.helperservice';

async function open(page: Page, query = '') {
  await page.route('https://computer-use.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<!doctype html><html lang="en"><meta charset="utf-8"><title>Settings</title><meta name="viewport" content="width=device-width"><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><div id="root"></div><script src="/fixture.js"></script></html>' });
  });
  await page.goto(`https://computer-use.test/?${query}`);
  // The phone's settings are a list; the page opens from it.
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('group', { name: 'Agents', exact: true }).getByRole('button', { name: 'Computer use', exact: true }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Computer use' })).toBeVisible();
}
const sent = (page: Page) => page.evaluate(() => (window as unknown as { __requests: { type: string }[] }).__requests.map((it) => it.type).filter((it) => it.startsWith('desktop_') && it !== 'desktop_access' || it === 'features.set'));
const row = (page: Page, title: string) => page.locator('.set-row', { has: page.getByText(title, { exact: true }) });
/** Nothing is wider than the screen, so the page never scrolls sideways. */
const fits = (page: Page) => page.evaluate(() => {
  const body = document.querySelector('.set-body')!;
  return document.documentElement.scrollWidth <= innerWidth && body.scrollWidth <= body.clientWidth;
});
/** What a finger lands on, which for a switch is taller than what is drawn. */
async function touch(page: Page, name: string, role: 'button' | 'switch' = 'button') {
  const size = await page.getByRole(role, { name, exact: true }).evaluate((it) => {
    const around = getComputedStyle(it, '::before');
    const box = around.position === 'absolute' ? { width: parseFloat(around.width), height: parseFloat(around.height) } : it.getBoundingClientRect();
    return { width: box.width, height: box.height };
  });
  expect(size.height, `${name} height`).toBeGreaterThanOrEqual(44);
  expect(size.width, `${name} width`).toBeGreaterThanOrEqual(44);
}
const group = (page: Page, name: string) => page.locator('.set-group', { has: page.getByRole('heading', { name, exact: true }) });

test('the phone shows the lists on a narrow screen and takes a permission away', async ({ page }) => {
  await open(page);
  const allowed = group(page, 'Apps you allowed');
  await expect(allowed.getByText('notepad.exe', { exact: true })).toBeVisible();
  await expect(allowed.getByText(LONG_APP, { exact: true })).toBeVisible();
  await expect(allowed.getByText('Look and click · Agents · Always')).toBeVisible();
  const lookOnly = group(page, 'Apps to look at only');
  await expect(lookOnly.getByText('outlook.exe', { exact: true })).toBeVisible();
  const routines = group(page, 'Routines');
  await expect(routines.getByText('proxy_on_for_the_office_network_and_the_vpn_at_home')).toBeVisible();
  await expect(routines.getByText('Takes address, port')).toBeVisible();

  expect(await fits(page)).toBe(true);
  await touch(page, 'Remove notepad.exe from allowed apps');
  await touch(page, `Remove ${LONG_APP} from allowed apps`);
  await touch(page, 'Let agents use apps on your computer', 'switch');
  expect((await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']).analyze()).violations.map((it) => it.id)).toEqual([]);
  await page.screenshot({ path: test.info().outputPath('computer-use-phone.png') });
  await allowed.scrollIntoViewIfNeeded();
  await page.screenshot({ path: test.info().outputPath('computer-use-phone-lists.png') });
  await routines.scrollIntoViewIfNeeded();
  await page.screenshot({ path: test.info().outputPath('computer-use-phone-routines.png') });

  // What the computer refuses a phone is not offered: adding or removing a look-only app, the
  // pointer, deleting a routine.
  await expect(page.getByRole('textbox', { name: 'Program name' })).toHaveCount(0);
  await expect(lookOnly.getByRole('button')).toHaveCount(0);
  await expect(routines.getByRole('button')).toHaveCount(0);
  await expect(page.getByRole('switch', { name: "Show the agent's pointer" })).toHaveCount(0);
  await expect(lookOnly.getByText('use Noyce on the computer')).toBeVisible();

  await page.getByRole('button', { name: `Remove ${LONG_APP} from allowed apps` }).tap();
  await expect(allowed.getByText(LONG_APP, { exact: true })).toHaveCount(0);
  await expect(allowed.getByText('notepad.exe', { exact: true })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Apps you allowed' })).toBeFocused();
  expect(await sent(page)).toEqual(['desktop_grant_remove']);
  // The look-only list is another list: the app stays there.
  await expect(lookOnly.getByText(LONG_APP, { exact: true })).toBeVisible();
});

test('the phone turns computer use off, and cannot turn it on', async ({ page }) => {
  await open(page);
  const one = page.getByRole('switch', { name: 'Let agents use apps on your computer' });
  await expect(one).toHaveAttribute('aria-checked', 'true');
  await one.tap();
  await expect(one).toHaveAttribute('aria-checked', 'false');
  await expect(one).toBeDisabled();
  await expect(row(page, 'Let agents use apps on your computer').getByText('Turn it on in Noyce on the computer.')).toBeVisible();
  expect(await sent(page)).toEqual(['features.set']);

  await open(page, 'off=1');
  await expect(one).toHaveAttribute('aria-checked', 'false');
  await expect(one).toBeDisabled();
});

test('the phone says whether agents ask less, and can only turn that off', async ({ page }) => {
  await open(page);
  const every = row(page, 'Use every app without asking');
  const steps = row(page, 'Do not ask before steps that cannot be undone');
  // Words, not switches: a phone cannot turn either on.
  await expect(group(page, 'Asking less').getByRole('switch')).toHaveCount(0);
  await expect(every.getByText('On', { exact: true })).toBeVisible();
  await expect(steps.getByText('Off', { exact: true })).toBeVisible();
  await expect(steps.getByText('Turn it on in Noyce on the computer.')).toBeVisible();
  await expect(steps.getByRole('button')).toHaveCount(0);
  await expect(every.getByText('Turn it on in Noyce on the computer.')).toHaveCount(0);
  const note = group(page, 'Apps you allowed').getByRole('note');
  await expect(note).toHaveText('Agents in your chats can use every app now. This list only matters for Jake, and when "Use every app without asking" is off.');
  await touch(page, 'Turn off: Use every app without asking');
  expect(await fits(page)).toBe(true);
  await every.scrollIntoViewIfNeeded();
  await page.screenshot({ path: test.info().outputPath('computer-use-phone-asking-less.png') });

  await every.getByRole('button', { name: 'Turn off: Use every app without asking' }).tap();
  await expect(every.getByText('Off', { exact: true })).toBeVisible();
  await expect(every.getByText('Turn it on in Noyce on the computer.')).toBeVisible();
  await expect(every.getByRole('button')).toHaveCount(0);
  await expect(note).toHaveCount(0);
  expect(await page.evaluate(() => (window as unknown as { __requests: { type: string; on?: boolean }[] }).__requests.filter((it) => it.type.endsWith('_set')))).toEqual([{ type: 'desktop_allow_all_set', on: false }]);
});

// The same page as the computer shows it, without a daemon: each setting is turned on only through
// its warning. computer-use-settings.spec.ts does this against the real one.
test('on the computer, asking less is turned on only after its warning, and off at once', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await open(page, 'local=1');
  const sets = () => page.evaluate(() => (window as unknown as { __requests: { type: string; on?: boolean }[] }).__requests.filter((it) => it.type.endsWith('_set')).map((it) => `${it.type} ${it.on}`));
  for (const it of [
    { name: 'Use every app without asking', ask: 'Use every app without asking?', warns: 'This includes terminals, where an agent can run any command', action: 'Use every app without asking', set: 'desktop_allow_all_set' },
    { name: 'Do not ask before steps that cannot be undone', ask: 'Stop asking before steps that cannot be undone?', warns: 'Nothing can take these steps back.', action: 'Stop asking', set: 'desktop_step_questions_set' },
  ]) {
    const before = await sets();
    const one = page.getByRole('switch', { name: it.name, exact: true });
    await expect(one).toHaveAttribute('aria-checked', 'false');
    await one.click();
    const ask = page.getByRole('alertdialog', { name: it.ask });
    await expect(ask).toContainText(it.warns);
    await expect(ask.getByRole('button', { name: 'Cancel', exact: true })).toBeFocused();
    expect((await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']).analyze()).violations.map((v) => v.id)).toEqual([]);
    await page.screenshot({ path: test.info().outputPath(`${it.set}.png`) });
    await page.keyboard.press('Enter');
    await expect(ask).toBeHidden();
    await expect(one).toHaveAttribute('aria-checked', 'false');
    expect(await sets()).toEqual(before);

    await one.click();
    await ask.getByRole('button', { name: it.action, exact: true }).click();
    await expect(ask).toBeHidden();
    await expect(one).toHaveAttribute('aria-checked', 'true');
    await expect(one).toBeFocused();
    expect(await sets()).toEqual([...before, `${it.set} true`]);
  }
  const note = group(page, 'Apps you allowed').getByRole('note');
  await expect(note).toContainText('Agents in your chats can use every app now.');
  await page.screenshot({ path: test.info().outputPath('asking-less-on.png'), fullPage: true });

  await page.getByRole('switch', { name: 'Use every app without asking', exact: true }).click();
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await expect(page.getByRole('switch', { name: 'Use every app without asking', exact: true })).toHaveAttribute('aria-checked', 'false');
  await expect(note).toHaveCount(0);
  expect((await sets()).at(-1)).toBe('desktop_allow_all_set false');
});
