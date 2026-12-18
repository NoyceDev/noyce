import path from 'node:path';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

// Settings > Machines > Sign-in sync: a host is approved only with the code typed from its own screen.
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/sign-in-sync-pairing.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

for (const width of [1440, 375]) {
  test(`approving a host needs its whole code typed, at ${width} px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.route('https://sign-in-sync.test/**', (route) => {
      const pathname = new URL(route.request().url()).pathname;
      if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
      if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
      return route.fulfill({ contentType: 'text/html', body: '<script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><div id="root" class="set-content"></div><script src="/fixture.js"></script>' });
    });
    await page.goto('https://sign-in-sync.test/');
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
    await field.press('Enter');
    await expect(page.getByText('Approved. Syncs Codex.')).toBeVisible();
    const sent = await approvals();
    expect(sent.map((r) => r.code)).toEqual(['00000000000000000000', 'ab12cd34ef560789aa00']);
    expect(sent.every((r) => !('fingerprint' in r))).toBe(true);

    // Nothing runs off the side of the page.
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`pairing-${width}.png`), fullPage: true });
  });
}
