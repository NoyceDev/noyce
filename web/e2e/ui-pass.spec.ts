import { expect, test } from './fixtures';

// Phase 6 UI pass: per screen and width, nothing overflows sideways and the shared patterns hold.
// Screenshots go to test-results/ui-pass so a person can look at them.
const WIDTHS = [375, 768, 1280] as const;
const SCREENS = [['home', '#/'], ['insights', '#/insights'], ['settings', '#/settings'], ['automations', '#/automations']] as const;

for (const width of WIDTHS) {
  for (const [name, hash] of SCREENS) {
    test(`${name} fits a ${width} px window`, async ({ page, openApp }) => {
      await page.setViewportSize({ width, height: width < 500 ? 812 : 900 });
      await openApp(hash);
      await expect(page.locator('.app')).toBeVisible();
      await expect(page.locator('.sk-wrap')).toHaveCount(0);
      expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: `test-results/ui-pass/${name}-${width}.png` });
    });
  }
}

test('Settings is a full page on desktop, not a small modal', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await openApp('#settings');
  const box = await page.getByRole('dialog').boundingBox();
  expect(box?.width ?? 0).toBeGreaterThan(1200);
  expect(box?.height ?? 0).toBeGreaterThan(780);
});

test('a switch that is on is not the lime call to action, and a disabled primary is neutral', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await openApp('#settings');
  const colors = await page.evaluate(() => {
    const root = getComputedStyle(document.documentElement);
    const probe = document.createElement('button');
    probe.className = 'btn primary';
    probe.disabled = true;
    document.body.append(probe);
    const disabledBg = getComputedStyle(probe).backgroundColor;
    probe.remove();
    return { action: root.getPropertyValue('--action').trim(), toggle: root.getPropertyValue('--toggle-on').trim(), disabledBg };
  });
  expect(colors.action).not.toBe('');
  expect(colors.toggle.toUpperCase()).not.toBe(colors.action.toUpperCase());
  expect(colors.disabledBg).not.toBe('rgb(201, 242, 75)');
});

// Lime & Moss: the light ground is pale paper, not the old cream or a stark white.
test('the light theme is the pale paper ground with near-black moss text', async ({ page, openApp }) => {
  await page.addInitScript(() => localStorage.setItem('noyce-theme', 'light'));
  await openApp('');
  const [canvas, text] = await page.evaluate(() => ['--canvas', '--text'].map((v) => getComputedStyle(document.documentElement).getPropertyValue(v).trim().toUpperCase()));
  expect(canvas).toBe('#F6F6EC');
  expect(text).toBe('#14180A');
});

const noSideScroll = (page: import('@playwright/test').Page) => page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);

type Page = import('@playwright/test').Page;
const PASSED = { name: 'build', state: 'passed', conclusion: 'SUCCESS', duration_secs: 60, details_url: null, run_id: '7' };
const FAILED = { name: 'test', state: 'failed', conclusion: 'FAILURE', duration_secs: 90, details_url: null, run_id: '8' };

/** Mock one open pull request with the given checks and open its tab from the first chat. */
async function openPullRequest(page: Page, openApp: (hash?: string) => Promise<void>, checks: object[]) {
  const yes = { available: true, reason: null };
  const pr = {
    forge: 'github', number: 42, title: 'Add widgets', body: '## Summary\n\nAdds the widget list.\n\n- one\n- two', url: 'https://github.com/acme/widget/pull/42', state: 'OPEN', is_draft: false,
    author: 'octo', head_branch: 'feat/x', base_branch: 'main', mergeable: 'MERGEABLE', review_decision: null,
    checks,
    reviews: [], comments: [], threads: [], notes: [], viewer: 'octo',
    capabilities: { approve: yes, request_changes: yes, comment: yes, ready: yes, draft: yes, merge: yes, close: yes, reopen: yes, failing_logs: yes },
  };
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const s of body.sessions || []) s.managed = true;
    return route.fulfill({ response, json: body });
  });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') return route.fulfill({ json: { type: 'session_changes', diff: '', files: [], git_branch: { name: 'feat/x', upstream: 'origin/feat/x', ahead: 1, behind: 0 }, has_origin: true } });
    if (body.type === 'git_pr_status') return route.fulfill({ json: { type: 'git_pr_status', pr: { forge: 'github', branch: 'feat/x', remote: 'git@github.com:acme/widget.git', dirty: false, approvals: null, gh_error: null, checks: [], reviews: [], existing_pr: { number: 42, url: pr.url, state: 'OPEN', title: pr.title, base_branch: 'main' } } } });
    if (body.type === 'pr_review_view') return route.fulfill({ json: { type: 'pr_review_view', pr } });
    return route.fallback();
  });
  await openApp();
  if ((page.viewportSize()?.width ?? 1280) < 600) await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Home' }).click();
  await page.locator('.chat-row').first().click();
  const git = page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn');
  // A missing Git button is a failure, never a skip: the seeded chat always has a repository.
  await expect(git).toBeVisible({ timeout: 8000 });
  await git.click();
  const remote = page.locator('[data-pane="git"]').getByRole('region', { name: 'Remote and pull request' });
  if (await remote.getByRole('button', { name: /Pull request\.\.\./ }).isVisible().catch(() => false)) await remote.getByRole('button', { name: /Pull request\.\.\./ }).click();
  await remote.getByRole('button', { name: 'Open in tab' }).click();
  await expect(page.locator('[data-pane="pr:42"]').getByText('Adds the widget list.')).toBeVisible();
}

