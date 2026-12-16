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
      json: { ok: true, workspace_name: 'Acme Eng', bot_user: 'noyce-bot' },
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

  await expect(page.getByRole('region', { name: 'Connection' }).getByText('Not connected')).toBeVisible();
  await page.getByText('Other ways to connect', { exact: true }).click();
  await page.locator('#slack-secret-input').fill('xoxb-mock-token-12345');
  await page.getByRole('region', { name: 'Connection' }).getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByText('Connection verified for Acme Eng.')).toBeVisible();

  await page.getByRole('region', { name: 'Connection' }).getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Connected to Acme Eng')).toBeVisible();

  // Searchable channel picker (styled popover, no native select).
  await page.getByRole('button', { name: /Select channel/i }).click();
  await page.getByRole('combobox', { name: 'Search Slack channels' }).fill('alert');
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
  await expect(page.getByRole('heading', { name: 'Slack', exact: true })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Open Slack' })).toBeVisible();
  await page.getByText('Other ways to connect', { exact: true }).click();
  await expect(page.getByRole('region', { name: 'Connection' }).getByRole('button', { name: 'Test connection' })).toBeVisible();
});

const baseState = {
  enabled: true,
  mode: 'bot_token',
  workspace_name: 'Acme Eng',
  bot_user: 'noyce-bot',
  default_channel: null,
  project_channels: {},
  events: { agent_finished: true, agent_needs_input: true, agent_errored: true, pr_activity: true },
  has_secret: true,
};

async function openSlack(page: import('@playwright/test').Page, openApp: () => Promise<void>) {
  await openApp();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Slack' }).click();
}

test('Settings > Slack shows Slack error text with recovery steps', async ({ page, openApp }) => {
  await page.route(/\/api\/v1\/settings\/slack$/, (route) => route.fulfill({ json: baseState }));
  await page.route(/\/api\/v1\/settings\/slack\/channels$/, (route) =>
    route.fulfill({
      status: 400,
      json: {
        ok: false,
        code: 'missing_scope',
        message: 'Slack token is missing the `channels:read` scope. Add it under OAuth & Permissions and reinstall the app.',
      },
    }),
  );
  await page.route(/\/api\/v1\/settings\/slack\/test-message$/, (route) =>
    route.fulfill({
      status: 400,
      json: { ok: false, code: 'not_in_channel', message: 'The Slack bot is not in `#eng`. Run /invite in that channel, then try again.' },
    }),
  );
  await openSlack(page, openApp);
  await expect(page.getByText('missing the `channels:read` scope')).toBeVisible();
  await page.getByRole('button', { name: 'Send test message' }).click();
  await expect(page.getByText('The Slack bot is not in `#eng`')).toBeVisible();
});

