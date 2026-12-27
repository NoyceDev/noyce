import path from 'node:path';
import type { Page, Route } from '@playwright/test';
import { test, expect } from './fixtures';
// Tests here use the new chat's message box, which shows only with an agent installed (fixtures.ts).
test.use({ claudeInstalled: true });

// New chat from a hosted repository, with the repository commands answered here and everything
// else by the real daemon.
test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

const LABELS = ['Reach the machine', 'Check the agent', 'Check Git, disk space and sign-in', 'Clone or find the repository', 'Fetch the branch', "Create the chat's worktree", 'Start the agent'];
const IDS = ['host', 'agent', 'checks', 'clone', 'fetch', 'worktree', 'launch'];

function prep(phase: string, doneUpTo: number, extra: Record<string, unknown> = {}) {
  return {
    id: 'prep-1',
    phase,
    steps: IDS.map((id, i) => ({
      id,
      label: LABELS[i],
      state: i < doneUpTo ? 'done' : i === doneUpTo ? (phase === 'running' ? 'running' : phase === 'failed' ? 'failed' : phase === 'canceled' ? 'canceled' : 'done') : phase === 'done' ? 'done' : 'pending',
      detail: i < doneUpTo ? 'ok' : '',
      output: i === doneUpTo && phase === 'running' ? 'Receiving objects:  45% (450/1000)' : '',
    })),
    error: null,
    repo: { provider: 'github', display: 'acme/widgets', clone_url: 'https://github.com/acme/widgets.git' },
    machine: 'This computer',
    branch: 'develop',
    clone_path: null,
    worktree_path: null,
    session_id: null,
    attempts: 1,
    ...extra,
  };
}

const REPOS = [
  { provider: 'github', full_name: 'acme/widgets', owner: 'acme', name: 'widgets', clone_url: 'https://github.com/acme/widgets.git', default_branch: 'main', private: true, updated_at: '2026-12-01T00:00:00Z' },
  { provider: 'github', full_name: 'me/notes', owner: 'me', name: 'notes', clone_url: 'https://github.com/me/notes.git', default_branch: 'trunk', private: false, updated_at: '2026-11-01T00:00:00Z' },
];

/** Opens the repository picker from the folder chip (issue #709); returns the menu item used. */
async function openRepos(page: Page) {
  await page.getByRole('button', { name: /^Folder: / }).click();
  const item = page.getByRole('menuitem', { name: 'Start from a repository...' });
  // Measured once the menu has finished opening (it rises in with a short scale).
  await page.locator('.menu.folder-menu-pop').evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  const height = (await item.boundingBox())?.height ?? 0;
  await item.click();
  await expect(page.getByRole('dialog', { name: 'Start from a repository' })).toBeVisible();
  return height;
}

const useRepository = (page: Page) => page.getByRole('dialog', { name: 'Start from a repository' }).getByRole('button', { name: 'Use repository' }).click();

/** Answers the repository commands; returns what was asked. */
async function mockRepos(page: Page, statuses: unknown[]) {
  const asked: Record<string, unknown>[] = [];
  const prompts: unknown[] = [];
  let status = 0;
  let canceled = false;
  await page.route('**/api/v1/command', async (route: Route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    const type = String(body.type || '');
    if (!type.startsWith('repo_')) return route.fallback();
    asked.push(body);
    if (type === 'repo_sources') return route.fulfill({ json: { type, providers: [{ provider: 'github', name: 'GitHub', via: 'connection' }, { provider: 'gitlab', name: 'GitLab', via: 'pasted' }] } });
    if (type === 'repo_list') {
      const query = String(body.query || '').toLowerCase();
      const items = body.provider === 'github' ? REPOS.filter((r) => r.full_name.includes(query)) : [];
      return route.fulfill({ json: { type, provider: body.provider, items, page: 1, has_more: false, owners: ['acme', 'me'] } });
    }
    if (type === 'repo_branches') return route.fulfill({ json: { type, branches: ['main', 'develop'], default_branch: 'main' } });
    if (type === 'repo_prepare') return route.fulfill({ json: { type: 'repo_prep', prep: prep('running', 0) } });
    if (type === 'repo_prep_retry') return route.fulfill({ json: { type: 'repo_prep', prep: prep('running', 3, { attempts: 2 }) } });
    if (type === 'repo_prep_continue') return route.fulfill({ json: { type: 'repo_prep', prep: prep('running', 6) } });
    if (type === 'repo_prep_cancel') canceled = true;
    if (type === 'repo_prep_cancel') return route.fulfill({ json: { type: 'repo_prep', prep: prep('canceled', 3, { error: 'Cancelled. Nothing in your folders was changed; press Retry to start again.' }) } });
    if (type === 'repo_prep_status') {
      if (canceled) return route.fulfill({ json: { type: 'repo_prep', prep: prep('canceled', 3, { error: 'Cancelled. Nothing in your folders was changed; press Retry to start again.' }) } });
      const next = statuses[Math.min(status, statuses.length - 1)];
      status += 1;
      return route.fulfill({ json: { type: 'repo_prep', prep: next } });
    }
    return route.fulfill({ json: { type: 'error', message: 'unexpected' } });
  });
  await page.route('**/api/v1/sessions/codex-1/prompt', (route) => {
    prompts.push(route.request().postDataJSON());
    return route.fulfill({ json: { type: 'prompt_ack', status: 'sent', session_id: 'codex-1' } });
  });
  return { asked, prompts };
}

