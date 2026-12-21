import { expect, test } from './fixtures';

for (const width of [1280, 390]) {
  test(`terminal agent profile validation, save and launch at ${width}px`, async ({ page, openApp, daemon }) => {
    await page.setViewportSize({ width, height: 844 });
    await openApp();
    if (width === 390) {
      await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Settings' }).click();
    } else {
      await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings', exact: true }).click();
    }
    const settings = page.getByRole('dialog');
    await settings.getByRole('button', { name: 'Agents', exact: true }).click();
    expect(await settings.getByRole('button', { name: 'Browse folders' }).evaluate((el) => getComputedStyle(el).borderTopWidth)).toBe('1px');
    await settings.getByLabel('Name', { exact: true }).fill(`Terminal fixture ${width}`);
    await settings.getByLabel('Executable', { exact: true }).fill('noyce-test-command-not-installed');
    // Saving may allow a command installed on an SSH/WSL target; this launch must find it locally.
    await settings.getByLabel('Workspace folder').fill(daemon.home);
    await settings.getByRole('button', { name: 'Launch session' }).click();
    await expect(settings.getByRole('alert').filter({ hasText: 'Install the CLI on PATH' })).toBeVisible();
    await settings.getByLabel('Executable', { exact: true }).fill(process.execPath);
    await settings.getByLabel('Arguments (one per line)', { exact: true }).fill("-e\nconsole.log('fixture-ready'); process.stdin.resume(); process.stdin.on('data', () => process.exit(7))");
    await settings.locator('details.set-advanced > summary').first().click();
    await expect(settings.getByText('Arguments preview')).toContainText('fixture-ready');
    await settings.getByRole('button', { name: 'Save profile' }).click();
    await expect(settings.getByText('Profile saved.')).toBeVisible();
    await settings.getByLabel('Workspace folder').fill(daemon.home);
    await settings.getByRole('button', { name: 'Launch session' }).click();
    await expect(settings).toBeHidden();
    await expect(page.locator('.xterm').first()).toBeVisible();
    await page.locator('.xterm-helper-textarea').first().press('Enter');
    if (width === 390) await page.getByRole('button', { name: 'Back to chat', exact: true }).click();
    await expect(page.getByText(/exit code 7/i)).toBeVisible({ timeout: 15000 });
  });
}
