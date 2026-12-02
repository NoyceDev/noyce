import { expect, test } from './fixtures';

test('desktop: consolidated toolbar opens dockable Git pane with Branches search focused', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp();

  // Open the first chat from the sidebar
  const firstChat = page.locator('.sb-list .row').first();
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

  // Branches section is on top and its search input is focused
  const branchSearch = gitPane.getByRole('searchbox', { name: 'Find or create a branch' });
  await expect(branchSearch).toBeVisible();
  await expect(branchSearch).toBeFocused();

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
  await expect(branchSearch).toBeFocused();
});

test('phone (390px): Git button opens full-screen Git sheet', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp();

  const firstChat = page.locator('.sb-list .row').first();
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
  expect(box!.height).toBeGreaterThanOrEqual(700);

  await gitPane.getByRole('button', { name: 'Close Git pane' }).click();
  await expect(gitPane).toHaveCount(0);
});

test('stash drop asks first, names the stash, and explains a failure; Remote section is present', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp();
  const firstChat = page.locator('.sb-list .row').first();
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
  await expect(remote.getByRole('button', { name: 'Push' })).toBeVisible();
  await expect(remote.getByRole('button', { name: /Pull request/ })).toBeVisible();
});