test('a chat starts from a listed repository and branch, with step progress and Retry', async ({ page, openApp }) => {
  const failed = prep('failed', 3, { error: 'GitHub did not let this sign-in read acme/widgets. Check the repository access on GitHub, or sign in again under Settings, Connections, then press Retry. Nothing on this computer was changed.' });
  const { asked, prompts } = await mockRepos(page, [prep('running', 3), failed, prep('running', 5, { attempts: 2 }), prep('done', 7, { session_id: 'codex-1', attempts: 2 })]);
  await openApp('#/home');

  await openRepos(page);
  const where = page.getByRole('radiogroup', { name: 'Where the repository is' });
  await expect(where.getByRole('radio', { name: 'GitHub' })).toBeChecked();
  await expect(where.getByRole('radio', { name: 'GitLab' })).toBeVisible();
  await expect(where.getByRole('radio', { name: 'Clone URL' })).toBeVisible();
  await expect(where.getByRole('radio', { name: 'Bitbucket' })).toHaveCount(0);

  await expect(page.getByRole('listbox', { name: 'Recent GitHub repositories' }).getByRole('option')).toHaveCount(2);
  const search = page.getByRole('searchbox', { name: 'Search GitHub repositories' });
  await search.fill('widg');
  // The app redraws on window focus and on every chat-list refresh; the typing stays in the search box.
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await page.waitForTimeout(1500);
  await expect(search).toBeFocused();
  const list = page.getByRole('listbox', { name: 'GitHub repositories' });
  await expect(list.getByRole('option')).toHaveCount(1);
  await list.getByRole('option', { name: /acme\/widgets/ }).click();
  await expect(list.getByRole('option', { name: /acme\/widgets/ })).toHaveAttribute('aria-selected', 'true');

  const branch = page.getByRole('combobox', { name: 'Branch' });
  await expect(branch).toContainText('Default branch (main)');
  await branch.click();
  await page.getByRole('option', { name: 'develop' }).click();
  await expect(page.getByText('Edits that were not committed and pushed, on this computer or another, are not included.')).toBeVisible();
  await useRepository(page);
  await expect(page.getByRole('button', { name: 'Repository: acme/widgets (develop) on This computer' })).toBeVisible();

  const box = page.locator('.composer textarea');
  await box.fill('Fix the flaky test');
  await box.press('Enter');

  const progress = page.getByRole('region', { name: 'Preparing the repository' });
  await expect(progress.getByText('Clone or find the repository')).toBeVisible();
  await expect(progress.getByRole('alert')).toContainText('did not let this sign-in read acme/widgets');
  const start = asked.find((a) => a.type === 'repo_prepare');
  expect(start).toMatchObject({ provider: 'github', clone_url: 'https://github.com/acme/widgets.git', full_name: 'acme/widgets', branch: 'develop' });
  expect(typeof start?.agent).toBe('string');
  expect(prompts).toHaveLength(0);

  await progress.getByRole('button', { name: 'Retry' }).click();
  await expect.poll(() => prompts.length).toBe(1);
  expect(prompts[0]).toMatchObject({ text: 'Fix the flaky test' });
  expect(asked.filter((a) => a.type === 'repo_prepare')).toHaveLength(1);
  expect(asked.some((a) => a.type === 'repo_prep_retry' && a.id === 'prep-1')).toBe(true);
});

test('on a phone, a clone URL is checked, prepared and can be cancelled with large targets', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { asked } = await mockRepos(page, [prep('running', 3)]);
  await openApp('#/home');

  expect(await openRepos(page)).toBeGreaterThanOrEqual(44);
  await page.getByRole('radiogroup', { name: 'Where the repository is' }).getByRole('radio', { name: 'Clone URL' }).click();

  const url = page.getByRole('textbox', { name: 'Clone URL' });
  await url.fill('https://me:secret@git.example.org/team/app.git');
  await page.getByRole('button', { name: 'Use address' }).click();
  await expect(page.getByRole('alert')).toContainText('Remove the password or token');
  await url.fill('git@git.example.org:team/app.git');
  const use = page.getByRole('button', { name: 'Use address' });
  expect((await use.boundingBox())?.height ?? 0).toBeGreaterThanOrEqual(44);
  await use.click();
  await expect(page.getByRole('combobox', { name: 'Branch' })).toContainText('Default branch (main)');
  expect(asked.find((a) => a.type === 'repo_branches')).toMatchObject({ clone_url: 'git@git.example.org:team/app.git' });
  await useRepository(page);

  const box = page.locator('.composer textarea');
  await box.fill('Look around');
  await box.press('Enter');
  const progress = page.getByRole('region', { name: 'Preparing the repository' });
  await expect(progress.getByText('Receiving objects')).toBeVisible();
  const cancel = progress.getByRole('button', { name: 'Cancel' });
  expect((await cancel.boundingBox())?.height ?? 0).toBeGreaterThanOrEqual(44);
  await cancel.click();
  await expect(progress.getByRole('alert')).toContainText('Cancelled.');
  await expect(progress.getByRole('button', { name: 'Retry' })).toBeVisible();
  const start = asked.find((a) => a.type === 'repo_prepare');
  expect(start).toMatchObject({ clone_url: 'git@git.example.org:team/app.git' });
  expect(start?.provider).toBeUndefined();
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(390);
});

