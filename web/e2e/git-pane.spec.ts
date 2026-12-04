import { expect, test } from './fixtures';
import { checkApproveFlow } from './approve-flow';

test('desktop: consolidated toolbar opens dockable Git pane with Branches collapsed and focused', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp();

  // Open the first chat from the sidebar
  const firstChat = page.locator('.chat-row').first();
  await expect(firstChat).toBeVisible();
  await firstChat.click();

  const toolbar = page.getByRole('region', { name: 'Session Git toolbar' });
  await expect(toolbar).toBeVisible();
  // Sources and +added/-deleted are removed from the toolbar
  await expect(toolbar.getByRole('button', { name: /Sources/i })).toHaveCount(0);

  const gitBtn = toolbar.locator('.st-git-btn');
  await expect(gitBtn).toBeVisible();
  await gitBtn.click();

  const gitPane = page.locator('[data-pane="git"]');
  await expect(gitPane).toBeVisible();

  // Branches is on top, starts collapsed, and its header has focus so Enter opens it
  const branchToggle = gitPane.getByRole('button', { name: /^Branches/ });
  const branchSearch = gitPane.getByRole('searchbox', { name: 'Find or create a branch' });
  await expect(branchToggle).toHaveAttribute('aria-expanded', 'false');
  await expect(branchToggle).toBeFocused();
  await expect(branchSearch).toHaveCount(0);
  await page.keyboard.press('Enter');
  await expect(branchToggle).toHaveAttribute('aria-expanded', 'true');
  await expect(branchSearch).toBeVisible();
  await expect(branchSearch).toBeFocused();
  await branchToggle.click();
  await expect(branchSearch).toHaveCount(0);

  // All four sections are present
  await expect(gitPane.getByRole('region', { name: 'Branches' })).toBeVisible();
  await expect(gitPane.getByRole('region', { name: 'Changes' })).toBeVisible();
  await expect(gitPane.getByRole('region', { name: 'Stashes' })).toBeVisible();
  await expect(gitPane.getByRole('region', { name: 'Recent commits' })).toBeVisible();

  // Close and reopen via keyboard shortcut Ctrl+Shift+G
  await gitPane.getByRole('button', { name: 'Close Git pane' }).click();
  await expect(gitPane).toHaveCount(0);

  await page.keyboard.press('Control+Shift+G');
  await expect(gitPane).toBeVisible();
  await expect(branchToggle).toBeFocused();
});

test('phone (390px): Git button opens full-screen Git sheet', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
  const firstChat = page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first();
  await expect(firstChat).toBeVisible();
  await firstChat.click();

  const toolbar = page.getByRole('region', { name: 'Session Git toolbar' });
  await expect(toolbar).toBeVisible();
  await toolbar.locator('.st-git-btn').click();

  const gitPane = page.locator('[data-pane="git"]');
  await expect(gitPane).toBeVisible();
  const box = await gitPane.boundingBox();
  expect(box).not.toBeNull();
  expect(box!.width).toBeGreaterThanOrEqual(380);
  // Full screen below the header and the account banner: it runs down to the bottom controls.
  const header = (await page.locator('.titlebar').boundingBox())!;
  expect(box!.y).toBeGreaterThanOrEqual(header.y + header.height - 1);
  expect(box!.y + box!.height).toBeGreaterThanOrEqual(844 - 100);
  expect(box!.y + box!.height).toBeLessThanOrEqual(844 + 1);
  expect(box!.height).toBeGreaterThanOrEqual(600);

  await gitPane.getByRole('button', { name: 'Close Git pane' }).click();
  await expect(gitPane).toHaveCount(0);
});

test('stash drop asks first, names the stash, and explains a failure; Remote section is present', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  // The fixture repository has no stashes, so serve one and fail the drop.
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'git_stashes') {
      return route.fulfill({ json: { type: 'git_stashes', stashes: [{ reference: 'stash@{0}', sha: 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678', message: 'wip checkout form', branch: 'main', created_at: new Date(Date.now() - 3_600_000).toISOString(), noyce: false }] } });
    }
    if (body.type === 'git_stash_drop') {
      return route.fulfill({ json: { type: 'error', message: 'Could not drop stash@{0}. Another Git process is running; wait for it to finish, then try again.' } });
    }
    return route.continue();
  });
  await openApp();
  const firstChat = page.locator('.chat-row').first();
  await expect(firstChat).toBeVisible();
  await firstChat.click();
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();

  const gitPane = page.locator('[data-pane="git"]');
  const stashes = gitPane.getByRole('region', { name: 'Stashes' });
  await expect(stashes.getByText('wip checkout form')).toBeVisible();

  await stashes.getByRole('button', { name: 'Drop' }).click();
  const confirm = page.getByRole('alertdialog');
  await expect(confirm).toContainText('wip checkout form');
  await page.keyboard.press('Escape');
  await expect(confirm).toHaveCount(0);
  await expect(stashes.getByText('wip checkout form')).toBeVisible();

  await stashes.getByRole('button', { name: 'Drop' }).click();
  await page.getByRole('button', { name: 'Drop stash' }).click();
  await expect(gitPane.getByRole('alert').first()).toBeVisible();

  const remote = gitPane.getByRole('region', { name: 'Remote and pull request' });
  await expect(remote.getByRole('button', { name: 'Push', exact: true })).toBeVisible();
  await expect(remote.getByRole('button', { name: /Pull request/ })).toBeVisible();
});

test('phone: Push is enabled on a branch with an origin without opening Overview', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') {
      return route.fulfill({ json: { type: 'session_changes', branch: null, git_branch: { name: 'feature/x', ahead: 1, behind: 0 }, has_origin: true, diff: '', files: [] } });
    }
    return route.continue();
  });
  await openApp();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
  const gitPane = page.locator('[data-pane="git"]');
  await expect(gitPane).toBeVisible();
  await expect(gitPane.getByRole('button', { name: 'Push', exact: true })).toBeEnabled();
});

test('phone: Changes load and refresh after a commit without opening Overview', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  let committed = false;
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') {
      const files = committed ? [] : [{ path: 'docs/launch.md', state: 'untracked', staged: false, unstaged: true, added: 3, removed: 0 }];
      return route.fulfill({ json: { type: 'session_changes', branch: null, git_branch: { name: 'feature/x', ahead: 0, behind: 0, dirty: !committed }, has_origin: true, diff: '', files } });
    }
    if (body.type === 'git_commit') {
      committed = true;
      return route.fulfill({ json: { type: 'git_action_ack', message: 'Committed.' } });
    }
    return route.continue();
  });
  await openApp();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
  const gitPane = page.locator('[data-pane="git"]');
  await expect(gitPane.getByText('docs/launch.md')).toBeVisible();
  await expect(gitPane.getByText('Working tree clean.')).toBeHidden();
  await gitPane.getByRole('textbox', { name: 'Commit message' }).fill('docs: launch');
  await gitPane.getByRole('button', { name: 'Commit', exact: true }).click();
  await expect(gitPane.getByText('docs/launch.md')).toBeHidden();
  await expect(gitPane.getByText('Working tree clean.')).toBeVisible();
});

test('github: Approve explains a refusal, then shows Approved by you', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await checkApproveFlow(page, openApp, 'github', 'GitHub did not accept your approval. You opened this pull request. Ask a teammate to approve it.');
});

test('github: Approve is a 44px target on a 390px phone', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await checkApproveFlow(page, openApp, 'github', 'GitHub did not accept your approval. You opened this pull request. Ask a teammate to approve it.');
  const box = await page.getByRole('button', { name: /Approve|Remove approval/ }).first().boundingBox();
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(44);
});