test('Settings > Slack picker: Escape closes only the list, arrows pick, and mode switch waits for Save', async ({ page, openApp }) => {
  const posts: Record<string, unknown>[] = [];
  // Like the daemon, answer a save with the settings it stored, so the picker shows the saved channel.
  let saved: Record<string, unknown> = { ...baseState };
  await page.route(/\/api\/v1\/settings\/slack$/, async (route) => {
    if (route.request().method() === 'POST') {
      const { secret: _secret, ...next } = route.request().postDataJSON();
      posts.push(route.request().postDataJSON());
      saved = { ...saved, ...next };
    }
    return route.fulfill({ json: saved });
  });
  await page.route(/\/api\/v1\/settings\/slack\/channels$/, (route) =>
    route.fulfill({
      json: {
        channels: [
          { id: 'C1', name: 'alpha', is_private: false, is_member: true },
          { id: 'C2', name: 'beta', is_private: false, is_member: false },
        ],
      },
    }),
  );
  await openSlack(page, openApp);

  const trigger = page.getByRole('button', { name: /Select channel/i }).first();
  await trigger.click();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('listbox', { name: 'Slack channels' })).toHaveCount(0);
  await expect(page.getByRole('heading', { name: 'Slack', exact: true })).toBeVisible();
  await expect(trigger).toBeFocused();

  await trigger.click();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('button', { name: /#beta/ })).toBeVisible();
  expect(posts.at(-1)).toMatchObject({ default_channel: { id: 'C2' } });

  await page.getByText('Other ways to connect', { exact: true }).click();
  await page.getByRole('radio', { name: 'Incoming webhook' }).click();
  await expect(page.getByText(/Nothing changes until you save/)).toBeVisible();
  const before = posts.length;
  await page.getByRole('switch', { name: 'Notify when agent finishes' }).click();
  expect(posts.length).toBe(before + 1);
  expect(posts.at(-1)).toMatchObject({ mode: 'bot_token' });
});

test('Settings > Slack asks before disconnecting', async ({ page, openApp }) => {
  let deleted = false;
  await page.route(/\/api\/v1\/settings\/slack$/, async (route) => {
    if (route.request().method() === 'DELETE') deleted = true;
    return route.fulfill({ json: baseState });
  });
  await page.route(/\/api\/v1\/settings\/slack\/channels$/, (route) => route.fulfill({ json: { channels: [] } }));
  await openSlack(page, openApp);
  await page.getByRole('button', { name: 'Disconnect' }).click();
  expect(deleted).toBe(false);
  await page.getByRole('button', { name: 'Keep connected' }).click();
  await page.getByRole('button', { name: 'Disconnect' }).click();
  await page.getByRole('button', { name: 'Yes, disconnect' }).click();
  await expect.poll(() => deleted).toBe(true);
});

test('Settings > Slack explains bare HTTP failures and Retry runs the request again', async ({ page, openApp }) => {
  let tests = 0;
  await page.route(/\/api\/v1\/settings\/slack$/, (route) => route.fulfill({ json: baseState }));
  await page.route(/\/api\/v1\/settings\/slack\/channels$/, (route) => route.fulfill({ json: { channels: [] } }));
  await page.route(/\/api\/v1\/settings\/slack\/test-connection$/, (route) => {
    tests += 1;
    if (tests === 1) return route.fulfill({ status: 500, json: { error: 'Internal server error' } });
    if (tests === 2) return route.fulfill({ status: 404, json: { error: 'Not found' } });
    return route.fulfill({ json: { ok: true, workspace_name: 'Acme Eng' } });
  });
  await openSlack(page, openApp);

  await page.getByText('Other ways to connect', { exact: true }).click();
  await page.getByRole('region', { name: 'Connection' }).getByRole('button', { name: 'Test connection' }).click();
  const alert = page.getByRole('alert').filter({ hasText: 'hit a problem' });
  await expect(alert).toContainText('HTTP 500');
  await expect(alert).toContainText('Try again');
  await expect(alert).not.toContainText(/^Internal server error$/);
  await alert.getByRole('button', { name: 'Retry' }).click();

  const notFound = page.getByRole('alert').filter({ hasText: 'could not find' });
  await expect(notFound).toContainText('restart Noyce');
  await expect(notFound.getByRole('button', { name: 'Retry' })).toHaveCount(0);
  await page.getByRole('region', { name: 'Connection' }).getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByText('Connection verified for Acme Eng.')).toBeVisible();
});