test('Merge is the primary button only while checks are not failing', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await openPullRequest(page, openApp, [PASSED]);
  const merge = page.getByRole('button', { name: 'Merge', exact: true });
  await expect(merge).toBeEnabled();
  await expect(merge).toHaveClass(/\bprimary\b/);
});

test('Merge is an outline button while a check fails, but stays enabled by the merge capability', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await openPullRequest(page, openApp, [PASSED, FAILED]);
  const merge = page.getByRole('button', { name: 'Merge', exact: true });
  await expect(merge).toBeEnabled();
  await expect(merge).toHaveClass(/\boutline\b/);
  await expect(merge).not.toHaveClass(/\bprimary\b/);
});

for (const width of WIDTHS) {
  test(`every integration page fits a ${width} px window`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height: width < 500 ? 812 : 900 });
    await page.route('**/api/v1/jira/config', (route) => route.fulfill({ json: { site_url: '', email: '', has_token: false, project_transitions: {} } }));
    await page.route('**/api/v1/settings/gitlab', (route) => route.request().method() === 'GET' ? route.fulfill({ json: { configured: false, host: 'gitlab.com' } }) : route.fallback());
    await openApp('#settings');
    for (const name of ['GitHub', 'GitLab', 'Jira', 'Linear', 'Slack', 'Discord']) {
      const nav = page.getByRole('dialog').getByRole('button', { name, exact: true }).first();
      await nav.click();
      await expect(page.getByRole('heading', { level: 1, name })).toBeVisible();
      await expect(page.locator('.sk-wrap')).toHaveCount(0);
      expect(await noSideScroll(page), name).toBeLessThanOrEqual(0);
      await page.screenshot({ path: `test-results/ui-pass/integration-${name.toLowerCase()}-${width}.png` });
      // Back to the list on a phone; on wider windows the nav stays beside the page.
      const back = page.getByRole('button', { name: 'Back to settings' });
      if (await back.isVisible()) await back.click();
    }
  });

  test(`the Jira issue list with its preview fits a ${width} px window`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height: width < 500 ? 812 : 900 });
    await page.route(/\/api\/v1\/command$/, (route) => route.request().postDataJSON()?.type === 'jira_issues' ? route.fulfill({ json: { type: 'jira_issues', jql: 'x', issues: [
      { key: 'ENG-42', summary: 'Fix login timeout when the session expires during a long running background sync of many projects', description: 'Retry after 30s when the session expires.', status: 'In Progress', project_key: 'ENG', url: 'https://acme.atlassian.net/browse/ENG-42', issue_type: 'Bug', assignee: 'Ada Lovelace' },
      { key: 'ENG-43', summary: 'Add a settings page', description: '', status: 'Done', project_key: 'ENG', url: 'https://acme.atlassian.net/browse/ENG-43' },
    ] } }) : route.continue());
    await openApp();
    // Tasks is in the left pane on a computer and in the bottom bar on a phone.
    const open = width < 600
      ? page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Tasks' })
      : page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Tasks', exact: true });
    await expect(open).toBeVisible();
    await open.click();
    await page.getByRole('tab', { name: 'Jira' }).click();
    const tasks = page.locator('.tasks-page');
    const preview = tasks.getByRole('complementary', { name: 'Task preview' });
    await expect(tasks.getByText('ENG-43').first()).toBeVisible();
    expect(await noSideScroll(page)).toBeLessThanOrEqual(0);
    expect(await tasks.locator('.op-tasks-scroll').evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: `test-results/ui-pass/jira-${width}.png` });
    // Where the two do not fit side by side the list comes first, and choosing an issue opens it.
    if (!await preview.isVisible()) {
      await tasks.getByRole('button', { name: /Fix login timeout/ }).first().click();
      await expect(preview).toBeVisible();
      expect(await noSideScroll(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: `test-results/ui-pass/jira-issue-${width}.png` });
      await preview.getByRole('button', { name: /Back/ }).click();
      await expect(tasks.getByText('ENG-43').first()).toBeVisible();
    }
    if (width >= 1280) await expect(preview).toBeVisible();
  });

  test(`the pull request tab fits a ${width} px window`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height: width < 500 ? 812 : 900 });
    await openPullRequest(page, openApp, [PASSED, FAILED]);
    await expect(page.getByRole('button', { name: 'Merge', exact: true })).toBeVisible();
    expect(await noSideScroll(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: `test-results/ui-pass/pr-${width}.png` });
  });
}

