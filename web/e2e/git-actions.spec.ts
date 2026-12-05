import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';

// Line staging, discard, pull, force push, conflicts, hook failures and the commit message
// writer, with the desktop's replies served by a route so each state is reachable on demand.
// The git work behind every reply is covered by the daemon's tests on real repositories.

type Handler = (body: Record<string, unknown>) => unknown | undefined;

const FILE = 'src/app.ts';
const changes = (files = [{ path: FILE, state: 'modified', staged: false, unstaged: true, added: 2, removed: 1 }]) => ({
  type: 'session_changes', branch: null, git_branch: { name: 'feature/x', ahead: 1, behind: 0, dirty: files.length > 0 }, has_origin: true, diff: '', files,
});
const diff = {
  path: FILE,
  untracked: false,
  staged: null,
  unstaged: {
    path: FILE, kind: 'modified', revision: 'abc123', whole_file_only: null,
    hunks: [{
      header: '@@ -1,3 +1,4 @@', old_start: 1, old_lines: 3, new_start: 1, new_lines: 4,
      lines: [
        { kind: 'ctx', text: 'one', old: 1, new: 1 },
        { kind: 'del', text: 'two', old: 2, new: null },
        { kind: 'add', text: 'TWO', old: null, new: 2 },
        { kind: 'add', text: 'extra', old: null, new: 3 },
        { kind: 'ctx', text: 'three', old: 3, new: 4 },
      ],
    }],
  },
};

async function openGit(page: Page, openApp: () => Promise<void>, handler: Handler, sent: Record<string, unknown>[] = []) {
  await page.setViewportSize({ width: 1280, height: 900 });
  // Fixture chats were started outside Noyce, which cannot send them work. Agent actions (Resolve
  // with agent, Fix with agent) need a chat Noyce runs, so the sessions list marks them managed.
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const session of body.sessions || []) session.managed = true;
    await route.fulfill({ response, json: body });
  });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    const reply = handler(body);
    if (reply !== undefined) { sent.push(body); return route.fulfill({ json: reply }); }
    if (body.type === 'session_changes') return route.fulfill({ json: changes() });
    if (body.type === 'git_repo_state') return route.fulfill({ json: { type: 'git_repo_state', state: { operation: null, conflicted: [], repo: '/code/app', branch: 'feature/x' } } });
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
  const gitPane = page.locator('[data-pane="git"]');
  await expect(gitPane).toBeVisible();
  return gitPane;
}

test('git: stage single lines sends only the picked lines and the diff revision', async ({ page, openApp }) => {
  const sent: Record<string, unknown>[] = [];
  const gitPane = await openGit(page, openApp, (body) => {
    if (body.type === 'git_file_diff') return { type: 'git_file_diff', diff };
    if (body.type === 'git_apply_selection') return { type: 'git_action_ack', message: 'Staged 1 line of src/app.ts.' };
    return undefined;
  }, sent);
  await gitPane.getByRole('button', { name: `Choose lines of ${FILE}` }).click();
  const lines = gitPane.getByRole('region', { name: `Lines of ${FILE}` });
  await expect(lines.getByText('Not staged')).toBeVisible();
  await lines.getByRole('checkbox', { name: 'Added line 2: TWO' }).check();
  await expect(lines.getByText('1 line selected')).toBeVisible();
  await lines.getByRole('button', { name: 'Stage lines' }).click();
  await expect.poll(() => sent.find((b) => b.type === 'git_apply_selection')).toMatchObject({
    path: FILE, target: 'stage', revision: 'abc123', hunks: [{ index: 0, lines: [2] }],
  });
});

