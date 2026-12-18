import path from 'node:path';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

// Settings > Machines > Sign-in sync: a host is approved only with the code typed from its own screen.
const GOOD = 'ab12cd34ef560789aa00';
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/sign-in-sync-pairing.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

type Page = import('@playwright/test').Page;
async function open(page: Page, width: number) {
  await page.setViewportSize({ width, height: 900 });
  await page.route('https://sign-in-sync.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><div id="root" class="set-content"></div><script src="/fixture.js"></script>' });
  });
  await page.goto('https://sign-in-sync.test/');
}

for (const width of [1440, 375]) {
  test(`approving a host needs its whole code typed, at ${width} px`, async ({ page }) => {
    await open(page, width);
    const approvals = () => page.evaluate(() => (window as unknown as { __requests: Record<string, unknown>[] }).__requests.filter((r) => r.action === 'approve'));

    // This machine's own code is shown to type elsewhere; another host's code never is.
    await expect(page.getByText('1234 5678 9abc def0 1234')).toBeVisible();
    await expect(page.getByText('Another host on your account has this name.').first()).toBeVisible();
    const field = page.getByRole('textbox', { name: 'Code shown on dev-vm' }).first();
    const approve = page.getByRole('button', { name: 'Approve' }).first();
    await expect(approve).toBeDisabled();

    // Part of the code is not enough.
    await field.fill('ab12 cd34');
    await expect(field).toHaveValue('ab12 cd34');
    await expect(approve).toBeDisabled();

    // A wrong code is refused next to the field, which keeps focus.
    await field.fill('0000-0000-0000-0000-0000');
    await expect(approve).toBeEnabled();
    await approve.click();
    await expect(page.getByRole('alert')).toContainText('That code does not match dev-vm');
    await expect(field).toBeFocused();
    await expect(field).toHaveAttribute('aria-invalid', 'true');
    await page.screenshot({ path: test.info().outputPath(`pairing-refused-${width}.png`), fullPage: true });

    // Pasted with dashes and capitals, it is grouped in fours and sent as typed digits only.
    await field.fill('AB12-CD34-EF56-0789-AA00');
    await expect(field).toHaveValue('ab12 cd34 ef56 0789 aa00');
    await expect(page.getByRole('alert')).toHaveCount(0);

    // A change that failed before leaves its error until the approval, which is a change too.
    await page.getByRole('switch', { name: 'Sync the Codex sign-in' }).click();
    await expect(page.getByRole('alert')).toContainText('Could not save sign-in sync.');
    await field.press('Enter');
    await expect(page.getByText('Approved. Syncs Codex.')).toBeVisible();
    await expect(page.getByText('Could not save sign-in sync.')).toHaveCount(0);
    // Focus stays in the row it was in, and the approval is said out loud.
    const stops = page.getByRole('button', { name: 'Stop syncing' });
    await expect(stops.first()).toBeFocused();
    await expect(page.getByRole('status')).toHaveText('Approved dev-vm.');

    // The approval's own answer shows it, without waiting for a background read: Approve never
    // comes back for a second click in between.
    await page.evaluate(() => { (window as unknown as { __holdReads: boolean }).__holdReads = true; });
    await field.fill(GOOD);
    await field.press('Enter');
    await expect(page.getByText('Approved. Syncs Codex.')).toHaveCount(2);
    await expect(page.getByRole('button', { name: 'Approve' })).toHaveCount(0);
    await expect(stops.nth(1)).toBeFocused();
    const sent = await approvals();
    expect(sent.map((r) => r.code)).toEqual(['00000000000000000000', GOOD, GOOD]);
    expect(sent.every((r) => !('fingerprint' in r))).toBe(true);

    // Nothing runs off the side of the page.
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`pairing-${width}.png`), fullPage: true });
  });
}

// The code is shown in groups of four, but an edit in the middle keeps the caret where it was,
// and Backspace or Delete next to a group space takes the digit beside it.
test('editing the code in the middle keeps the caret in place, at 390 px', async ({ page }) => {
  await open(page, 390);
  const field = page.getByRole('textbox', { name: 'Code shown on dev-vm' }).first();
  const caret = () => field.evaluate((el: HTMLInputElement) => [el.value, el.selectionStart, el.selectionEnd]);
  const at = (start: number, end = start) => field.evaluate((el: HTMLInputElement, [s, e]) => el.setSelectionRange(s, e), [start, end]);
  const full = 'ab12 cd34 ef56 0789 aa0';
  await field.pressSequentially('ab12cd34ef560789aa0');
  expect(await caret()).toEqual([full, 23, 23]);

  // Backspace after "ab12 c", then the same digit typed again.
  await at(6);
  await field.press('Backspace');
  expect(await caret()).toEqual(['ab12 d34e f560 789a a0', 4, 4]);
  await page.keyboard.type('c');
  expect(await caret()).toEqual([full, 6, 6]);

  // Backspace just after a group space takes the digit before it; Delete just before one, the
  // digit after it.
  await at(5);
  await field.press('Backspace');
  expect(await caret()).toEqual(['ab1c d34e f560 789a a0', 3, 3]);
  await page.keyboard.type('2');
  expect(await caret()).toEqual([full, 4, 4]);
  await field.press('Delete');
  expect(await caret()).toEqual(['ab12 d34e f560 789a a0', 4, 4]);
  await page.keyboard.type('c');
  expect(await caret()).toEqual([full, 6, 6]);

  // A selection typed over, and a paste in the middle, with dashes and capitals.
  await at(5, 9);
  await page.keyboard.type('9');
  expect(await caret()).toEqual(['ab12 9ef5 6078 9aa0', 6, 6]);
  await at(5, 6);
  await page.keyboard.insertText('CD-34');
  expect(await caret()).toEqual([full, 9, 9]);

  await field.press('End');
  await page.keyboard.type('0');
  await field.press('Enter');
  await expect(page.getByText('Approved. Syncs Codex.')).toBeVisible();
});
