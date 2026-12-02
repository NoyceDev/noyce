import { expect, test } from './fixtures';

test('Settings > Slack connects, searches channels, toggles events, and sends a test message', async ({ page, openApp }) => {
  let state = {
    enabled: false,
    mode: 'bot_token',
    workspace_name: null as string | null,
    bot_user: null as string | null,
    default_channel: null as { id: string; name: string } | null,
    project_channels: {} as Record<string, { id: string; name: string }>,
    events: {
      agent_finished: true,
      agent_needs_input: true,
      agent_errored: true,
      pr_activity: true,
    },
    has_secret: false,
  };

  await page.route(/\/api\/v1\/settings\/slack$/, async (route) => {
    const method = route.request().method();
    if (method === 'GET') {
      return route.fulfill({ json: state });
    }
    if (method === 'POST') {
      const body = route.request().postDataJSON();
      state = {
        ...state,
        ...body,
        has_secret: Boolean(body.secret || state.has_secret),
      };
      delete (state as Record<string, unknown>).secret;
      return route.fulfill({ json: state });
    }
    if (method === 'DELETE') {
      state = { ...state, enabled: false, has_secret: false, workspace_name: null, default_channel: null };
      return route.fulfill({ json: state });
    }
    return route.continue();
  });

  await page.route(/\/api\/v1\/settings\/slack\/test-connection$/, async (route) => {
    return route.fulfill({
      json: { ok: true, workspace_name: 'Acme Eng', bot_user: 'gnomcode-bot' },
    });
  });

  await page.route(/\/api\/v1\/settings\/slack\/channels$/, async (route) => {
    return route.fulfill({
      json: {
        channels: [
          { id: 'C100', name: 'eng-alerts', is_private: true, is_member: true },
          { id: 'C200', name: 'general', is_private: false, is_member: true },
        ],
      },
    });
  });

  await page.route(/\/api\/v1\/settings\/slack\/test-message$/, async (route) => {
    return route.fulfill({ json: { ok: true } });
  });

  await openApp();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Slack' }).click();

  await expect(page.getByText('Not connected')).toBeVisible();
  await page.locator('#slack-secret-input').fill('xoxb-mock-token-12345');
  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByText('Connection verified for Acme Eng.')).toBeVisible();

  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Connected to Acme Eng')).toBeVisible();

  // Searchable channel picker (styled popover, no native select).
  await page.getByRole('button', { name: /Select channel/i }).click();
  await page.getByRole('textbox', { name: 'Search Slack channels' }).fill('alert');
  await page.getByRole('option', { name: /#eng-alerts/i }).click();
  await expect(page.getByRole('button', { name: /#eng-alerts/i })).toBeVisible();

  // Toggle event off and send test message.
  await page.getByRole('switch', { name: 'Notify when agent finishes' }).click();
  await page.getByRole('button', { name: 'Send test message' }).click();
  await expect(page.getByText('Test message sent to Slack.')).toBeVisible();
});

test('Settings > Slack works at 390px phone width', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route(/\/api\/v1\/settings\/slack$/, async (route) =>
    route.fulfill({
      json: {
        enabled: false,
        mode: 'bot_token',
        workspace_name: null,
        bot_user: null,
        default_channel: null,
        project_channels: {},
        events: { agent_finished: true, agent_needs_input: true, agent_errored: true, pr_activity: true },
        has_secret: false,
      },
    }),
  );

  await openApp();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Slack' }).click();
  await expect(page.getByRole('heading', { name: 'Slack' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Test connection' })).toBeVisible();
});
