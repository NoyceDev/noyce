import path from 'node:path';
import { test, expect } from './fixtures';
import { checkApproveFlow } from './approve-flow';

/** The token form sits under a closed "instead" area once sign-in is offered: open it. */
async function openTokenForm(page: import('@playwright/test').Page) {
  const closed = page.locator('details.set-advanced:not([open]) > summary');
  for (const summary of await closed.all()) await summary.click();
}

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) =>
    route.fulfill({
      path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'),
      contentType: 'text/javascript',
    }),
  );
  await page.route('**/app/app.css', (route) =>
    route.fulfill({
      path: path.resolve(__dirname, '../app-ui/app.css'),
      contentType: 'text/css',
    }),
  );
});

test('GitLab settings saves host/token, tests connection, and shows plain-English errors', async ({ page, openApp }) => {
  let saved = { configured: false, host: 'gitlab.com' };

  await page.route('**/api/v1/settings/gitlab', async (route) => {
    if (route.request().method() === 'GET') {
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(saved) });
      return;
    }
    const body = route.request().postDataJSON() as { host?: string; token?: string; clear?: boolean };
    if (body.clear) {
      saved = { configured: false, host: 'gitlab.com' };
    } else {
      saved = { configured: Boolean(body.token), host: body.host || 'gitlab.com' };
    }
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(saved) });
  });

  await page.route('**/api/v1/settings/gitlab/test', async (route) => {
    const body = route.request().postDataJSON() as { host?: string; token?: string };
    if (body.token === 'bad-token') {
      await route.fulfill({
        status: 400,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: false,
          error:
            'GitLab rejected your Personal Access Token (HTTP 401). The token may be invalid, revoked, or expired. Open Settings > GitLab, create a new token with the api scope, and save it.',
        }),
      });
      return;
    }
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        ok: true,
        username: 'alice',
        host: body.host || saved.host,
        message: `Connected to ${body.host || saved.host} as @alice.`,
      }),
    });
  });

  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('button', { name: 'GitLab', exact: true }).click();

  await expect(page.getByRole('heading', { name: 'GitLab', exact: true })).toBeVisible();
  await openTokenForm(page);
  await page.getByLabel('GitLab host').fill('https://git.example.com');
  const tokenInput = page.getByLabel('GitLab personal access token');
  await expect(tokenInput).toHaveAttribute('type', 'password');
  await tokenInput.fill('glpat-valid-token');
  await page.getByRole('button', { name: 'Save token' }).click();
  await expect(page.getByText('GitLab settings saved on this computer.')).toBeVisible();

  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByText('Connected to https://git.example.com as @alice.')).toBeVisible();

  await tokenInput.fill('bad-token');
  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByRole('alert')).toContainText('HTTP 401');
});

test('GitLab MR dialog renders Merge request wording, approvals, pipelines, and comments', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const s of body.sessions || []) s.managed = true;
    return route.fulfill({ response, json: body });
  });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') {
      return route.fulfill({
        json: {
          type: 'session_changes',
          diff: '',
          files: [],
          git_branch: { name: 'feat/gitlab-mr', upstream: 'origin/feat/gitlab-mr', ahead: 1, behind: 0 },
          has_origin: true,
        },
      });
    }
    if (body.type === 'git_pr_status') {
      return route.fulfill({
        json: {
          type: 'git_pr_status',
          pr: {
            forge: 'gitlab',
            branch: 'feat/gitlab-mr',
            remote: 'git@gitlab.com:group/app.git',
            dirty: false,
            existing_pr: {
              number: 42,
              url: 'https://gitlab.com/group/app/-/merge_requests/42',
              state: 'OPEN',
              title: 'Add GitLab forge support',
              base_branch: 'main',
            },
            approvals: { approved: true, approved_count: 1, approvals_required: 1, approved_by: ['bob'] },
            checks: [
              { name: 'Pipeline #1001', status: 'COMPLETED', conclusion: 'SUCCESS', details_url: 'https://gitlab.com/group/app/-/pipelines/1001' },
            ],
            reviews: [{ author: 'carol', state: 'COMMENTED', body: 'Looks good to merge.' }],
            gh_error: null,
          },
        },
      });
    }
    return route.continue();
  });

  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
  const remote = page.locator('[data-pane="git"]').getByRole('region', { name: 'Remote and pull request' });
  await remote.getByRole('button', { name: /Pull request/ }).click();

  await expect(page.getByText(/Existing MR !42/)).toBeVisible();
  await expect(page.getByText(/Approvals: 1 of 1 required \(Approved by @bob\)/)).toBeVisible();
  await expect(page.getByText('Pipelines', { exact: true })).toBeVisible();
  await expect(page.getByText('Pipeline #1001')).toBeVisible();
  await expect(page.getByText('MR comments (untrusted external text)')).toBeVisible();
  await expect(page.getByText(/Looks good to merge\./)).toBeVisible();
});

test('GitLab settings form fits a 390px phone viewport without horizontal overflow', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await page.route('**/api/v1/settings/gitlab', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ configured: true, host: 'gitlab.com' }) }),
  );
  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('button', { name: 'GitLab', exact: true }).click();
  // It closes when the answer that sign-in is offered comes in, which can be after the first look.
  await expect(async () => {
    await openTokenForm(page);
    await expect(page.getByLabel('GitLab host')).toBeVisible({ timeout: 500 });
  }).toPass({ timeout: 10_000 });
  await page.getByLabel('GitLab host').fill('git.example.com');
  // A saved token never moves to a new host: the token is needed again before saving.
  await expect(page.getByRole('button', { name: 'Save token' })).toBeDisabled();
  await expect(page.getByText(/The host changed from gitlab\.com to git\.example\.com/)).toBeVisible();
  await page.getByLabel('GitLab personal access token').fill('glpat-new');
  await expect(page.getByRole('button', { name: 'Save token' })).toBeEnabled();
  await expect(page.getByRole('button', { name: 'Test connection' })).toBeVisible();
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  expect(overflow).toBeLessThanOrEqual(0);
});

test('GitLab settings explains a bare 404 instead of showing it raw', async ({ page, openApp }) => {
  await page.route('**/api/v1/settings/gitlab', (route) =>
    route.fulfill({ json: { configured: true, host: 'gitlab.com' } }),
  );
  await page.route('**/api/v1/settings/gitlab/test', (route) =>
    route.fulfill({ status: 404, json: { error: 'Not found' } }),
  );
  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('button', { name: 'GitLab', exact: true }).click();
  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByRole('alert')).toContainText('GitLab could not find what Noyce asked for');
});

test('gitlab: Approve explains a refusal, then shows Approved by you', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await checkApproveFlow(page, openApp, 'gitlab', 'GitLab did not accept your approval (HTTP 403). Ask a teammate to approve it.');
});

test('gitlab: Approve is a 44px target on a 390px phone', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await checkApproveFlow(page, openApp, 'gitlab', 'GitLab did not accept your approval (HTTP 403). Ask a teammate to approve it.');
  const box = await page.getByRole('button', { name: /Approve|Remove approval/ }).first().boundingBox();
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(44);
});