test('Settings > Slack lists public channels and says private ones need groups:read', async ({ page, openApp }) => {
  await page.route(/\/api\/v1\/settings\/slack$/, (route) => route.fulfill({ json: baseState }));
  await page.route(/\/api\/v1\/settings\/slack\/channels$/, (route) =>
    route.fulfill({
      json: {
        channels: [{ id: 'C200', name: 'general', is_private: false, is_member: true }],
        note: 'Only public channels are listed. To pick a private channel, add the groups:read scope to your Slack app, reinstall it, and reload this list.',
      },
    }),
  );
  await openSlack(page, openApp);
  await expect(page.getByRole('note')).toContainText('groups:read');
  await page.getByRole('button', { name: /Select channel/i }).click();
  await expect(page.getByRole('option', { name: /#general/i })).toBeVisible();
});

test('Settings > Slack project override input shows its whole placeholder on desktop', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.route(/\/api\/v1\/settings\/slack$/, (route) => route.fulfill({ json: baseState }));
  await page.route(/\/api\/v1\/settings\/slack\/channels$/, (route) => route.fulfill({ json: { channels: [] } }));
  await openSlack(page, openApp);
  const input = page.locator('#slack-project-override');
  const box = await input.boundingBox();
  expect(box!.width).toBeGreaterThanOrEqual(330);
});

test('Settings > Slack switches have a 44px touch target on a phone', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route(/\/api\/v1\/settings\/slack$/, (route) => route.fulfill({ json: baseState }));
  await page.route(/\/api\/v1\/settings\/slack\/channels$/, (route) => route.fulfill({ json: { channels: [] } }));
  await openSlack(page, openApp);
  const toggle = page.getByRole('switch', { name: 'Notify when agent finishes' });
  await toggle.scrollIntoViewIfNeeded();
  const box = (await toggle.boundingBox())!;
  const reaches = await toggle.evaluate((el, { y }) => document.elementFromPoint(el.getBoundingClientRect().x + 20, y) === el, { y: box.y - 8 });
  expect(reaches).toBe(true);
  const reachesBelow = await toggle.evaluate((el, { y }) => document.elementFromPoint(el.getBoundingClientRect().x + 20, y) === el, { y: box.y + box.height + 8 });
  expect(reachesBelow).toBe(true);
});

// The guided panel: the manifest link, token checks that say which token goes where, and a Test
// that names the failing token. Every Slack call is mocked; nothing reaches Slack.
test('Settings > Slack guided setup creates the app from a manifest and tests each token on its own', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  const manifest = {
    display_information: { name: 'Noyce', description: 'Ask your Noyce coding agents from Slack. Runs on your own computer.' },
    features: { bot_user: { display_name: 'Noyce', always_online: true } },
    oauth_config: { scopes: { bot: ['app_mentions:read', 'chat:write', 'im:history'] } },
    settings: { event_subscriptions: { bot_events: ['app_mention', 'message.im'] }, socket_mode_enabled: true, org_deploy_enabled: false, token_rotation_enabled: false },
  };
  let state = { ...baseState, enabled: false, has_secret: false, workspace_name: null as string | null, bot_user: null as string | null };
  let appSaved = false;
  let botWorks = false;
  const posts: Record<string, unknown>[] = [];
  const secrets: Record<string, unknown>[] = [];
  const botTests: Record<string, unknown>[] = [];
  await page.route(/\/api\/v1\/settings\/slack$/, async (route) => {
    if (route.request().method() === 'POST') {
      const body = route.request().postDataJSON();
      posts.push(body);
      state = { ...state, ...body, has_secret: true };
      delete (state as Record<string, unknown>).secret;
    }
    return route.fulfill({ json: state });
  });
  await page.route(/\/api\/v1\/settings\/slack\/channels$/, (route) => route.fulfill({ json: { channels: [] } }));
  await page.route(/\/api\/v1\/bots\/setup/, (route) => route.fulfill({ json: {
    profile_id: 'default',
    slack: { app_token_saved: appSaved, bot_token_saved: state.has_secret, scopes: manifest.oauth_config.scopes.bot, name_scope: 'chat:write.customize', events: ['app_mention', 'message.im'], manifest },
  } }));
  await page.route(/\/api\/v1\/bots\/secret$/, (route) => {
    const body = route.request().postDataJSON();
    secrets.push(body);
    appSaved = Boolean(body.value);
    return route.fulfill({ json: { ok: true, saved: appSaved } });
  });
  await page.route(/\/api\/v1\/settings\/slack\/test-connection$/, (route) => botWorks
    ? route.fulfill({ json: { ok: true, workspace_name: 'Acme Eng', bot_user: 'noyce' } })
    : route.fulfill({ status: 400, json: { ok: false, code: 'invalid_token', message: 'Slack rejected the bot token. It may have been revoked.' } }));
  await page.route(/\/api\/v1\/bots\/test$/, (route) => {
    botTests.push(route.request().postDataJSON());
    return route.fulfill({ json: { ok: true, app_id: 'A1', message: 'Socket Mode works.' } });
  });
  await openSlack(page, openApp);

  const guide = page.getByRole('region', { name: 'Create the Slack app' });
  const open = guide.getByRole('link', { name: 'Open Slack' });
  const href = (await open.getAttribute('href'))!;
  expect(href.startsWith('https://api.slack.com/apps?new_app=1&manifest_json=')).toBe(true);
  expect(JSON.parse(new URL(href).searchParams.get('manifest_json')!)).toEqual(manifest);
  await expect(open).toHaveAttribute('target', '_blank');
  await guide.getByRole('button', { name: 'Copy manifest' }).click();
  await expect(guide.getByText(/Manifest copied/)).toBeVisible();
  expect(JSON.parse(await page.evaluate(() => navigator.clipboard.readText()))).toEqual(manifest);
  await guide.getByText('What the app can do').click();
  await expect(guide.getByText('message.im')).toBeVisible();

  // The webhook option waits, collapsed, under Other ways to connect.
  await expect(page.getByRole('radio', { name: 'Incoming webhook' })).toBeHidden();

  // Step 2 refuses the app-level token and says where it goes.
  const bot = guide.getByLabel('Bot token (xoxb)');
  await bot.fill('xapp-1-A1-wrong-box');
  await guide.getByRole('button', { name: 'Save bot token' }).click();
  await expect(guide.getByRole('alert')).toContainText('It goes in step 3');
  expect(posts).toHaveLength(0);
  await bot.fill('xoxb-1-2-good');
  await guide.getByRole('button', { name: 'Save bot token' }).click();
  await expect(guide.getByText('Bot token saved')).toBeVisible();
  expect(posts.at(-1)).toMatchObject({ mode: 'bot_token', secret: 'xoxb-1-2-good' });
  await expect(bot).toHaveValue('');

  // Step 3 refuses the bot token.
  const app = guide.getByLabel('App-level token (xapp)');
  await app.fill('xoxb-1-2-good');
  await guide.getByRole('button', { name: 'Save app token' }).click();
  await expect(guide.getByRole('alert')).toContainText('It goes in step 2');
  expect(secrets).toHaveLength(0);
  await app.fill('xapp-1-A1-good');
  await guide.getByRole('button', { name: 'Save app token' }).click();
  await expect(guide.getByText('App-level token saved')).toBeVisible();
  expect(secrets).toEqual([{ name: 'slack_app', value: 'xapp-1-A1-good' }]);

  // Test names the token that failed and keeps the one that works.
  await guide.getByRole('button', { name: 'Test both tokens' }).click();
  const results = guide.getByRole('list', { name: 'Test results' });
  await expect(results).toContainText('Bot token (xoxb) failed: Slack rejected the bot token.');
  await expect(results).toContainText('App-level token (xapp) works');
  expect(botTests.at(-1)).toEqual({ kind: 'slack', app_only: true });
  await expect(guide.getByText(/^All set/)).toHaveCount(0);

  botWorks = true;
  await guide.getByRole('button', { name: 'Test both tokens' }).click();
  await expect(results).toContainText('Bot token (xoxb) works: connected to Acme Eng as @noyce.');
  await expect(guide.getByText(/^All set/)).toBeVisible();

  // Fits a phone in both themes.
  for (const theme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: theme });
    const overflow = await guide.evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(overflow).toBeLessThanOrEqual(1);
    const shots = process.env.NOYCE_BOTS_QA_DIR;
    if (shots) await guide.screenshot({ path: `${shots}/slack-guide-390-${theme}.png` });
  }
});