test('git: discarding a hunk or a file asks first and Escape changes nothing', async ({ page, openApp }) => {
  const sent: Record<string, unknown>[] = [];
  const gitPane = await openGit(page, openApp, (body) => {
    if (body.type === 'git_file_diff') return { type: 'git_file_diff', diff };
    if (body.type === 'git_apply_selection' || body.type === 'git_discard_file') return { type: 'git_action_ack', message: 'Discarded.' };
    return undefined;
  }, sent);
  await gitPane.getByRole('button', { name: `Choose lines of ${FILE}` }).click();
  await gitPane.getByRole('button', { name: 'Discard hunk' }).click();
  const confirm = page.getByRole('alertdialog');
  await expect(confirm).toContainText('cannot undo');
  await page.keyboard.press('Escape');
  await expect(confirm).toHaveCount(0);
  expect(sent.some((b) => b.type === 'git_apply_selection')).toBe(false);
  await gitPane.getByRole('button', { name: 'Discard hunk' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Discard hunk' }).click();
  await expect.poll(() => sent.find((b) => b.type === 'git_apply_selection')).toMatchObject({ target: 'discard', hunks: [{ index: 0 }] });

  await gitPane.getByRole('button', { name: `Discard changes to ${FILE}` }).click();
  await expect(page.getByRole('alertdialog')).toContainText('goes back to the last commit');
  await page.getByRole('alertdialog').getByRole('button', { name: 'Discard changes' }).click();
  await expect.poll(() => sent.find((b) => b.type === 'git_discard_file')).toMatchObject({ path: FILE });
});

test('git: Pull lists the commits that came in', async ({ page, openApp }) => {
  const gitPane = await openGit(page, openApp, (body) => {
    if (body.type === 'git_pull') {
      return { type: 'git_pull_result', message: 'Pulled 2 commits from origin/feature/x by rebasing your work on top.', pull: {
        message: 'Pulled 2 commits from origin/feature/x by rebasing your work on top.', mode: 'rebase', upstream: 'origin/feature/x', incoming_count: 2,
        incoming: [{ sha: 'a1b2c3d', subject: 'Fix login copy', author: 'Sam' }, { sha: 'b2c3d4e', subject: 'Add retry', author: 'Ana' }], stat: '3 files changed',
      } };
    }
    return undefined;
  });
  await gitPane.getByRole('button', { name: 'Pull', exact: true }).click();
  const incoming = gitPane.getByRole('list', { name: 'Commits that came in' });
  await expect(incoming).toContainText('Fix login copy');
  await expect(incoming).toContainText('Add retry');
});

test('git: Force push shows what it replaces and sends the checked remote tip', async ({ page, openApp }) => {
  const sent: Record<string, unknown>[] = [];
  const expected = 'e'.repeat(40);
  const gitPane = await openGit(page, openApp, (body) => {
    if (body.type === 'git_force_push_preview') {
      return { type: 'git_force_push_preview', preview: { branch: 'feature/x', upstream: 'origin/feature/x', expected, local: 'f'.repeat(40), replaced_count: 1, replaced: [{ sha: 'c3d4e5f', subject: 'Old attempt', author: 'Sam' }], adding_count: 2 } };
    }
    if (body.type === 'git_force_push') return { type: 'git_action_ack', message: 'Force pushed feature/x.' };
    return undefined;
  }, sent);
  await gitPane.getByRole('button', { name: 'Force push...' }).click();
  const confirm = page.getByRole('alertdialog');
  await expect(confirm).toContainText('Old attempt');
  await expect(confirm).toContainText('overwrites nothing');
  await confirm.getByRole('button', { name: 'Force push' }).click();
  await expect.poll(() => sent.find((b) => b.type === 'git_force_push')).toMatchObject({ expected });
});

test('git: a stopped merge shows its files with Resolve with agent, Continue and Abort', async ({ page, openApp }) => {
  const sent: Record<string, unknown>[] = [];
  const gitPane = await openGit(page, openApp, (body) => {
    if (body.type === 'git_repo_state') return { type: 'git_repo_state', state: { operation: 'merge', conflicted: ['src/app.ts'], repo: '/code/app', branch: 'feature/x' } };
    if (body.type === 'git_continue') return { type: 'error', code: 'markers_left', message: 'src/app.ts still has conflict markers. Remove them, then press Continue.' };
    if (body.type === 'git_abort') return { type: 'git_action_ack', message: 'Aborted the merge.' };
    return undefined;
  }, sent);
  const conflicts = gitPane.getByRole('region', { name: 'Conflicts' });
  await expect(conflicts).toContainText('Merge stopped on 1 conflict');
  await expect(conflicts.getByRole('button', { name: 'Resolve with agent' })).toBeVisible();
  await conflicts.getByRole('button', { name: 'Continue' }).click();
  await expect(conflicts).toContainText('still has conflict markers');
  await conflicts.getByRole('button', { name: 'Abort' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Abort merge' }).click();
  await expect.poll(() => sent.some((b) => b.type === 'git_abort')).toBe(true);
});

test('git: a failing pre-commit hook shows its output and Fix with agent', async ({ page, openApp }) => {
  const gitPane = await openGit(page, openApp, (body) => {
    if (body.type === 'git_commit') return { type: 'error', code: 'hook_failed', hook: 'pre-commit', output: 'lint: src/app.ts:3 unused variable\n', message: 'The pre-commit hook stopped the commit. Nothing was committed.' };
    return undefined;
  });
  await gitPane.getByRole('textbox', { name: 'Commit message' }).fill('feat: retry');
  await gitPane.getByRole('button', { name: 'Commit', exact: true }).click();
  await expect(gitPane.getByLabel('Output of the pre-commit hook')).toContainText('unused variable');
  await expect(gitPane.getByRole('button', { name: 'Fix with agent' })).toBeVisible();
});

test('git: Write message labels a template honestly', async ({ page, openApp }) => {
  const gitPane = await openGit(page, openApp, (body) => {
    if (body.type === 'git_write_commit_message') {
      return { type: 'git_commit_message', message: 'Update src/app.ts', staged: false, written: { source: 'template', agent: null, note: 'Template: Codex could not write it because it is not installed or not on PATH.' } };
    }
    return undefined;
  });
  await gitPane.getByRole('button', { name: 'Write message' }).click();
  await expect(gitPane.getByRole('textbox', { name: 'Commit message' })).toHaveValue('Update src/app.ts');
  await expect(gitPane.locator('.git-written')).toContainText('Template');
  await expect(gitPane.locator('.git-written')).toContainText('Codex could not write it');
});

test('worktrees: a merge into the project that hits conflicts stays open with Continue and Abort', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  const sent: Record<string, unknown>[] = [];
  let stopped = false;
  const conflict = { operation: 'merge', conflicted: ['src/lib.rs'], repo: '/code/app', branch: 'main', target: 'base' };
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    if (body.type === 'session_changes') return route.fulfill({ json: { type: 'session_changes', branch: 'noyce/wt-demo', files: [] } });
    if (body.type === 'worktree_status') return route.fulfill({ json: { type: 'worktree_status', worktree: { exists: true, archived: false, branch: 'noyce/wt-demo', expected_branch: 'noyce/wt-demo' } } });
    if (body.type === 'git_repo_state') {
      return route.fulfill({ json: { type: 'git_repo_state', state: stopped ? conflict : { operation: null, conflicted: [], repo: '/code/app', branch: 'main' } } });
    }
    if (body.type === 'worktree_merge') {
      stopped = true;
      return route.fulfill({ json: { type: 'error', code: 'conflicts', message: 'Merging noyce/wt-demo into main stopped on conflicts in src/lib.rs. The merge is kept so you can resolve it: press Continue when done, or Abort.', conflict } });
    }
    if (body.type === 'git_abort') {
      sent.push(body);
      stopped = false;
      return route.fulfill({ json: { type: 'git_action_ack', message: 'Aborted the merge. main is back where it was.' } });
    }
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await overview.getByRole('button', { name: 'Merge into the project' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Merge', exact: true }).click();
  const conflicts = overview.getByRole('region', { name: 'Conflicts' });
  await expect(conflicts).toContainText('Merge stopped on 1 conflict');
  await expect(conflicts).toContainText('src/lib.rs');
  await expect(conflicts.getByRole('button', { name: 'Continue' })).toBeVisible();
  await conflicts.getByRole('button', { name: 'Abort' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Abort merge' }).click();
  await expect.poll(() => sent[0]).toMatchObject({ type: 'git_abort', target: 'base' });
  await expect(conflicts).toHaveCount(0);
});

for (const [name, width] of [['384px pane', 384], ['390px phone', 390]] as const) {
  test(`git: long branch names and paths truncate without sideways scroll (${name})`, async ({ page, openApp }) => {
    const long = 'packages/storefront/src/features/checkout/components/SavedAddressPickerWithKeyboardNavigation.tsx';
    await page.setViewportSize({ width: name.includes('phone') ? 390 : 1280, height: 844 });
    await page.route('**/api/v1/command', async (route) => {
      const body = route.request().postDataJSON() as Record<string, unknown>;
      if (body.type === 'session_changes') {
        const reply = changes([{ path: long, state: 'modified', staged: false, unstaged: true, added: 2, removed: 1 }]);
        return route.fulfill({ json: { ...reply, git_branch: { ...reply.git_branch, name: 'feature/very-long-branch-name-for-the-checkout-saved-addresses-work' } } });
      }
      return route.continue();
    });
    await openApp();
    if (name.includes('phone')) await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
    await page.locator('.chat-row').first().click();
    await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
    const gitPane = page.locator('[data-pane="git"]');
    await expect(gitPane.getByText(long)).toBeVisible();
    if (!name.includes('phone')) await page.addStyleTag({ content: `[data-pane="git"]{width:${width}px!important;max-width:${width}px!important;flex:none!important}` });
    await expect(gitPane.getByRole('button', { name: `Stage ${long}` })).toBeVisible();
    const overflow = await gitPane.evaluate((root) => {
      const body = root.querySelector('.git-pane-body') ?? root;
      return body.scrollWidth - body.clientWidth;
    });
    expect(overflow).toBeLessThanOrEqual(0);
    await expect(gitPane.locator('.git-file-btn').first()).toHaveAttribute('title', long);
  });
}
