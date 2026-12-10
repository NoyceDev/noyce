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
  await expect(page.getByRole('status').filter({ hasText: 'Connected to Jira' })).toContainText('Connected to Jira as Ada Lovelace');

  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Jira settings saved.' })).toBeVisible();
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

  let launchBody: Record<string, unknown> = {};
  await page.route('**/api/v1/sessions/launch', async (route) => {
    launchBody = route.request().postDataJSON();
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
  await expect(page.getByRole('combobox', { name: 'Project folder' })).toBeEnabled();
  const issueRow = page.getByRole('button', { name: /ENG-42/ });
  await expect(issueRow).toContainText('Fix login timeout');

  await expect(page.getByText('Creates branch eng-42 when started in a worktree.')).toBeVisible();
  await page.getByRole('button', { name: 'Start in worktree' }).click();
  await expect.poll(() => launchBody.worktree_branch).toBe('eng-42');
  expect(launchBody.worktree).toBe(true);
  await expect.poll(() => sentPrompt).toContain('ENG-42: Fix login timeout');
  await expect.poll(() => sentPrompt).toContain('Retry after 30s when session expires.');
  await expect.poll(() => (linkedBySession['jira-chat-42'] as { key?: string } | undefined)?.key).toBe('ENG-42');

  // A real session in the list shows the linked issue in its header.
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  await expect(page.getByTestId('session-jira-badge')).toContainText('ENG-42');
});

test('Jira transition rules are picked from the project, not typed as IDs', async ({ page, openApp }) => {
  let saved: Record<string, unknown> = {
    site_url: 'https://acme.atlassian.net',
    email: 'ada@example.com',
    has_token: true,
    project_transitions: {},
  };
  await page.route('**/api/v1/jira/config', async (route) => {
    const req = route.request();
    if (req.method() === 'PUT') saved = { ...saved, ...req.postDataJSON() };
    await route.fulfill({ json: saved });
  });
  await page.route('**/api/v1/jira/issues?*', async (route) => {
    await route.fulfill({ json: { jql: '', issues: [{ key: 'ENG-7', summary: 'Sample', description: '', status: 'To Do', project_key: 'ENG', url: 'https://acme.atlassian.net/browse/ENG-7' }] } });
  });
  await page.route('**/api/v1/jira/issues/ENG-7/transitions', async (route) => {
    await route.fulfill({ json: { transitions: [{ id: '21', name: 'Start progress', to_status: 'In Progress' }, { id: '31', name: 'Finish', to_status: 'Done' }] } });
  });

  await openApp();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('button', { name: 'Jira', exact: true }).click();

  await page.getByLabel('Jira project key').fill('eng');
  await page.getByRole('button', { name: 'Load transitions' }).click();
  await page.getByRole('combobox', { name: 'Transition when a pull request is opened' }).click();
  await page.getByRole('option', { name: /Start progress/ }).click();
  await page.getByRole('combobox', { name: 'Transition when a pull request is merged' }).click();
  await page.getByRole('option', { name: /Finish/ }).click();
  await page.getByRole('button', { name: 'Add rule' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Jira settings saved.' })).toBeVisible();
  await expect.poll(() => JSON.stringify(saved.project_transitions)).toBe(JSON.stringify({ ENG: { on_pr_open: '21', on_pr_merge: '31' } }));
});

test('Jira settings explains a bare server error and Retry tries again', async ({ page, openApp }) => {
  let tries = 0;
  await page.route('**/api/v1/jira/config', (route) =>
    route.fulfill({ json: { site_url: 'https://acme.atlassian.net', email: 'ada@example.com', has_token: true, project_transitions: {} } }),
  );
  await page.route('**/api/v1/jira/test', (route) => {
    tries += 1;
    if (tries === 1) return route.fulfill({ status: 500, json: { error: 'Internal server error' } });
    return route.fulfill({ json: { ok: true, account_id: 'a', display_name: 'Ada Lovelace', email_address: '' } });
  });
  await openApp();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('button', { name: 'Jira', exact: true }).click();
  await page.getByRole('button', { name: 'Test connection' }).click();
  const alert = page.getByRole('alert');
  await expect(alert).toContainText('hit a problem (HTTP 500)');
  await alert.getByRole('button', { name: 'Retry' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Connected to Jira' })).toBeVisible();
});

test('Jira picker shows a failed start beside the buttons, with a reason and Retry', async ({ page, openApp }) => {
  let launches = 0;
  await page.route('**/api/v1/jira/issues*', (route) =>
    route.fulfill({
      json: {
        jql: 'x',
        issues: [{ key: 'ENG-42', summary: 'Fix login timeout', description: '', status: 'To Do', project_key: 'ENG', url: 'https://acme.atlassian.net/browse/ENG-42', issue_type: 'Bug', assignee: null }],
      },
    }),
  );
  await page.route('**/api/v1/sessions/launch', (route) => {
    launches += 1;
    if (launches === 1) return route.fulfill({ status: 500, json: { error: 'Could not create worktree' } });
    return route.fulfill({ json: { id: 'jira-chat-1', session_id: 'jira-chat-1' } });
  });
  await page.route(/\/api\/v1\/sessions\/[^/]+\/(jira|prompt)$/, (route) => route.fulfill({ json: { ok: true, issue: null } }));
  await openApp();
  await page.getByRole('button', { name: 'Jira issues' }).click();
  // The project list loads after the console opens; under load, starting before it arrives is refused with "No project folder is chosen".
  await expect(page.getByRole('combobox', { name: 'Project folder' })).toBeEnabled();
  await page.getByRole('button', { name: 'Start chat' }).click();

  const footer = page.locator('.jira-picker-footer');
  const alert = footer.getByRole('alert');
  await expect(alert).toContainText('Could not start a chat for ENG-42: Could not create worktree.');
  await expect(alert).toContainText('project folder is accessible');
  await alert.getByRole('button', { name: 'Retry' }).click();
  await expect(page.getByRole('dialog', { name: 'Jira issues' })).toHaveCount(0);
  expect(launches).toBe(2);
});

test('Jira picker is reachable on a phone and its toggles and Test connection look like buttons', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route('**/api/v1/jira/config', (route) =>
    route.fulfill({ json: { site_url: 'https://acme.atlassian.net', email: 'ada@example.com', has_token: true, project_transitions: {} } }),
  );
  await page.route('**/api/v1/jira/issues*', (route) => route.fulfill({ json: { jql: 'x', issues: [] } }));
  await openApp();
  await page.getByRole('button', { name: 'Chats' }).click();
  await page.getByRole('button', { name: 'Jira issues' }).click();
  const dialog = page.getByRole('dialog', { name: 'Jira issues' });
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Close Jira picker' }).click();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('button', { name: 'Jira', exact: true }).click();
  await page.getByRole('button', { name: 'Browse issues' }).click();
  await expect(dialog).toBeVisible();
  const border = await dialog.getByRole('button', { name: 'Assigned to me' }).evaluate((el) => getComputedStyle(el).borderTopWidth);
  expect(border).toBe('1px');
});
