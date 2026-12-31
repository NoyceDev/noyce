import { AxeBuilder, expect, test } from './fixtures';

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

for (const [width, height] of [[390, 844], [320, 568]]) test(`on a phone an issue opens on the whole page, and Back is where the list was (${width}px)`, async ({ page, openApp }, info) => {
  await page.setViewportSize({ width, height });
  const long = '## Steps\n\n' + Array.from({ length: 20 }, (_, i) => `Step ${i + 1}: open **Settings** and come back.`).join('\n\n');
  let asked = 0;
  await page.route(/\/api\/v1\/command/, async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown> | null;
    if (body?.type === 'tasks') { asked++; return route.fulfill({ json: { type: 'tasks', provider: body.provider, tasks: Array.from({ length: 15 }, (_, i) => ({ ...task('linear', i + 1), summary: long })), has_more: false } }); }
    if (body?.type === 'task_preview') return route.fulfill({ json: { type: 'task_preview', branch: `task/${String(body.key).toLowerCase()}`, context: 'context' } });
    return route.continue();
  });
  // Two projects, so that one can be chosen for the chat.
  await page.route(/\/api\/v1\/projects/, async (route) => {
    const response = await route.fetch();
    const json = await response.json();
    const all = Array.isArray(json) ? json : json.projects;
    all.push({ ...all[0], id: 'second', canonical_key: 'second', name: 'second-project', repo_root: '/tmp/second-project' });
    return route.fulfill({ response, json });
  });
  await openApp();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Tasks' }).click();
  await page.getByRole('tab', { name: 'Linear' }).click();
  const rows = page.locator('.op-task-row');
  await expect(rows).toHaveCount(15);
  const preview = page.getByRole('complementary', { name: 'Task preview' });
  await expect(preview).toBeHidden();
  const list = page.locator('.op-tasks-scroll');
  expect((await list.boundingBox())!.height, 'the list has the page').toBeGreaterThan(height * 0.4);
  await page.screenshot({ path: info.outputPath('list.png') });

  await rows.nth(9).scrollIntoViewIfNeeded();
  const at = await list.evaluate((el) => el.scrollTop);
  expect(at).toBeGreaterThan(0);
  await rows.nth(9).click();
  await expect(preview.getByRole('heading', { name: /Linear task 10 / })).toBeInViewport();
  await expect(preview.getByText('Step 1:')).toBeInViewport();
  // In reach at once, or after the text where the screen is too short for both.
  const start = preview.getByRole('button', { name: 'Start in worktree' });
  if (height <= 640) await start.scrollIntoViewIfNeeded();
  await expect(start).toBeInViewport({ ratio: 1 });
  await expect(list).toBeHidden();
  expect((await preview.locator('.op-task-detail-scroll').boundingBox())!.height, 'the text has room').toBeGreaterThan(height * 0.3);
  await preview.getByText('Step 20:').scrollIntoViewIfNeeded();
  await expect(preview.getByText('Step 20:')).toBeInViewport();
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
  await page.screenshot({ path: info.outputPath('issue.png') });

  // The project is where the chat starts. It neither reads the list again nor leaves the issue.
  const before = asked;
  await preview.getByRole('combobox', { name: 'Project folder' }).click();
  await page.getByRole('option', { name: 'second-project' }).click();
  await expect(preview.getByRole('combobox', { name: 'Project folder' })).toContainText('second-project');
  await expect(preview.getByRole('heading', { name: /Linear task 10 / })).toBeVisible();
  expect(asked).toBe(before);
  const { violations } = await new AxeBuilder({ page }).include('.tasks-page').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(violations).toEqual([]);

  // The button, and the way back of the phone itself.
  await preview.getByRole('button', { name: 'Back to the list' }).click();
  await expect(preview).toBeHidden();
  await expect(rows.nth(9)).toBeInViewport();
  await expect(rows.nth(9)).toBeFocused();
  expect(Math.abs(await list.evaluate((el) => el.scrollTop) - at)).toBeLessThan(80);
  await rows.nth(9).click();
  await expect(preview).toBeVisible();
  expect(await page.locator('[data-back]').evaluateAll((all) => all.filter((it) => it.checkVisibility()).at(-1)?.getAttribute('aria-label'))).toBe('Back to the list');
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
