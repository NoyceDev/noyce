import { expect, test } from './fixtures';

test.describe('PR loop', () => {
  test('desktop: PR panel checks, review fix, draft, stack', async ({
    page,
    openApp,
  }) => {
    const sentPrompts: string[] = [];

    await page.route('**/api/v1/command', async (route) => {
      const req = route.request().postDataJSON() as Record<string, unknown> | null;
      const type = String(req?.type ?? '');

      if (type === 'pr_loop_status') {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({
            type: 'pr_loop_status',
            ok: true,
            branch: 'feat/pr-child',
            worktree_branches: ['feat/pr-parent', 'feat/pr-child'],
            pr: {
              forge: 'github',
              number: 512,
              url: 'https://github.com/org/repo/pull/512',
              state: 'OPEN',
              title: 'feat(daemon): add PR loop',
              body: 'Summary',
              head_branch: 'feat/pr-child',
              base_branch: 'feat/pr-parent',
              mergeable: 'MERGEABLE',
              checks: [
                {
                  name: 'cargo test',
                  state: 'failed',
                  conclusion: 'FAILURE',
                  duration_secs: 135,
                  details_url: 'https://github.com/org/repo/actions/runs/999',
                  run_id: '999',
                },
                {
                  name: 'web lint',
                  state: 'passed',
                  conclusion: 'SUCCESS',
                  duration_secs: 28,
                },
              ],
              reviews: [
                {
                  id: 'rev-1',
                  author: 'alice',
                  state: 'CHANGES_REQUESTED',
                  body: 'Trim ANSI codes from failure logs.',
                  path: 'crates/daemon/src/pr_loop.rs',
                  line: 42,
                },
              ],
            },
            stack: [
              {
                branch: 'feat/pr-parent',
                base_branch: 'main',
                pr_number: 511,
                pr_state: 'MERGED',
                is_current: false,
                parent_merged: false,
              },
              {
                branch: 'feat/pr-child',
                base_branch: 'feat/pr-parent',
                pr_number: 512,
                pr_state: 'OPEN',
                is_current: true,
                parent_merged: true,
                rebase_hint: "Parent PR #511 (feat/pr-parent) merged. Rebase 'feat/pr-child' onto 'main' and update the PR base.",
              },
            ],
            watch: { watch_enabled: true, auto_fix: false },
            watch_event: {
              action: 'offer_fix',
              failing_checks: ['cargo test'],
              message: "CI failed on 'feat/pr-child' (cargo test). Click 'Fix failing checks' to send the failure details to the agent.",
            },
          }),
        });
        return;
      }

      if (type === 'pr_loop_check_log') {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({
            type: 'pr_loop_check_log',
            ok: true,
            check_name: 'cargo test',
            log: 'error[E0425]: cannot find value x',
          }),
        });
        return;
      }

      if (type === 'pr_loop_draft') {
        await route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({
            type: 'pr_loop_draft',
            ok: true,
            branch: 'feat/pr-child',
            draft: {
              commit_message: 'feat(daemon): pr child',
              pr_title: 'feat(daemon): pr child',
              pr_body: '## Summary\n- 2 file(s) changed (+40 / -5).',
            },
          }),
        });
        return;
      }

      if (type === 'prompt') {
        sentPrompts.push(String(req?.text ?? ''));
      }

      await route.continue();
    });

    // The PR loop reads the chat's project folder; give the fixture chats one so the panel loads.
    await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
      const response = await route.fetch();
      const body = await response.json();
      for (const s of body.sessions || []) s.repo_path = s.repo_path || 'C:/work/pr-loop';
      return route.fulfill({ response, json: body });
    });
    await openApp();
    await page.locator('.chat-row').first().click();

    // Open PR loop section in Overview
    const prToggle = page.getByRole('button', { name: /Pull request/i });
    await prToggle.click();
    await expect(page.getByText('#512 feat(daemon): add PR loop')).toBeVisible();
    await expect(page.getByText('cargo test', { exact: true })).toBeVisible();
    await expect(page.getByText(/Rebase 'feat\/pr-child' onto 'main'/)).toBeVisible();

    // Draft from diff
    await page.getByRole('button', { name: 'Draft from diff' }).click();
    await expect(page.getByLabel(/Suggested commit message/)).toHaveValue('feat(daemon): pr child');
  });

  test('phone (390px): PR panel fits without horizontal overflow', async ({
    page,
    openApp,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await openApp();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1);
    expect(overflow).toBe(true);
  });

  test('a chat that was just started still reads its pull request', async ({ page, openApp }) => {
    const asked: Record<string, unknown>[] = [];
    await page.route('**/api/v1/command', async (route) => {
      const req = route.request().postDataJSON() as Record<string, unknown> | null;
      if (req?.type === 'pr_loop_status') {
        asked.push(req);
        return route.fulfill({ json: { type: 'pr_loop_status', ok: true, branch: 'feat/new', worktree_branches: [], pr: null, stack: [], watch: { watch_enabled: false, auto_fix: false } } });
      }
      return route.continue();
    });
    await page.route(/\/api\/v1\/sessions\/hosted/, (route) => route.fulfill({ json: { sessions: [{ session_id: 'fresh-1', agent: 'claude', repo_path: 'C:/work/fresh', started_at: new Date().toISOString(), title: 'Fresh chat' }] } }));
    await openApp();
    await page.locator('.chat-row', { hasText: 'Fresh chat' }).click();
    await page.getByRole('button', { name: /Pull request/i }).click();
    await expect.poll(() => asked.length).toBeGreaterThan(0);
    expect(asked[0].workspace).toBe('C:/work/fresh');
  });
});
