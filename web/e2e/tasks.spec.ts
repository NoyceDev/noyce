import { expect, test } from './fixtures';

// The Tasks page: GitHub, Linear and Jira issues in one place, with the filters going to each
// source and a switch of source never showing the previous source's list.

const task = (provider: 'github' | 'linear', n: number) => ({
  id: `${provider}-${n}`, key: provider === 'github' ? `#${n}` : `ENG-${n}`, provider,
  title: `${provider === 'github' ? 'GitHub' : 'Linear'} task ${n} with a title long enough to need trimming in a narrow list`,
  summary: 'Steps to reproduce: open the app.', state: 'Todo', url: provider === 'github' ? `https://github.com/acme/app/issues/${n}` : `https://linear.app/acme/issue/ENG-${n}`,
  labels: ['bug'], assignee: 'Ada', updated_at: '2026-12-10T10:00:00Z',
});

test('Tasks switches sources cleanly and sends the filters to each one', async ({ page, openApp }) => {
  const asked: Array<Record<string, unknown>> = [];
  await page.route(/\/api\/v1\/command/, async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown> | null;
    if (body?.type === 'tasks') {
      asked.push(body);
      if (body.provider === 'github') return route.fulfill({ json: { type: 'tasks', provider: 'github', tasks: [], error: 'This project folder is not a git repository, so it has no GitHub issues. Pick a project that was cloned from GitHub.' } });
      return route.fulfill({ json: { type: 'tasks', provider: 'linear', tasks: [task('linear', 1), task('linear', 2)], has_more: false } });
    }
    if (body?.type === 'task_preview') return route.fulfill({ json: { type: 'task_preview', provider: body.provider, key: body.key, branch: 'eng-1-fix', context: 'ENG-1 context' } });
    return route.continue();
  });
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Tasks', exact: true }).click();
  await page.getByRole('tab', { name: 'Linear' }).click();
  await expect(page.locator('.op-task-row')).toHaveCount(2);
  await expect(page.getByText('Start in worktree creates branch eng-1-fix.')).toBeVisible();
  const linear = asked.filter((a) => a.provider === 'linear').at(-1)!;
  expect(linear.mine).toBe(true);
  expect(linear.state).toBe('open');

  await page.getByRole('button', { name: 'Assigned to me' }).click();
  await expect.poll(() => asked.filter((a) => a.provider === 'linear').at(-1)?.mine).toBe(false);

  // GitHub fails here: its error shows alone, never under the Linear list.
  await page.getByRole('tab', { name: 'GitHub' }).click();
  await expect(page.getByRole('alert')).toContainText('not a git repository');
  await expect(page.locator('.op-task-row')).toHaveCount(0);
  expect(typeof asked.filter((a) => a.provider === 'github').at(-1)?.repo_path).toBe('string');
});

test('Tasks fits a phone without side scrolling', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route(/\/api\/v1\/command/, async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown> | null;
    if (body?.type === 'tasks') return route.fulfill({ json: { type: 'tasks', provider: body.provider, tasks: [task('linear', 1), task('linear', 2)], has_more: true } });
    return route.continue();
  });
  await openApp();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Tasks' }).click();
  await page.getByRole('tab', { name: 'Linear' }).click();
  await expect(page.locator('.op-task-row')).toHaveCount(2);
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
  const list = await page.locator('.op-tasks-scroll').evaluate((el) => el.scrollWidth - el.clientWidth);
  expect(list).toBeLessThanOrEqual(0);
});

test('a task can start on an SSH machine, with that machine\'s agents', async ({ page, openApp }) => {
  const launched: Array<Record<string, unknown>> = [];
  await page.route(/\/api\/v1\/command/, async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown> | null;
    if (body?.type === 'tasks') return route.fulfill({ json: { type: 'tasks', provider: body.provider, tasks: [task('linear', 7)], has_more: false } });
    if (body?.type === 'task_preview') return route.fulfill({ json: { type: 'task_preview', provider: body.provider, key: body.key, branch: 'eng-7-fix', context: 'ENG-7 context' } });
    if (body?.type === 'ssh_targets') return route.fulfill({ json: {
      type: 'ssh_targets', tunnels: [], sessions: [],
      targets: [{ id: 'vm1', name: 'My VM', host: 'vm.example', user: 'ubuntu', cwd: '~' }],
      checks: { vm1: { reachable: true, checked_at: new Date().toISOString(), agents: [{ id: 'codex', path: '/usr/bin/codex' }], git: true, folder: '/home/ubuntu', folder_exists: true, git_repo: false, tmux: '/usr/bin/tmux' } },
      launch: { vm1: { agents: ['codex'], blocked: null } },
    } });
    if (body?.type === 'ssh_launch') { launched.push(body); return route.fulfill({ json: { type: 'error', code: 'test', message: 'stopped here by the test' } }); }
    return route.continue();
  });
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Tasks', exact: true }).click();
  await page.getByRole('tab', { name: 'Linear' }).click();
  await expect(page.locator('.op-task-row')).toHaveCount(1);
  await page.getByRole('combobox', { name: 'Runs on' }).click();
  await page.getByRole('option', { name: 'My VM' }).click();
  await expect(page.getByRole('combobox', { name: 'Project folder' })).toHaveCount(0);
  await expect(page.getByRole('combobox', { name: 'Agent' })).toContainText('Codex');
  await expect(page.getByText('Starts in /home/ubuntu on My VM')).toBeVisible();
  await page.getByRole('button', { name: 'Start chat' }).click();
  await expect.poll(() => launched.length).toBe(1);
  expect(launched[0]).toMatchObject({ target_id: 'vm1', agent: 'codex', worktree: false });
  expect(String(launched[0].prompt)).toContain('ENG-7');
  await expect(page.getByRole('alert')).toContainText('on My VM');
});
