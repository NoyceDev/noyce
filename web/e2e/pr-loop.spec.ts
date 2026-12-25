import path from 'node:path';
import { expect, test } from './fixtures';

// The Overview "Pull request" row is a glance: its status in plain words, and a click opens the
// pull request tab (or the create form when the branch has none yet).

function prStatus(existing: boolean, failing = true) {
  return {
    type: 'git_pr_status',
    pr: {
      forge: 'github', branch: 'feat/pr-child', remote: 'git@github.com:org/repo.git', dirty: false, approvals: null, gh_error: null,
      existing_pr: existing ? { number: 512, url: 'https://github.com/org/repo/pull/512', state: 'OPEN', title: 'feat(daemon): add PR loop', base_branch: 'main' } : null,
      checks: existing ? [
        { name: 'cargo test', status: 'COMPLETED', conclusion: failing ? 'FAILURE' : 'SUCCESS', details_url: '' },
        { name: 'web lint', status: 'COMPLETED', conclusion: 'SUCCESS', details_url: '' },
      ] : [],
      reviews: [],
    },
  };
}

test.describe('Overview pull request row', () => {
  test('shows the status at a glance and opens the pull request tab', async ({ page, openApp }) => {
    await page.route('**/api/v1/command', async (route) => {
      const req = route.request().postDataJSON() as Record<string, unknown> | null;
      if (req?.type === 'git_pr_status') return route.fulfill({ json: prStatus(true) });
      if (req?.type === 'pr_review_view') {
        return route.fulfill({ json: { type: 'pr_review_view', pr: {
          forge: 'github', number: 512, title: 'feat(daemon): add PR loop', body: 'Summary', url: 'https://github.com/org/repo/pull/512', state: 'OPEN', is_draft: false,
          author: 'me', head_branch: 'feat/pr-child', base_branch: 'main', mergeable: 'MERGEABLE', review_decision: null,
          checks: [{ name: 'cargo test', state: 'failed', conclusion: 'FAILURE', duration_secs: 135, details_url: null, run_id: '999' }],
          reviews: [], comments: [], threads: [], notes: [], viewer: 'me',
          capabilities: Object.fromEntries(['approve', 'request_changes', 'comment', 'ready', 'draft', 'merge', 'close', 'reopen', 'failing_logs'].map((k) => [k, { available: true, reason: null }])),
        } } });
      }
      return route.continue();
    });
    await openApp();
    await page.locator('.chat-row').first().click();

    const row = page.getByRole('button', { name: /Pull request: #512 open · 1 check failing/ });
    await expect(row).toBeVisible();
    await expect(row).not.toHaveAttribute('aria-expanded');
    await row.click();
    const tab = page.locator('[data-pane="pr:512"]');
    await expect(tab.getByText('feat(daemon): add PR loop').first()).toBeVisible();
    // Watching CI lives on the Checks tab, not in the header.
    await expect(tab.getByRole('checkbox', { name: /Re-check every 45 seconds/ })).toHaveCount(0);
    await tab.getByRole('tab', { name: /Checks/ }).click();
    await expect(tab.getByRole('checkbox', { name: /Re-check every 45 seconds/ })).toBeVisible();
  });

  test('its arrow stands under the arrows of the other rows', async ({ page, openApp }) => {
    await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
    // As wide as somebody can pull it: the status takes part of the row only.
    await page.setViewportSize({ width: 2400, height: 1200 });
    let existing = false;
    await page.route('**/api/v1/command', (route) => route.request().postDataJSON()?.type === 'git_pr_status'
      ? route.fulfill({ json: prStatus(existing) }) : route.fallback());
    const arrow = (name: string) => page.locator('.overview .ov-row', { hasText: name }).locator('svg').last().evaluate((el) => Math.round(el.getBoundingClientRect().right));
    for (const status of [/Pull request: None yet/, /Pull request: #512 open/]) {
      await openApp();
      await page.locator('.chat-row').first().click();
      await expect(page.getByRole('button', { name: status })).toBeVisible();
      expect(await arrow('Pull request')).toBe(await arrow('Browser'));
      existing = true;
    }
  });

  test('"None yet" opens the create form, which drafts from the changes and can create a draft', async ({ page, openApp }) => {
    const asked: Record<string, unknown>[] = [];
    let created = false;
    await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
      const response = await route.fetch();
      const body = await response.json();
      for (const s of body.sessions || []) { s.repo_path = s.repo_path || 'C:/work/pr-loop'; s.managed = true; }
      return route.fulfill({ response, json: body });
    });
    await page.route('**/api/v1/command', async (route) => {
      const req = route.request().postDataJSON() as Record<string, unknown> | null;
      if (req) asked.push(req);
      if (req?.type === 'git_pr_status') return route.fulfill({ json: prStatus(created, false) });
      if (req?.type === 'git_branches') return route.fulfill({ json: { type: 'git_branches', branches: ['main', 'feat/pr-parent', 'feat/pr-child'], details: [] } });
      if (req?.type === 'pr_loop_draft') {
        return route.fulfill({ json: { type: 'pr_loop_draft', ok: true, branch: 'feat/pr-child', draft: { commit_message: 'feat(daemon): pr child', pr_title: 'feat(daemon): pr child', pr_body: '## Summary' } } });
      }
      if (req?.type === 'git_open_pr') { created = true; return route.fulfill({ json: { type: 'git_action_ack', ok: true, message: 'Draft pull request opened.' } }); }
      if (req?.type === 'pr_review_view') return route.fulfill({ json: { type: 'error', message: 'Stop here.' } });
      return route.continue();
    });
    await openApp();
    await page.locator('.chat-row').first().click();

    await page.getByRole('button', { name: /Pull request: None yet/ }).click();
    const form = page.locator('[data-pane="pr:new"]');
    await form.getByRole('button', { name: 'Draft from changes' }).click();
    await expect(form.getByLabel(/Suggested commit message/)).toHaveValue('feat(daemon): pr child');
    await expect(form.getByLabel('Title')).toHaveValue('feat(daemon): pr child');
    await form.getByRole('checkbox', { name: /Create as draft/ }).check();
    await form.getByRole('button', { name: 'Create draft pull request' }).click();
    await expect.poll(() => asked.find((r) => r.type === 'git_open_pr')).toMatchObject({ title: 'feat(daemon): pr child', base: 'main', draft: true });
    // The form becomes the new pull request's tab.
    await expect(page.locator('[data-pane="pr:512"]')).toBeVisible();
    await expect(form).toHaveCount(0);
  });

  test('phone (390px): the row fits without horizontal overflow', async ({ page, openApp }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await openApp();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1);
    expect(overflow).toBe(true);
  });

  test('a chat that was just started still reads its pull request', async ({ page, openApp }) => {
    const asked: Record<string, unknown>[] = [];
    await page.route('**/api/v1/command', async (route) => {
      const req = route.request().postDataJSON() as Record<string, unknown> | null;
      if (req?.type === 'git_pr_status') {
        asked.push(req);
        return route.fulfill({ json: prStatus(false) });
      }
      return route.continue();
    });
    await page.route(/\/api\/v1\/sessions\/hosted/, (route) => route.fulfill({ json: { sessions: [{ session_id: 'fresh-1', agent: 'claude', repo_path: 'C:/work/fresh', started_at: new Date().toISOString(), title: 'Fresh chat' }] } }));
    await openApp();
    await page.locator('.chat-row', { hasText: 'Fresh chat' }).click();
    await expect(page.getByRole('button', { name: /Pull request: None yet/ })).toBeVisible();
    expect(asked.length).toBeGreaterThan(0);
    expect(String(asked.at(-1)?.session_id ?? '')).not.toBe('');
  });
});
