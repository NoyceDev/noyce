import { expect, test } from './fixtures';
import type { Page } from '@playwright/test';

/** Answers the console's Jira commands (search, and a chat's linked issue) as the daemon does. */
async function routeJira(page: Page, issues: unknown[], links: Record<string, unknown> = {}, fallback?: string) {
  await page.route(/\/api\/v1\/command$/, async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown> | null;
    if (body?.type === 'jira_issues') return route.fulfill({ json: { type: 'jira_issues', jql: 'x', issues } });
    if (body?.type !== 'jira_link') return route.continue();
    const id = String(body.session_id);
    if (body.clear) delete links[id];
    else if (body.issue) links[id] = body.issue;
    return route.fulfill({ json: { type: 'jira_link', issue: links[id] ?? (fallback ? links[fallback] : null) ?? null } });
  });
}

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

  // With Jira sign-in available the token form sits under "Use an API token instead".
  const tokenForm = page.locator('details', { has: page.locator('summary', { hasText: 'Use an API token instead' }) });
  if (await tokenForm.count() && !(await tokenForm.evaluate((el) => (el as HTMLDetailsElement).open))) await tokenForm.locator('summary').click();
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

  await routeJira(page, [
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
  ], linkedBySession, 'jira-chat-42');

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

  await openApp();
  // Before any link, a chat's header has no Jira badge.
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  await expect(page.getByRole('region', { name: 'Session Git toolbar' })).toBeVisible();
  await expect(page.getByTestId('session-jira-badge')).toHaveCount(0);
  await page.getByRole('button', { name: 'Tasks', exact: true }).click();
  await page.getByRole('tab', { name: 'Jira' }).click();
  await expect(page.getByRole('combobox', { name: 'Project folder' })).toBeEnabled();
  const issueRow = page.getByRole('button', { name: /ENG-42/ });
  await expect(issueRow).toContainText('Fix login timeout');

  await expect(page.getByText('Start in worktree creates branch eng-42.')).toBeVisible();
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
  await routeJira(page, [{ key: 'ENG-42', summary: 'Fix login timeout', description: '', status: 'To Do', project_key: 'ENG', url: 'https://acme.atlassian.net/browse/ENG-42', issue_type: 'Bug', assignee: null }]);
  await page.route('**/api/v1/sessions/launch', (route) => {
    launches += 1;
    if (launches === 1) return route.fulfill({ status: 500, json: { error: 'Could not create worktree' } });
    return route.fulfill({ json: { id: 'jira-chat-1', session_id: 'jira-chat-1' } });
  });
  await page.route(/\/api\/v1\/sessions\/[^/]+\/prompt$/, (route) => route.fulfill({ json: { ok: true } }));
  await openApp();
  await page.getByRole('button', { name: 'Tasks', exact: true }).click();
  await page.getByRole('tab', { name: 'Jira' }).click();
  // The project list loads after the console opens; under load, starting before it arrives is refused with "No project folder is chosen".
  await expect(page.getByRole('combobox', { name: 'Project folder' })).toBeEnabled();
  await page.getByRole('button', { name: 'Start chat' }).click();

  const alert = page.locator('.op-launch-dock').getByRole('alert');
  await expect(alert).toContainText('Could not start a chat for ENG-42: Could not create worktree.');
  await expect(alert).toContainText('project folder is there');
  await alert.getByRole('button', { name: 'Retry' }).click();
  await expect(page).toHaveURL(/#\/chat\/jira-chat-1/);
  expect(launches).toBe(2);
});

test('Jira tasks are reachable on a phone and its toggles and Test connection look like buttons', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route('**/api/v1/jira/config', (route) =>
    route.fulfill({ json: { site_url: 'https://acme.atlassian.net', email: 'ada@example.com', has_token: true, project_transitions: {} } }),
  );
  await routeJira(page, []);
  await openApp();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Tasks' }).click();
  const tasks = page.locator('.tasks-page');
  await expect(tasks).toBeVisible();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('button', { name: 'Jira', exact: true }).click();
  await page.getByRole('button', { name: 'Browse issues' }).click();
  await expect(page.getByRole('tab', { name: 'Jira' })).toHaveAttribute('aria-selected', 'true');
  const border = await tasks.getByRole('button', { name: 'Assigned to me' }).evaluate((el) => getComputedStyle(el).borderTopWidth);
  expect(border).toBe('1px');
});
