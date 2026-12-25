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

test('Bitbucket settings saves workspace/username/token, tests connection, and shows plain-English errors', async ({ page, openApp }) => {
  let saved = { configured: false, workspace: '', username: '' };

  await page.route('**/api/v1/settings/bitbucket', async (route) => {
    if (route.request().method() === 'GET') {
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(saved) });
      return;
    }
    const body = route.request().postDataJSON() as { workspace?: string; username?: string; token?: string; clear?: boolean };
    if (body.clear) {
      saved = { configured: false, workspace: '', username: '' };
    } else {
      saved = {
        configured: Boolean(body.username && body.token),
        workspace: body.workspace || '',
        username: body.username || '',
      };
    }
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(saved) });
  });

  await page.route('**/api/v1/settings/bitbucket/test', async (route) => {
    const body = route.request().postDataJSON() as { workspace?: string; username?: string; token?: string };
    if (body.token === 'bad-token') {
      await route.fulfill({
        status: 400,
        contentType: 'application/json',
        body: JSON.stringify({
          ok: false,
          error:
            'Bitbucket rejected your credentials (HTTP 401). Your Atlassian email or your API token is wrong, revoked, or expired. API tokens sign in with your Atlassian account email, not your Bitbucket username. Open Settings > Bitbucket, check the email, create a new API token in your Atlassian account, and save it.',
        }),
      });
      return;
    }
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        ok: true,
        username: body.username || saved.username || 'alice',
        workspace: body.workspace || saved.workspace || 'acme',
        message: `Connected to Bitbucket Cloud workspace ${body.workspace || saved.workspace || 'acme'} as @${body.username || saved.username || 'alice'}.`,
      }),
    });
  });

  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('button', { name: 'Bitbucket', exact: true }).click();

  await expect(page.getByRole('heading', { name: 'Bitbucket', exact: true })).toBeVisible();
  await openTokenForm(page);
  await page.getByLabel('Bitbucket workspace').fill('acme');
  await page.getByLabel('Bitbucket Atlassian account email').fill('alice');
  const tokenInput = page.getByLabel('Bitbucket API token');
  await expect(tokenInput).toHaveAttribute('type', 'password');
  await tokenInput.fill('valid-api-token');

  await page.getByRole('button', { name: 'Save credentials' }).click();
  await expect(page.getByText('Bitbucket credentials saved in owner-private local storage.')).toBeVisible();

  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByText('Connected to Bitbucket Cloud workspace acme as @alice.')).toBeVisible();

  await tokenInput.fill('bad-token');
  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByRole('alert')).toContainText('HTTP 401');

  await page.getByRole('button', { name: 'Remove credentials' }).click();
  const ask = page.getByRole('alertdialog', { name: 'Remove the Bitbucket sign-in?' });
  await expect(ask).toContainText('The saved API token is deleted from this computer.');
  expect(saved.configured, 'nothing is removed before the answer').toBe(true);
  await ask.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(page.getByText('Bitbucket credentials removed.')).toBeVisible();
});

test('Bitbucket PR dialog renders Bitbucket Pipelines, comments, approvals, and merge action', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const s of body.sessions || []) s.managed = true;
    return route.fulfill({ response, json: body });
  });

  let merged = false;
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') {
      return route.fulfill({
        json: {
          type: 'session_changes',
          diff: '',
          files: [],
          git_branch: { name: 'feat/bitbucket-pr', upstream: 'origin/feat/bitbucket-pr', ahead: 1, behind: 0 },
          has_origin: true,
        },
      });
    }
    if (body.type === 'git_pr_status') {
      return route.fulfill({
        json: {
          type: 'git_pr_status',
          session_id: body.session_id,
          pr: {
            forge: 'bitbucket',
            branch: 'feat/bitbucket-pr',
            remote: 'git@bitbucket.org:acme/widget.git',
            dirty: false,
            existing_pr: {
              number: 42,
              url: 'https://bitbucket.org/acme/widget/pull-requests/42',
              state: merged ? 'MERGED' : 'OPEN',
              title: 'Add Bitbucket Cloud forge support',
              base_branch: 'main',
            },
            approvals: {
              approved: true,
              approved_count: 1,
              approvals_required: 1,
              approved_by: ['bob'],
            },
            checks: [
              { name: 'Bitbucket Pipelines #101', status: 'COMPLETED', conclusion: 'FAILURE', details_url: 'https://bitbucket.org/acme/widget/pipelines/101' },
            ],
            reviews: [
              { author: 'carol', state: 'COMMENTED', body: 'Please cover 429 rate-limit errors.' },
            ],
            gh_error: null,
          },
        },
      });
    }
    if (body.type === 'git_merge_pr') {
      merged = true;
      return route.fulfill({
        json: {
          type: 'git_action_ack',
          ok: true,
          message: 'Merged Bitbucket pull request #42 (abc1234).',
        },
      });
    }
    return route.fallback();
  });

  await openApp('#/');
  await page.locator('.chat-row').first().click();
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
  const remote = page.locator('[data-pane="git"]').getByRole('region', { name: 'Remote and pull request' });
  await remote.getByRole('button', { name: /Pull request/ }).click();

  await expect(remote.getByText('Existing PR #42 (OPEN):')).toBeVisible();
  await expect(remote.getByText('Bitbucket Pipelines', { exact: true })).toBeVisible();
  await expect(remote.getByText('Bitbucket Pipelines #101')).toBeVisible();
  await expect(remote.getByText('Please cover 429 rate-limit errors.')).toBeVisible();

  await remote.getByRole('button', { name: 'Merge pull request' }).click();
  await remote.getByRole('button', { name: 'Confirm merge' }).click();
  await expect(remote.getByText('Existing PR #42 (MERGED):')).toBeVisible();
});

test('Bitbucket settings explains a bare server error instead of showing it raw', async ({ page, openApp }) => {
  await page.route('**/api/v1/settings/bitbucket', (route) =>
    route.fulfill({ json: { configured: true, workspace: 'acme', username: 'alice' } }),
  );
  await page.route('**/api/v1/settings/bitbucket/test', (route) =>
    route.fulfill({ status: 503, json: { error: 'Service unavailable' } }),
  );
  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('button', { name: 'Bitbucket', exact: true }).click();
  await page.getByRole('button', { name: 'Test connection' }).click();
  await expect(page.getByRole('alert')).toContainText('Bitbucket or Noyce');
  await expect(page.getByRole('alert')).toContainText('HTTP 503');
});

test('bitbucket: Approve explains a refusal, then shows Approved by you', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await checkApproveFlow(page, openApp, 'bitbucket', 'Bitbucket did not accept your approval. Ask a teammate to approve it.');
});

test('bitbucket: Approve is a 44px target on a 390px phone', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await checkApproveFlow(page, openApp, 'bitbucket', 'Bitbucket did not accept your approval. Ask a teammate to approve it.');
  const box = await page.getByRole('button', { name: /Approve|Remove approval/ }).first().boundingBox();
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(44);
});
