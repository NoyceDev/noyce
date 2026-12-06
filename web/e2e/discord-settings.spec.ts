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
