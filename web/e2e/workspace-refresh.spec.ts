import path from 'node:path';
import { test, expect } from './fixtures';
import AxeBuilder from '@axe-core/playwright';

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

test('automations explain the starting choices and keep advanced configuration separate', async ({ page, openApp }) => {
  await openApp('#/automations');
  await expect(page.getByRole('heading', { name: 'What would you like to automate?' })).toBeVisible();
  await page.screenshot({ path: path.resolve(__dirname, '../../localdocs/sessions/2026-12-02-automations-overview.png'), fullPage: true, animations: 'disabled' });
  await page.evaluate(() => { document.documentElement.dataset.theme = 'dark'; });
  await page.screenshot({ path: path.resolve(__dirname, '../../localdocs/sessions/2026-12-02-automations-dark.png'), fullPage: true, animations: 'disabled' });
  expect((await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
  await page.getByRole('button', { name: 'Create a recurring task' }).click();
  await expect(page.getByLabel('Schedule name')).toBeVisible();
  await expect(page.getByLabel('Repository path')).toBeVisible();
  await expect(page.getByLabel('Owner instructions')).toBeHidden();
  await page.getByRole('button', { name: 'Limits & recovery', exact: true }).click();
  await expect(page.getByLabel('Spend limit in dollars')).toBeVisible();
  await page.screenshot({ path: path.resolve(__dirname, '../../localdocs/sessions/2026-12-02-automations.png'), fullPage: true, animations: 'disabled' });
});

test('controls share row heights and vertical form widths', async ({ page, openApp }) => {
  await openApp('#/automations');
  await page.getByRole('button', { name: 'Limits & recovery', exact: true }).click();
  const heights = await Promise.all([
    page.getByRole('combobox', { name: 'Agent', exact: true }), page.locator('.money-input'),
    page.getByRole('combobox', { name: 'Then', exact: true }), page.getByRole('button', { name: 'Add rule', exact: true }),
  ].map(async (item) => (await item.boundingBox())!.height));
  expect(Math.max(...heights) - Math.min(...heights)).toBeLessThanOrEqual(1);
  await page.getByRole('button', { name: 'Recurring tasks', exact: true }).click();
  await page.getByRole('button', { name: 'New task', exact: true }).click();
  const widths = await Promise.all([
    page.getByLabel('Task agent'), page.getByLabel('Schedule name'), page.getByLabel('Trigger type'),
    page.getByLabel('Maintenance prompt'), page.getByRole('button', { name: 'Save recurring task', exact: true }),
  ].map(async (item) => (await item.boundingBox())!.width));
  expect(Math.max(...widths) - Math.min(...widths)).toBeLessThanOrEqual(1);
});

test('recurring task approval produces a real run and reports a launch failure honestly', async ({ page, openApp }) => {
  await openApp('#/automations');
  await page.getByRole('button', { name: 'Create a recurring task' }).click();
  await page.getByLabel('Schedule name').fill('Missing project check');
  await page.getByLabel('Repository path').fill('Z:/gnomcode-missing-test-project');
  await page.getByLabel('Maintenance prompt').fill('Run the project checks.');
  await page.getByRole('button', { name: 'Save recurring task', exact: true }).click();
  await page.getByRole('button', { name: 'Run now', exact: true }).click();
  await expect(page.getByText('Needs your approval', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Approve & start', exact: true }).click();
  await expect(page.getByText('The configured project folder is unavailable.', { exact: true })).toBeVisible();
  await expect(page.getByText('Needs attention', { exact: true })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Open agent chat & terminal' })).toHaveCount(0);
});

test('bot setup creates a distinct worker run and decline cancels it before launch', async ({ page, openApp }) => {
  await openApp('#/automations');
  await page.getByRole('button', { name: 'Explore event inbox' }).click();
  await page.getByLabel('Authorized repo or channel').fill('owner/test-project');
  await page.getByLabel('Bot project folder').fill('Z:/gnomcode-missing-test-project');
  await page.getByLabel('Bot task instructions').fill('Investigate the requested task and summarize your checks.');
  await page.getByRole('button', { name: 'Save bot worker', exact: true }).click();
  await expect(page.getByText(/Worker configured/)).toBeVisible();
  await page.getByLabel('New bot task').fill('Review validation in the checkout form.');
  await page.getByRole('button', { name: 'Create task for review' }).click();
  await expect(page.getByText('Needs your approval', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Decline', exact: true }).click();
  await expect(page.getByText('Stopped', { exact: true })).toBeVisible();
});

test('separate workspace shells and a second agent have independent pane identities', async ({ page, openApp }) => {
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    const first = body.sessions?.[0];
    if (first) { first.managed = true; body.sessions.push({ ...first, id: 'codex:worker-fixture', title: 'Review worker', hosted_id: 'worker-fixture', managed: true }); }
    await route.fulfill({ response, json: body });
  });
  let shells = 0;
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'workspace_terminal') return route.fulfill({ json: { type: 'workspace_terminal', terminal_id: `shell-${++shells}` } });
    if (body.type === 'terminal_screen') return route.fulfill({ json: { type: 'terminal_screen', terminal_data: [], cursor: 0, cols: 60, rows: 20 } });
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByText('Add pane', { exact: true }).click();
  await page.getByRole('button', { name: 'New workspace terminal' }).click();
  await page.getByText('Add pane', { exact: true }).click();
  await page.getByRole('button', { name: 'New workspace terminal' }).click();
  const detach = async (pane: string) => {
    const tab = page.locator(`.split-pane-tabs button[data-tab-pane="${pane}"]`);
    await expect(tab).toBeVisible();
    const chat = page.locator('[data-pane="chat"]');
    await tab.dragTo(chat, { targetPosition: { x: 6, y: 60 } });
  };
  await detach('terminal:shell-2');
  await page.getByText('Add pane', { exact: true }).click();
  await page.getByRole('button', { name: 'Main agent terminal' }).click();
  await page.getByText('Add pane', { exact: true }).click();
  await page.getByRole('button', { name: /Review worker.*Codex|Review worker.*codex/ }).click();
  await detach('terminal:worker-fixture');
  if (await page.locator('.split-pane-tabs button[data-tab-pane="terminal"]').count()) await detach('terminal');
  await expect(page.getByRole('region', { name: 'Workspace terminal 1', exact: true })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Workspace terminal 2', exact: true })).toBeVisible();
  // Select the main agent in the remaining group without replacing either shell.
  const mainTab = page.locator('.split-pane-tabs button[data-tab-pane="terminal"]');
  if (await mainTab.count()) await mainTab.click();
  await expect(page.getByRole('region', { name: 'Agent terminal', exact: true })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Agent terminal · Review worker', exact: true })).toBeVisible();
  expect(shells).toBe(2);
  await page.screenshot({ path: path.resolve(__dirname, '../../localdocs/sessions/2026-12-02-workspace-terminals.png'), fullPage: true, animations: 'disabled' });
});

test('branch label opens a searchable picker and same-branch PR creation stays disabled', async ({ page, openApp }) => {
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') return route.fulfill({ json: { type: 'session_changes', diff: '', git_branch: { name: 'main', upstream: 'origin/main', ahead: 0, behind: 0 }, has_origin: true } });
    if (body.type === 'git_branches') return route.fulfill({ json: { type: 'git_branches', branches: ['main', 'feature/checkout', 'origin/review'] } });
    if (body.type === 'git_pr_status') return route.fulfill({ json: { type: 'git_pr_status', pr: { branch: 'main', remote: 'https://example.com/owner/repo', dirty: false, existing_pr: null, checks: [], reviews: [], gh_error: null } } });
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  const toggle = page.getByRole('button', { name: /^(Show|Hide) overview$/ });
  if ((await toggle.getAttribute('aria-pressed')) !== 'true') await toggle.click();
  await page.getByRole('button', { name: 'Switch branch, current main' }).click();
  await page.getByLabel('Find or create a branch').fill('checkout');
  await expect(page.getByRole('button', { name: 'feature/checkout', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'origin/review', exact: true })).toBeHidden();
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Git', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Create pull request...' }).click();
  const dialog = page.getByRole('dialog', { name: 'Pull request & CI review' });
  await dialog.getByLabel('PR title', { exact: true }).fill('Test change');
  await expect(dialog.getByRole('button', { name: 'Create pull request', exact: true })).toBeDisabled();
  await expect(dialog.getByText('Choose a target branch different from the source branch.')).toBeVisible();
});

test('two files remain visible and independently editable', async ({ page, openApp }) => {
  const saves: { path: string; content: string }[] = [];
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') return route.fulfill({ json: { type: 'session_changes', diff: '', git_branch: { name: 'main', upstream: 'origin/main', ahead: 0, behind: 0 }, has_origin: true } });
    if (body.type === 'git_branches') return route.fulfill({ json: { type: 'git_branches', branches: ['main', 'feature'] } });
    if (body.type === 'save_repo_file') { saves.push(body); return route.fulfill({ json: { type: 'save_repo_file_ack', revision: 'two' } }); }
    if (body.type === 'repo_files') return route.fulfill({ json: { type: 'repo_files', entries: [
      { name: 'a.ts', path: 'a.ts', kind: 'file' }, { name: 'b.ts', path: 'b.ts', kind: 'file' },
    ] } });
    if (body.type === 'repo_file') return route.fulfill({ json: { type: 'repo_file', path: body.path, name: body.path, kind: 'code', language: 'typescript', content: `const name = '${body.path}';`, revision: 'one', truncated: false } });
    return route.continue();
  });
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  const toggle = page.getByRole('button', { name: /^(Show|Hide) overview$/ });
  await expect(toggle).toBeVisible();
  if ((await toggle.getAttribute('aria-pressed')) !== 'true') await toggle.click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await overview.getByText('Files', { exact: true }).click();
  await overview.getByRole('button', { name: 'a.ts', exact: true }).click();
  await overview.getByRole('button', { name: 'b.ts', exact: true }).click();
  await expect(page.getByRole('region', { name: 'File a.ts', exact: true })).toBeVisible();
  await expect(page.getByRole('region', { name: 'File b.ts', exact: true })).toBeVisible();
  for (const [name, content] of [['a.ts', 'const first = 1;'], ['b.ts', 'const second = 2;']]) {
    const editor = page.getByRole('region', { name: `File ${name}`, exact: true });
    await editor.getByRole('button', { name: 'Edit', exact: true }).click();
    await editor.getByRole('textbox', { name: `Edit ${name}`, exact: true }).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.type(content);
    await expect(editor.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
  }
  await page.getByRole('button', { name: 'Switch branch, current main' }).click();
  await expect(page.getByText('Save or discard editor drafts before switching branches.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'feature', exact: true })).toBeDisabled();
  await page.keyboard.press('Escape');
  await page.locator('[data-pane="file:a.ts"] .pane-drag-handle').dragTo(page.locator('[data-pane="chat"]'), { targetPosition: { x: 6, y: 60 } });
  for (const name of ['a.ts', 'b.ts']) await page.getByRole('region', { name: `File ${name}`, exact: true }).getByRole('button', { name: 'Save', exact: true }).click();
  expect(saves.map((save) => [save.path, save.content])).toEqual([['a.ts', 'const first = 1;'], ['b.ts', 'const second = 2;']]);
});

test('resizing highlights the existing pane edge rather than a separate line', async ({ page, openApp }) => {
  await openApp();
  await page.locator('.chat-row').first().click();
  const pane = page.locator('[data-pane="chat"]');
  const before = await pane.evaluate((element) => getComputedStyle(element).borderLeftColor);
  const sidebar = page.getByRole('separator', { name: 'Resize sidebar', exact: true });
  expect(await sidebar.evaluate((element) => getComputedStyle(element, '::after').content)).toBe('none');
  await sidebar.hover();
  await expect(pane).not.toHaveCSS('border-left-color', before);
  const bounds = (await sidebar.boundingBox())!;
  await page.mouse.down();
  await page.mouse.move(bounds.x + 30, bounds.y + 80);
  await expect(pane).not.toHaveCSS('border-left-color', before);
  await page.mouse.up();
  await page.mouse.move(0, 0);
  await expect(pane).toHaveCSS('border-left-color', before);
});

test('mobile Insights sticky header matches its containing surface', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp('#/insights');
  for (const theme of ['light', 'dark']) {
    await page.evaluate((theme) => { document.documentElement.dataset.theme = theme; }, theme);
    const colors = await page.locator('.insights-page .page-head').evaluate((header) => [getComputedStyle(header).backgroundColor, getComputedStyle(header.closest('main')!).backgroundColor]);
    expect(colors[0]).toBe(colors[1]);
  }
});

test('overview pane scrolls vertically when content overflows', async ({ page, openApp }) => {
  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.locator('.overview');
  await expect(overview).toBeVisible();
  const overflowY = await overview.evaluate((el) => getComputedStyle(el).overflowY);
  expect(overflowY).toBe('auto');
});