test('a new project from a repository asks the trust question before the agent starts', async ({ page, openApp }) => {
  const folder = 'D:\\noyce-e2e-missing\\repos\\github.com\\acme\\widgets';
  const waiting = prep('running', 6, { waiting_trust: folder, clone_path: folder });
  const { asked, prompts } = await mockRepos(page, [waiting, waiting, prep('done', 7, { session_id: 'codex-1' })]);
  await openApp('#/home');
  await openRepos(page);
  await page.getByRole('listbox', { name: 'Recent GitHub repositories' }).getByRole('option', { name: /acme\/widgets/ }).click();
  await useRepository(page);
  const box = page.locator('.composer textarea');
  await box.fill('Fix the flaky test');
  await box.press('Enter');

  const dialog = page.getByRole('dialog', { name: /^How should agents work in / });
  await expect(dialog).toBeVisible();
  expect(asked.find((a) => a.type === 'repo_prepare')).toMatchObject({ ask_trust: true });
  expect(asked.some((a) => a.type === 'repo_prep_continue')).toBe(false);
  expect(prompts).toHaveLength(0);
  await dialog.getByRole('radio', { name: /^Trust edits/ }).check();
  await dialog.getByRole('button', { name: 'Start chat' }).click();
  await expect(dialog).toBeHidden();
  await expect.poll(() => asked.some((a) => a.type === 'repo_prep_continue' && a.id === 'prep-1')).toBe(true);
  await expect.poll(() => prompts.length).toBe(1);
  expect(asked.filter((a) => a.type === 'repo_prep_continue')).toHaveLength(1);
});

test('GitHub without the Noyce app offers to choose repositories instead of an error', async ({ page, openApp }) => {
  let installed = false;
  await page.route('**/api/v1/command', async (route: Route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    const type = String(body.type || '');
    if (type === 'repo_sources') return route.fulfill({ json: { type, providers: [{ provider: 'github', name: 'GitHub', via: 'connection' }] } });
    if (type === 'repo_list') {
      if (!installed) return route.fulfill({ json: { type: 'error', message: 'The Noyce app is not on your GitHub account yet. Install it and choose which repositories Noyce may use, or sign in to the GitHub CLI with `gh auth login`.' } });
      return route.fulfill({ json: { type, provider: 'github', items: REPOS, page: 1, has_more: false, owners: ['acme', 'me'] } });
    }
    return route.fallback();
  });
  await openApp('#/home');
  await openRepos(page);
  const setup = page.locator('.repo-setup');
  await expect(setup.getByRole('link', { name: 'Choose repositories on GitHub' })).toHaveAttribute('href', /github\.com\/apps\/noyce-app\/installations\/new/);
  await expect(page.locator('.repo-picker [role="alert"]')).toHaveCount(0);
  await expect(page.getByText('Missing a repository?')).toHaveCount(0);
  installed = true;
  await setup.getByRole('button', { name: 'Refresh' }).click();
  await expect(page.getByRole('listbox', { name: 'Recent GitHub repositories' }).getByRole('option')).toHaveCount(2);
  await expect(setup).toHaveCount(0);
});

test('after GitHub sign-in, Settings asks to pick repositories and notices the install', async ({ page, openApp }) => {
  let installs = 0;
  await page.route('**/api/v1/connections', (route) => route.fulfill({ json: { profile_id: 'default', items: [
    { provider: 'github', name: 'GitHub', sign_in_available: true, connection: { provider: 'github', method: 'oauth', account: { id: '1', login: 'octo' }, connected_at: '2026-12-16T00:00:00Z', status: 'ok' } },
  ] } }));
  await page.route('**/api/v1/connections/github/installations', (route) => route.fulfill({ json: { installations: installs, install_url: 'https://github.com/apps/noyce-app/installations/new' } }));
  await openApp('#settings');
  const settings = page.getByRole('dialog');
  await settings.getByRole('button', { name: 'GitHub', exact: true }).click();
  const pick = settings.getByRole('button', { name: 'Choose repositories' });
  await expect(pick).toBeVisible();
  const popup = page.waitForEvent('popup');
  await pick.click();
  await (await popup).close();
  installs = 1;
  await expect(settings.getByText('Noyce can use the repositories you chose on GitHub.')).toBeVisible({ timeout: 10000 });
  await expect(pick).toHaveCount(0);
});