test('settings search finds a page by a setting inside it', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await openApp('#settings');
  await page.getByRole('searchbox', { name: 'Search settings' }).fill('phone');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('button', { name: 'Notifications', exact: true })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'General', exact: true })).toBeVisible();
});

test('Notifications groups its switches and About links out', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await openApp('#settings');
  await page.getByRole('dialog').getByRole('button', { name: 'Notifications', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Limits and budgets' })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Which chats' })).toBeVisible();
  await page.getByRole('dialog').getByRole('button', { name: 'About', exact: true }).click();
  await expect(page.getByRole('link', { name: /Release notes/ })).toBeVisible();
  await expect(page.getByRole('link', { name: /Source/ })).toBeVisible();
});

for (const width of [375, 768] as const) {
  test(`General settings keep names readable and groups inside their frame at ${width} px`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height: width < 500 ? 812 : 900 });
    await openApp('#settings');
    if (width < 500) await page.getByRole('dialog').getByRole('button', { name: 'General', exact: true }).first().click();
    const names = page.locator('.order li > .grow');
    await expect(names.first()).toBeVisible();
    for (let i = 0; i < await names.count(); i += 1) {
      const li = page.locator('.order li').nth(i);
      const name = await names.nth(i).boundingBox();
      const model = await li.locator('.order-model').boundingBox();
      expect(name?.width ?? 0).toBeGreaterThanOrEqual(100);
      const overlap = name && model && name.x < model.x + model.width && model.x < name.x + name.width && name.y < model.y + model.height && model.y < name.y + name.height;
      expect(overlap).toBeFalsy();
    }
    for (let i = 0; i < await names.count(); i += 1) {
      const li = page.locator('.order li').nth(i);
      const select = await li.locator('.order-model').boundingBox();
      for (const arrow of await li.locator('.icon-btn').all()) {
        const b = await arrow.boundingBox();
        expect(Math.abs((b?.y ?? 0) + (b?.height ?? 0) / 2 - ((select?.y ?? 0) + (select?.height ?? 0) / 2))).toBeLessThan(12);
      }
    }
    if (width >= 768) {
      const short = await page.getByRole('radiogroup', { name: 'Switch to the next agent' }).locator('.segment-btn').all();
      const ys = await Promise.all(short.map(async (b) => (await b.boundingBox())?.y ?? 0));
      expect(Math.max(...ys) - Math.min(...ys)).toBeLessThan(4);
    }
    for (const group of await page.locator('.set-row .segmented').all()) {
      const frame = await group.boundingBox();
      for (const button of await group.locator('.segment-btn').all()) {
        const b = await button.boundingBox();
        expect((b?.y ?? 0) + (b?.height ?? 0)).toBeLessThanOrEqual((frame?.y ?? 0) + (frame?.height ?? 0) + 1);
      }
    }
    expect(await noSideScroll(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: `test-results/ui-pass/settings-general-${width}.png` });
  });
}

