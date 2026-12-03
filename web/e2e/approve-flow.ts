import type { Page } from '@playwright/test';
import { expect } from './fixtures';

type Forge = 'github' | 'gitlab' | 'bitbucket';

const remotes: Record<Forge, string> = {
  github: 'git@github.com:acme/widget.git',
  gitlab: 'git@gitlab.com:group/app.git',
  bitbucket: 'git@bitbucket.org:acme/widget.git',
};

/** Stubs a forge with an open PR, then drives Approve: refusal with recovery, success, remove. */
export async function checkApproveFlow(page: Page, openApp: () => Promise<unknown>, forge: Forge, refusal: string) {
  let approved = false;
  let refuse = true;
  const seen: string[] = [];
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const s of body.sessions || []) s.managed = true;
    return route.fulfill({ response, json: body });
  });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') {
      return route.fulfill({ json: { type: 'session_changes', diff: '', files: [], git_branch: { name: 'feat/x', upstream: 'origin/feat/x', ahead: 1, behind: 0 }, has_origin: true } });
    }
    if (body.type === 'git_pr_status') {
      return route.fulfill({
        json: {
          type: 'git_pr_status',
          pr: {
            forge,
            branch: 'feat/x',
            remote: remotes[forge],
            dirty: false,
            existing_pr: { number: 42, url: 'https://example.com/pr/42', state: 'OPEN', title: 'Add approvals', base_branch: 'main' },
            approvals: { approved, approved_count: approved ? 1 : 0, approvals_required: 0, approved_by: approved ? ['me'] : [], approved_by_me: approved, blocked_reason: null },
            checks: [],
            reviews: [],
            gh_error: null,
          },
        },
      });
    }
    if (body.type === 'git_approve_pr' || body.type === 'git_unapprove_pr') {
      seen.push(body.type);
      if (body.type === 'git_approve_pr' && refuse) return route.fulfill({ json: { type: 'error', message: refusal } });
      approved = body.type === 'git_approve_pr';
      return route.fulfill({ json: { type: 'git_action_ack', ok: true, message: approved ? 'Approved.' : 'Approval removed.' } });
    }
    return route.fallback();
  });

  await openApp();
  if ((page.viewportSize()?.width ?? 1280) < 600) {
    await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
  }
  await page.locator('.chat-row').first().click();
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
  const pane = page.locator('[data-pane="git"]');
  const remote = pane.getByRole('region', { name: 'Remote and pull request' });
  await remote.getByRole('button', { name: /Pull request|Merge request/ }).click();

  const approve = remote.getByRole('button', { name: 'Approve', exact: true });
  await expect(approve).toBeVisible();
  await expect(approve).toHaveCSS('cursor', 'pointer');
  await approve.click();
  await expect(pane.getByRole('alert').filter({ hasText: refusal })).toBeVisible();

  refuse = false;
  await approve.click();
  await expect(remote.getByText('Approved by you')).toBeVisible();
  const undo = remote.getByRole('button', { name: 'Remove approval' });
  if (forge === 'github') {
    await expect(undo).toBeDisabled();
    await expect(remote.getByText(/cannot be removed from Gnomcode/)).toBeVisible();
  } else {
    await undo.click();
    await expect(remote.getByRole('button', { name: 'Approve', exact: true })).toBeVisible();
    expect(seen).toContain('git_unapprove_pr');
  }
}
