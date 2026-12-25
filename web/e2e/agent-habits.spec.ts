import { test, expect } from './fixtures';

test('agent habits persist defaults and independent project overrides with inheritance', async ({ page, openApp, daemon }, testInfo) => {
  await openApp('#settings');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Agent habits', exact: true }).click();
  const limits = dialog.getByRole('switch', { name: 'Check limits before long work', exact: true });
  const forbidden = dialog.getByRole('switch', { name: 'Flag forbidden commands', exact: true });
  await expect(limits).toHaveAttribute('aria-checked', 'true');
  await expect(forbidden).toHaveAttribute('aria-checked', 'false');
  await limits.click();
  await expect(limits).toHaveAttribute('aria-checked', 'false');
  const workers = dialog.getByRole('switch', { name: 'Use Noyce workers for work an agent hands off', exact: true });
  await expect(workers).toHaveAttribute('aria-checked', 'true');
  await dialog.getByRole('combobox', { name: 'Habits for' }).click();
  const project = page.getByRole('option').filter({ hasNotText: 'All projects' }).first();
  const folder = await project.innerText();
  await project.click();
  const override = dialog.getByRole('switch', { name: 'Use project habits' });
  await expect(override).toHaveAttribute('aria-checked', 'false');
  await expect(limits).toBeDisabled();
  await override.click();
  await workers.click();
  await expect(workers).toHaveAttribute('aria-checked', 'false');
  await forbidden.click();
  await expect(forbidden).toHaveAttribute('aria-checked', 'true');
  await page.reload();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings', exact: true }).click();
  await dialog.getByRole('button', { name: 'Agent habits', exact: true }).click();
  await expect(limits).toHaveAttribute('aria-checked', 'false');
  await expect(forbidden).toHaveAttribute('aria-checked', 'false');
  await expect(workers).toHaveAttribute('aria-checked', 'true');
  await dialog.getByRole('combobox', { name: 'Habits for' }).click();
  await page.getByRole('option', { name: folder, exact: true }).click();
  await expect(workers).toHaveAttribute('aria-checked', 'false');
  await expect(forbidden).toHaveAttribute('aria-checked', 'true');
  await override.click();
  await expect(forbidden).toHaveAttribute('aria-checked', 'false');
  await expect(forbidden).toBeDisabled();
  const response = await page.request.get(`${daemon.base}/api/v1/settings/agent-habits`, { headers: { authorization: `Bearer ${daemon.token}` } });
  expect((await response.json()).settings.projects).toEqual({});
  await dialog.getByRole('button', { name: 'Agents', exact: true }).click();
  const tools = dialog.getByRole('switch', { name: 'Give agents Noyce tools' });
  await tools.click();
  await expect(tools).toHaveAttribute('aria-checked', 'false');
  await dialog.getByRole('button', { name: 'Agent habits', exact: true }).click();
  await expect(dialog.getByText('Turn on Give agents Noyce tools to deliver habits.')).toBeVisible();
  await dialog.getByRole('button', { name: 'Agents', exact: true }).click();
  await tools.click();
  await expect(tools).toHaveAttribute('aria-checked', 'true');
  await dialog.getByRole('button', { name: 'Agent habits', exact: true }).click();
  await limits.scrollIntoViewIfNeeded();
  await page.screenshot({ path: testInfo.outputPath('agent-habits-desktop-light.png') });
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.screenshot({ path: testInfo.outputPath('agent-habits-desktop-dark.png') });
});

test('agent habits fit phone and show a failed save without losing saved values', async ({ page, openApp }, testInfo) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp('#settings');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Agent habits', exact: true }).click();
  const limits = dialog.getByRole('switch', { name: 'Check limits before long work', exact: true });
  await limits.scrollIntoViewIfNeeded();
  await expect(limits).toBeEnabled();
  await page.route('**/api/v1/settings/agent-habits', async (route) => {
    if (route.request().method() === 'POST') await route.fulfill({ status: 500, body: 'Could not save habits. Try again.' });
    else await route.continue();
  });
  const before = await limits.getAttribute('aria-checked');
  await limits.click();
  await expect(dialog.getByRole('alert')).toBeVisible();
  await expect(limits).toHaveAttribute('aria-checked', before!);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.screenshot({ path: testInfo.outputPath('agent-habits-phone.png') });
});

test('opt-in habit enforcement toggles persist and habit violation notes show and dismiss in chat', async ({ page, openApp }) => {
  await openApp('#settings');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Agent habits', exact: true }).click();
  const flagCmd = dialog.getByRole('switch', { name: 'Flag forbidden commands', exact: true });
  await expect(flagCmd).toHaveAttribute('aria-checked', 'false');
  await flagCmd.click();
  await expect(flagCmd).toHaveAttribute('aria-checked', 'true');
  const cmdInput = dialog.getByLabel('Forbidden commands', { exact: true });
  await cmdInput.fill('rm -rf');
  await cmdInput.blur();
  await dialog.getByRole('button', { name: 'Back', exact: true }).click();

  let dismissed = false;
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON?.() ?? {};
    if (body.type === 'habit_notices') {
      return route.fulfill({
        json: {
          type: 'habit_notices',
          session_id: body.session_id,
          notices: dismissed ? [] : [{ id: '1:forbidden_command:rm -rf', turn_index: 1, kind: 'forbidden_command:rm -rf', message: 'Habit note: turn ran forbidden command matching `rm -rf`.' }],
        },
      });
    }
    if (body.type === 'habit_notice_dismiss') {
      dismissed = true;
      return route.fulfill({ json: { type: 'habit_notice_dismissed', session_id: body.session_id, notices: [] } });
    }
    return route.continue();
  });

  await page.locator('.chat-row').first().click();
  const note = page.getByText('Habit note: turn ran forbidden command matching `rm -rf`.');
  await expect(note).toBeVisible();
  await note.locator('..').getByRole('button', { name: 'Dismiss' }).click();
  await expect(note).toBeHidden();
});
