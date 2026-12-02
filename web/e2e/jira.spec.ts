import { expect, test } from './fixtures';

test('Jira Settings form tests connection, saves config, and surfaces plain-English errors', async ({ page, openApp }) => {
  let saved = {
    site_url: '',
    email: '',
    has_token: false,
    project_transitions: {},
  };

  await page.route('**/api/v1/jira/config', async (route) => {
    const req = route.request();
    if (req.method() === 'GET') {
      await route.fulfill({ json: saved });
      return;
    }
    if (req.method() === 'PUT') {
      const body = req.postDataJSON();
      if (body.clear) {
        saved = { site_url: '', email: '', has_token: false, project_transitions: {} };
      } else {
        saved = {
          site_url: body.site_url || saved.site_url,
          email: body.email || saved.email,
          has_token: Boolean(body.api_token || saved.has_token),
          project_transitions: body.project_transitions || saved.project_transitions,
        };
      }
      await route.fulfill({ json: saved });
      return;
    }
    await route.continue();
  });

  await page.route('**/api/v1/jira/test', async (route) => {
    const body = route.request().postDataJSON();
    if (body.api_token === 'bad-token') {
      await route.fulfill({
        status: 401,
        json: {
          code: 'jira_bad_token',
          error: 'Jira rejected your email or API token. Generate a new API token in Atlassian Account Settings and update it in Settings > Jira.',
        },
      });
      return;
    }
    await route.fulfill({
      json: {
        ok: true,
        account_id: 'acc-1',
        display_name: 'Ada Lovelace',
        email_address: 'ada@example.com',
      },
    });
  });

  await openApp();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('button', { name: 'Jira', exact: true }).click();

  await page.getByLabel('Jira site URL').fill('https://acme.atlassian.net');
  await page.getByLabel('Jira account email').fill('ada@example.com');
  await page.getByLabel('Jira API token').fill('bad-token');
  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByRole('alert')).toContainText('Jira rejected your email or API token');

  await page.getByLabel('Jira API token').fill('good-token');
  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByRole('status')).toContainText('Connected to Jira as Ada Lovelace');

  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('status')).toContainText('Jira settings saved.');
});

test('Jira issue picker filters issues, starts a chat, and shows linked issue in session header', async ({ page, openApp }) => {
  const linkedBySession: Record<string, unknown> = {};
  let sentPrompt = '';

  await page.route('**/api/v1/jira/issues*', async (route) => {
    await route.fulfill({
      json: {
        jql: 'assignee = currentUser() ORDER BY updated DESC',
        issues: [
          {
            key: 'ENG-42',
            summary: 'Fix login timeout',
            description: 'Retry after 30s when session expires.',
            status: 'In Progress',
            project_key: 'ENG',
            url: 'https://acme.atlassian.net/browse/ENG-42',
            issue_type: 'Bug',
            assignee: 'Ada Lovelace',
          },
        ],
      },
    });
  });

  await page.route('**/api/v1/sessions/launch', async (route) => {
    await route.fulfill({ json: { id: 'jira-chat-42', session_id: 'jira-chat-42' } });
  });

  await page.route('**/api/v1/sessions/*/prompt', async (route) => {
    const body = route.request().postDataJSON();
    sentPrompt = body?.text || body?.prompt || '';
    await route.fulfill({ json: { ok: true, type: 'sent' } });
  });

  await page.route(/\/api\/v1\/sessions\/[^/]+\/jira$/, async (route) => {
    const req = route.request();
    const id = req.url().split('/sessions/')[1].split('/jira')[0];
    if (req.method() === 'PUT') {
      linkedBySession[id] = req.postDataJSON();
      await route.fulfill({ json: { issue: linkedBySession[id] } });
      return;
    }
    if (req.method() === 'GET') {
      await route.fulfill({ json: { issue: linkedBySession[id] ?? linkedBySession['jira-chat-42'] ?? null } });
      return;
    }
    if (req.method() === 'DELETE') {
      delete linkedBySession[id];
      await route.fulfill({ json: { issue: null } });
      return;
    }
    await route.continue();
  });

  await openApp();
  await page.getByRole('button', { name: 'Jira issues' }).click();
  await expect(page.getByRole('dialog', { name: 'Jira issues' })).toBeVisible();
  const issueRow = page.getByRole('option', { name: /ENG-42/ });
  await expect(issueRow).toContainText('Fix login timeout');

  await page.getByRole('button', { name: 'Start chat' }).click();
  await expect.poll(() => sentPrompt).toContain('ENG-42: Fix login timeout');
  await expect.poll(() => sentPrompt).toContain('Retry after 30s when session expires.');
  await expect.poll(() => (linkedBySession['jira-chat-42'] as { key?: string } | undefined)?.key).toBe('ENG-42');

  // A real session in the list shows the linked issue in its header.
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  await expect(page.getByTestId('session-jira-badge')).toContainText('ENG-42');
});
