import { expect, test } from './fixtures';

// Settings > Discord against a scripted daemon: the token is only ever "Set", which computer runs
// the bot is shown with a takeover, and notifications save. The real commands are covered by the
// daemon's tests against a fake Discord.
test('Settings > Discord saves the token without showing it, shows which computer runs the bot, and takes it over', async ({ page, openApp }) => {
  const sent: Record<string, unknown>[] = [];
  let state = {
    type: 'discord_settings',
    token_saved: false,
    install_url: null as string | null,
    permissions: ['View Channels', 'Send Messages'],
    status: null as Record<string, string> | null,
    lease: { role: 'checking', machine: 'Desk PC', other: null as string | null, message: null, recovery: null },
    notifications: { enabled: false, channel_id: '', agent_finished: true, agent_needs_input: true, agent_errored: true, pr_activity: true },
  };
  await page.route(/\/api\/v1\/command$/, async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    const type = String(body.type ?? '');
    if (!type.startsWith('discord_')) return route.fallback();
    sent.push(body);
    switch (type) {
      case 'discord_token_save':
        if (body.value === 'not a token') return route.fulfill({ json: { type: 'error', message: 'That does not look like a Discord bot token. In the Discord developer portal open your app, choose Bot, then Reset Token, and copy that token.' } });
        state = { ...state, token_saved: true, lease: { ...state.lease, role: 'standby', other: 'Office PC' } };
        return route.fulfill({ json: state });
      case 'discord_test':
        return route.fulfill({ json: { type: 'discord_test', ok: true, message: 'Connected as @noyce. The bot is in 1 server.', install_url: 'https://discord.com/oauth2/authorize?client_id=APP1&scope=bot%20applications.commands&permissions=1' } });
      case 'discord_take_over':
        state = { ...state, lease: { ...state.lease, role: 'switching' } };
        return route.fulfill({ json: state });
      case 'discord_notifications_save':
        state = { ...state, notifications: { ...state.notifications, ...(body as object), enabled: Boolean(body.enabled ?? state.notifications.enabled) } as typeof state.notifications };
        return route.fulfill({ json: state });
      case 'discord_token_remove':
        state = { ...state, token_saved: false };
        return route.fulfill({ json: state });
      default:
        return route.fulfill({ json: state });
    }
  });

  await openApp();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Discord' }).click();

  const token = page.locator('#discord-token');
  await token.fill('not a token');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByRole('alert')).toContainText('does not look like a Discord bot token');

  await token.fill('abc.def.ghi');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('Set. Stored in the credential store.')).toBeVisible();
  await expect(page.getByText('abc.def.ghi')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Replace' })).toBeVisible();

  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByText('Connected as @noyce. The bot is in 1 server.')).toBeVisible();
  await expect(page.getByRole('link', { name: 'Add the bot to a server' })).toHaveAttribute('href', /client_id=APP1/);

  await expect(page.getByTestId('discord-lease')).toHaveText('Active on Office PC. This computer does not answer.');
  await page.getByRole('button', { name: 'Use on this machine' }).click();
  await expect(page.getByTestId('discord-lease')).toContainText('Switching to this computer (Desk PC)');

  await page.locator('#discord-channel').fill('123456789012345678');
  await page.locator('#discord-channel').blur();
  await expect(page.getByText('Notification settings saved.')).toBeVisible();
  await page.getByRole('switch', { name: 'Post agent updates to a channel' }).click();
  await expect(page.getByRole('switch', { name: 'Post agent updates to a channel' })).toHaveAttribute('aria-checked', 'true');
  expect(sent.some((b) => b.type === 'discord_notifications_save' && b.channel_id === '123456789012345678' && b.enabled === true)).toBe(true);

  await page.getByRole('button', { name: 'Remove' }).click();
  await page.getByRole('group', { name: 'Remove the bot token' }).getByRole('button', { name: 'Remove' }).click();
  await expect(page.locator('#discord-token')).toBeVisible();
  expect(JSON.stringify(sent.filter((b) => b.type !== 'discord_token_save'))).not.toContain('abc.def.ghi');
});

// The guided steps at phone width: the Application ID is checked before saving, the invite link
// carries the exact permissions integer, and Test says when the token and ID are different apps.
test('Settings > Discord guides the setup, builds the invite link from the Application ID, and catches a mismatched app', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const sent: Record<string, unknown>[] = [];
  let state = {
    type: 'discord_settings',
    token_saved: false,
    app_id: null as string | null,
    install_url: null as string | null,
    permissions: ['View Channels', 'Send Messages', 'Read Message History', 'Create Public Threads', 'Send Messages in Threads'],
    permission_bits: '309237713920',
    status: null,
    lease: { role: 'active', machine: 'Desk PC', other: null, message: null, recovery: null },
    notifications: { enabled: false, channel_id: '', agent_finished: true, agent_needs_input: true, agent_errored: true, pr_activity: true },
  };
  await page.route(/\/api\/v1\/command$/, async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    const type = String(body.type ?? '');
    if (!type.startsWith('discord_')) return route.fallback();
    sent.push(body);
    if (type === 'discord_app_id_save') {
      const id = String(body.value);
      state = { ...state, app_id: id, install_url: `https://discord.com/oauth2/authorize?client_id=${id}&scope=bot%20applications.commands&permissions=309237713920` };
    }
    if (type === 'discord_token_save') state = { ...state, token_saved: true };
    if (type === 'discord_test') {
      return route.fulfill({ json: { type: 'discord_test', ok: false, message: 'Connected as @noyce.', app_id: '999999999999999999', warning: 'The bot token belongs to application 999999999999999999, but the Application ID field says 123456789012345678. The install link would add a different bot. Paste the Application ID of the app whose token you saved.' } });
    }
    return route.fulfill({ json: state });
  });

  await openApp();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Discord' }).click();

  await expect(page.getByRole('link', { name: 'Open the Developer Portal' })).toHaveAttribute('href', 'https://discord.com/developers/applications');
  await expect(page.getByText('Save the Application ID in step 2 to get the invite link.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Test connection' })).toBeDisabled();
  await expect(page.getByText('Leave Message Content Intent off')).toBeVisible();

  const appId = page.getByLabel('Application ID');
  await appId.fill('MTIz.abc.def');
  await page.getByRole('button', { name: 'Save ID' }).click();
  await expect(page.getByRole('alert')).toContainText('looks like the bot token');
  expect(sent.some((b) => b.type === 'discord_app_id_save')).toBe(false);

  await appId.fill('123456789012345678');
  await page.getByRole('button', { name: 'Save ID' }).click();
  await expect(page.getByText('Application ID saved.')).toBeVisible();
  const invite = page.getByRole('link', { name: 'Add the bot to a server' });
  await expect(invite).toHaveAttribute('href', 'https://discord.com/oauth2/authorize?client_id=123456789012345678&scope=bot%20applications.commands&permissions=309237713920');
  await expect(page.getByText(/permissions 309237713920/)).toBeVisible();

  await page.locator('#discord-token').fill('abc.def.ghi');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('Set. Stored in the credential store.')).toBeVisible();
  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByRole('alert')).toContainText('The bot token belongs to application 999999999999999999');

  for (const theme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: theme });
    const overflow = await page.locator('.guide-steps').evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(overflow).toBeLessThanOrEqual(1);
    const shots = process.env.NOYCE_BOTS_QA_DIR;
    if (shots) await page.locator('.guide-steps').screenshot({ path: `${shots}/discord-guide-390-${theme}.png` });
  }
});