test('Bots and Runs use the whole window and line up with the title', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1706, height: 1000 });
  const said = 'The checks pass again.';
  const run = { id: 'r1', source: 'job', source_id: 'j1', event_key: 'e1', name: 'Fix failing checks', repo: '/work/app', agent: 'antigravity', prompt: 'x', session_id: 's1', status: 'completed', created_at: '2026-12-28T09:25:00Z', updated_at: '2026-12-28T09:35:00Z', started_at: '2026-12-28T09:25:00Z', finished_at: '2026-12-28T09:35:00Z', error: null, output: said };
  await page.route(/\/api\/v1\/command$/, (route) => {
    const type = route.request().postDataJSON()?.type;
    if (type === 'automation_runs_list') return route.fulfill({ json: { type, runs: [run] } });
    // Another test may have added a bot to this app.
    if (type === 'bot_connectors_list') return route.fulfill({ json: { type, connectors: [], status: {}, tasks: [] } });
    return route.fallback();
  });
  await openApp('#/automations');
  const box = async (of: ReturnType<typeof page.locator>) => (await of.boundingBox())!;
  const title = await box(page.getByRole('heading', { level: 1, name: 'Automations' }));

  await page.getByRole('tab', { name: 'Bots' }).click();
  const panel = page.getByRole('tabpanel');
  const around = await box(panel);
  await expect(page.getByText('No bots yet')).toBeVisible();
  expect(Math.abs((await box(page.getByRole('heading', { level: 2, name: 'Bots' }))).x - title.x)).toBeLessThanOrEqual(1);
  const empty = await box(panel.locator('.empty-state'));
  expect(Math.abs(empty.x + empty.width / 2 - (around.x + around.width / 2))).toBeLessThanOrEqual(2);

  await page.getByRole('tab', { name: 'Runs' }).click();
  const list = await box(page.getByRole('list', { name: 'Runs' }));
  expect(Math.abs(list.x - title.x)).toBeLessThanOrEqual(1);
  expect(around.x + around.width - (list.x + list.width)).toBeLessThanOrEqual(40);
  await expect(panel.getByText(said)).toHaveCount(1);
});

test.describe('with an agent installed', () => {
  // Home shows the message box only then; CI has no agent CLIs.
  test.use({ claudeInstalled: true });

  test('a picture attached to an unsent message is still there after another page', async ({ page, openApp }) => {
    const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');
    const picture = (name: string) => ({ name, mimeType: 'image/png', buffer: png });
    const go = (to: string) => page.evaluate((hash) => { location.hash = hash; }, to);
    const attached = page.getByRole('list', { name: 'Attached files' });
    const away = async (back: string) => {
      await go('#/automations');
      await expect(page.getByRole('heading', { level: 1, name: 'Automations' })).toBeVisible();
      await go(back);
    };
    await openApp('#/home');
    const add = page.locator('.composer input[type=file]');

    // A new chat: pictures from before and after the visit are both kept, and a removed one stays away.
    await add.setInputFiles([picture('first.png'), picture('second.png')]);
    await page.getByRole('textbox', { name: 'Message' }).fill('Look at these');
    await away('#/home');
    await expect(attached).toContainText('first.png');
    await expect(attached).toContainText('second.png');
    await expect(page.getByRole('textbox', { name: 'Message' })).toHaveValue('Look at these');
    await add.setInputFiles(picture('third.png'));
    await page.getByRole('button', { name: 'Remove first.png' }).click();
    await away('#/home');
    await expect(attached.getByRole('listitem')).toHaveCount(2);
    await expect(attached).not.toContainText('first.png');

    // An open chat does not show the new chat's.
    await page.getByRole('navigation').getByText('[REDACTED]').first().click();
    await expect(page).toHaveURL(/#\/chat\//);
    await expect(attached).toHaveCount(0);
  });
});

test('a scheduled task says when its folder has no copy to work in', async ({ page, openApp, daemon }) => {
  await openApp('#/automations');
  await page.getByRole('button', { name: 'New scheduled task' }).click();
  const form = page.locator('form.auto-form');
  const folder = form.getByLabel('Project folder', { exact: true });
  await expect(form.getByText('Each run works in its own copy of this folder')).toBeVisible();
  await folder.fill(daemon.home);
  await expect(form.getByText('This folder is not a Git project, so each run works right in it.')).toBeVisible();
  await expect(form.getByText('Changes are made in the folder itself, with no copy to check first.')).toBeVisible();
  await expect(form.getByText('your project is safe either way')).toHaveCount(0);
  await folder.fill(process.cwd());
  await expect(form.getByText('Each run works in its own copy of this folder')).toBeVisible();
  await expect(form.getByText('your project is safe either way')).toBeVisible();
});
