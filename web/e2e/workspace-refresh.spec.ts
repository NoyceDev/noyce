import path from 'node:path';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { startDaemon } from './daemon';
import { AxeBuilder, test, expect, setTheme } from './fixtures';
import { expectCloseEndsFirstRow, setWidth } from './pane-head';

for (const pane of ['spotify', 'pr:123']) {
  for (const action of ['detach', 'drag', 'menu']) {
    test(`${pane} ${action} despite closed panes filling the saved grid`, async ({ page, openApp }) => {
      await openApp();
      await page.locator('.chat-row').first().click();
      const showOverview = page.getByRole('button', { name: 'Show overview', exact: true });
      if (await showOverview.isVisible()) await showOverview.click();
      await page.locator('.move-workspace-pane summary').click();
      await page.getByRole('button', { name: 'Move pane', exact: true }).click();
      await expect.poll(() => page.evaluate(() => Object.keys(localStorage).some((key) => key.startsWith('noyce-workspace-resources:')))).toBe(true);
      await page.evaluate((pane) => {
        const resourcesKey = Object.keys(localStorage).find((key) => key.startsWith('noyce-workspace-resources:'))!;
        const layoutKey = Object.keys(localStorage).find((key) => key.startsWith('noyce-workspace-layout:'))!;
        const resources = JSON.parse(localStorage.getItem(resourcesKey)!);
        resources.spotify = pane === 'spotify';
        resources.prs = pane.startsWith('pr:') ? [123] : [];
        localStorage.setItem(resourcesKey, JSON.stringify(resources));
        const layout = JSON.parse(localStorage.getItem(layoutKey)!);
        layout.grid = {
          rowWeights: [1, 1, 1], rowColWeights: [Array(9).fill(1), [1], [1]],
          cells: [
            { row: 0, col: 0, rowSpan: 1, colSpan: 1, tabs: ['chat', 'file', 'diff', 'terminal', pane] },
            ...Array.from({ length: 7 }, (_, i) => ({ row: 0, col: i + 1, rowSpan: 1, colSpan: 1, tabs: [`browser:closed-${i}`] })),
            { row: 0, col: 8, rowSpan: 1, colSpan: 1, tabs: ['overview'] },
          ],
        };
        localStorage.setItem(layoutKey, JSON.stringify(layout));
      }, pane);
      await page.reload();
      const tab = page.locator(`.split-pane-tabs button[data-tab-pane="${pane}"]`);
      await tab.click();
      if (action === 'detach') {
        await page.getByRole('button', { name: 'Open active tab in separate pane', exact: true }).click();
      } else if (action === 'drag') {
        await tab.dragTo(page.locator(`[data-pane="${pane}"]`), { targetPosition: { x: 6, y: 60 } });
      } else {
        await page.locator('.move-workspace-pane summary').click();
        await page.getByRole('combobox', { name: 'Pane', exact: true }).click();
        await page.getByRole('option', { name: pane === 'spotify' ? 'Spotify' : 'PR #123', exact: true }).click();
        await page.getByRole('combobox', { name: 'Target', exact: true }).click();
        await page.getByRole('option', { name: 'Chat', exact: true }).click();
        await page.getByRole('button', { name: 'Move pane', exact: true }).click();
      }
      await expect(tab).toHaveCount(0);
      await expect(page.locator(`[data-pane="${pane}"]`)).toBeVisible();
      await expect(page.locator('[data-pane="chat"]')).toBeVisible();
      await expect(page.locator('[data-pane="overview"]')).toBeVisible();
      const boxes = await Promise.all([pane, 'chat', 'overview'].map((id) => page.locator(`[data-pane="${id}"]`).boundingBox()));
      for (let i = 0; i < boxes.length; i++) {
        const a = boxes[i]!;
        expect(a.width).toBeGreaterThan(0);
        for (const b of boxes.slice(i + 1)) {
          expect(a.x + a.width <= b!.x + 1 || b!.x + b!.width <= a.x + 1 || a.y + a.height <= b!.y + 1 || b!.y + b!.height <= a.y + 1).toBe(true);
        }
      }
      if (action === 'detach') await page.screenshot({ path: test.info().outputPath('three-panes.png') });
    });
  }
}

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

// Axe measures colours as rendered: rows fade in over 200ms, so a slow runner could catch one
// mid-fade. Reduced motion turns animations off app-wide, so checks see the settled colours.
test.use({ reducedMotion: 'reduce' });

test('automations has three tabs, explains scheduled tasks, and the form says what is missing', async ({ page, openApp }) => {
  await openApp('#/automations');
  await expect(page.getByRole('heading', { name: 'Automations' })).toBeVisible();
  await expect(page.getByText('Let agents work without you starting each chat.')).toBeVisible();
  await expect(page.getByRole('tab')).toHaveText(['Scheduled tasks', 'Bots', 'Runs']);
  // The empty state explains scheduled tasks.
  await expect(page.getByText('No scheduled tasks yet')).toBeVisible();
  await expect(page.getByText(/Write a prompt once and an agent runs it on a schedule/)).toBeVisible();
  expect((await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
  await page.getByRole('button', { name: 'New scheduled task' }).click();
  const save = page.getByRole('button', { name: 'Save task', exact: true });
  await expect(save).toBeDisabled();
  await expect(page.getByText('Add a name, a project folder and instructions to save.')).toBeVisible();
  await expect(page.locator('.auto-trust')).toContainText(/Runs with this project’s trust/);
  await expect(page.getByRole('switch', { name: 'Ask me before each run' })).not.toBeChecked();
  await expect(page.getByText(/^Next run:/)).toBeVisible();
  // Browse is a real button beside the folder box, not a link below it.
  const folder = await page.getByLabel('Project folder').boundingBox();
  const browse = await page.getByRole('button', { name: 'Browse', exact: true }).boundingBox();
  expect(Math.abs(folder!.y - browse!.y)).toBeLessThanOrEqual(4);
  expect((await new AxeBuilder({ page }).include('.auto-form').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
  await page.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(page.getByRole('button', { name: 'New scheduled task' })).toBeVisible();
});

test('the gap between runs is checked before saving', async ({ page, openApp }) => {
  await openApp('#/automations');
  await page.getByRole('button', { name: 'New scheduled task' }).click();
  await page.getByRole('combobox', { name: 'When it runs' }).click();
  await page.getByRole('option', { name: 'Every', exact: true }).click();
  await page.getByLabel('How many', { exact: true }).fill('2');
  await page.getByRole('combobox', { name: 'Minutes or hours' }).click();
  await page.getByRole('option', { name: 'minutes' }).click();
  await page.getByLabel('How many', { exact: true }).blur();
  await expect(page.getByText('Use 5 minutes or more.')).toBeVisible();
  await page.getByLabel('How many', { exact: true }).fill('15');
  await expect(page.getByText('Use 5 minutes or more.')).toHaveCount(0);
});

test('pull request choices need GitHub and say how to fix it', async ({ page, openApp }) => {
  await page.route('**/api/v1/bots/setup*', (route) => route.fulfill({ json: { github: { gh_signed_in: false, token_saved: false } } }));
  await openApp('#/automations');
  await page.getByRole('button', { name: 'New scheduled task' }).click();
  await page.getByRole('combobox', { name: 'When it runs' }).click();
  await page.getByRole('option', { name: 'When a pull request opens' }).click();
  await expect(page.getByText('Sign in to GitHub first (see Bots), or choose a time instead.')).toBeVisible();
});

test('Run now starts at once without approval and a missing folder fails with the fix', async ({ page, openApp }) => {
  await openApp('#/automations');
  await page.getByRole('button', { name: 'New scheduled task' }).click();
  await page.getByLabel('Task name').fill('Missing project check');
  await page.getByLabel('Project folder').fill('Z:/noyce-missing-test-project');
  await page.getByLabel('What should the agent do?').fill('Run the project checks.');
  await page.getByRole('button', { name: 'Save task', exact: true }).click();
  // The "Saved ..." notice names the task too, so match the task's own row in the list.
  await expect(page.getByRole('list', { name: 'Scheduled tasks' }).getByText('Missing project check', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Run now', exact: true }).click();
  await page.getByRole('tab', { name: /Runs/ }).click();
  await expect(page.getByText('Failed', { exact: true })).toBeVisible();
  await expect(page.getByText(/does not exist on this computer\. Edit the task and choose an existing folder\./)).toBeVisible();
  await expect(page.getByText('Approve and start')).toHaveCount(0);
  await expect(page.getByRole('link', { name: 'Open chat' })).toHaveCount(0);
});

test('bot setup creates a distinct worker run and decline cancels it before launch', async ({ page, openApp, daemon }) => {
  await openApp('#/automations');
  await page.getByRole('tab', { name: 'Bots' }).click();
  await page.getByRole('button', { name: 'Add a bot' }).first().click();
  const form = page.getByRole('form', { name: 'Add a bot' });
  await form.getByLabel('Name', { exact: true }).fill('Checkout helper');
  await form.getByLabel('Word that picks it').fill('checkout');
  await form.getByRole('radio', { name: 'GitHub' }).check();
  await form.getByLabel('Repositories').fill('owner/test-project');
  await form.getByLabel('Project folder').fill('Z:/noyce-missing-test-project');
  await form.getByLabel('GitHub usernames').fill('octocat');
  await form.getByLabel('Instructions').fill('Investigate the requested task and summarize your checks.');
  await form.getByRole('switch', { name: 'Ask me first' }).check();
  await form.getByRole('button', { name: 'Save and turn on' }).click();
  await expect(page.getByRole('article', { name: 'Checkout helper' })).toBeVisible();
  // Requests normally arrive from GitHub; the daemon's own task command stands in for one.
  const created = await page.request.post(`${daemon.base}/api/v1/command`, {
    headers: { Authorization: `Bearer ${daemon.token}` },
    data: { type: 'bot_task_create', connector: 'github', target: 'owner/test-project', event_id: 'owner-request-1', text: 'Review validation in the checkout form.' },
  });
  expect((await created.json()).type).toBe('bot_event_staged');
  await page.getByRole('tab', { name: /Runs/ }).click();
  // Other runs from earlier tests share this desktop, so stay inside this bot's own row.
  const run = page.getByRole('list', { name: 'Runs' }).getByRole('listitem').filter({ hasText: 'Checkout helper' });
  await expect(run.getByText('Needs you', { exact: true })).toBeVisible();
  await expect(run).toContainText('Someone asked for this. Approve it to start, or decline.');
  await run.getByRole('button', { name: 'Decline', exact: true }).click();
  await expect(run.getByText('Stopped', { exact: true })).toBeVisible();
  await expect(run.getByRole('button', { name: 'Approve and start' })).toHaveCount(0);
});

test('separate workspace shells and a second agent have independent pane identities', async ({ page, openApp }) => {
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    const first = body.sessions?.[0];
    if (first) { first.managed = true; body.sessions.push({ ...first, agent: 'codex', id: 'codex:worker-fixture', title: 'Review worker', hosted_id: 'worker-fixture', managed: true, live: { state: 'working' } }); }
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
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  await page.getByRole('button', { name: 'New workspace terminal' }).click();
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  await page.getByRole('button', { name: 'New workspace terminal' }).click();
  const detach = async (pane: string) => {
    const tab = page.locator(`.split-pane-tabs button[data-tab-pane="${pane}"]`);
    await expect(tab).toBeVisible();
    // Detach at this group's own edge, as a person pulling a tab out does.
    const body = page.locator(`[data-pane="${pane}"]`);
    await tab.click();
    await tab.dragTo(body, { targetPosition: { x: 6, y: 60 } });
  };
  await detach('terminal:shell-2');
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  await page.getByRole('button', { name: 'Main agent terminal' }).click();
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  // The worker is also offered as a chat pane; this attaches its terminal.
  await page.getByRole('group', { name: "Attach another running agent's terminal" }).getByRole('button', { name: /Review worker.*codex/i }).click();
  await page.getByRole('button', { name: 'Open active tab in separate pane', exact: true }).click();
  if (await page.locator('.split-pane-tabs button[data-tab-pane="terminal"]').count()) await detach('terminal');
  await expect(page.getByRole('region', { name: 'Workspace terminal 1', exact: true })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Workspace terminal 2', exact: true })).toBeVisible();
  // Select the main agent in the remaining group without replacing either shell.
  const mainTab = page.locator('.split-pane-tabs button[data-tab-pane="terminal"]');
  if (await mainTab.count()) await mainTab.click();
  await expect(page.getByRole('region', { name: 'Agent terminal', exact: true })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Agent terminal · Review worker', exact: true })).toBeVisible();
  // Opening an already detached resource must focus it, never regroup it.
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  await page.getByRole('button', { name: 'Main agent terminal' }).click();
  await expect(page.getByRole('region', { name: 'Workspace terminal 1', exact: true })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Workspace terminal 2', exact: true })).toBeVisible();
  await expect(page.locator('.split-pane-tabs button[data-tab-pane="terminal"]')).toHaveCount(0);
  expect(shells).toBe(2);
  await page.screenshot({ path: path.resolve(__dirname, '../../localdocs/sessions/2026-12-02-workspace-terminals.png'), fullPage: true, animations: 'disabled' });
});

test('workspace shells group as tabs, End shell stops one after asking, and Overview shows them as open', async ({ page, openApp }) => {
  let shells = 0;
  const ended: string[] = [];
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'workspace_terminal') return route.fulfill({ json: { type: 'workspace_terminal', terminal_id: `shell-${++shells}` } });
    if (body.type === 'terminal_screen') return route.fulfill({ json: { type: 'terminal_screen', terminal_data: [], cursor: 0, cols: 60, rows: 20 } });
    if (body.type === 'close_workspace_terminal') { ended.push(body.terminal_id); return route.fulfill({ json: { type: 'close_workspace_terminal_ack' } }); }
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  const show = page.getByRole('button', { name: 'Show overview' });
  if (await show.isVisible()) await show.click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await expect(overview.getByRole('button', { name: 'Workspace terminal' })).toHaveAttribute('aria-pressed', 'false');
  for (let i = 0; i < 2; i++) {
    await page.getByRole('button', { name: 'Add pane', exact: true }).click();
    await page.getByRole('button', { name: 'New workspace terminal' }).click();
  }
  await expect(overview.getByRole('button', { name: 'Workspace terminal' })).toHaveAttribute('aria-pressed', 'true');
  // The two shells share one group: switch with its tabs.
  const tabs = page.locator('.split-pane-tabs');
  await tabs.getByRole('button', { name: 'Workspace terminal 1', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Workspace terminal 1', exact: true })).toBeVisible();
  // End shell asks, then stops only that shell.
  const first = page.getByRole('region', { name: 'Workspace terminal 1', exact: true });
  await first.getByRole('button', { name: 'End shell' }).click();
  await page.getByRole('alertdialog', { name: 'End Workspace terminal 1?' }).getByRole('button', { name: 'End shell' }).click();
  // Shells are numbered by position, so the one left is now "Workspace terminal 1": check which
  // shell is gone by its identity, not by its number.
  await expect(page.locator('[data-pane="terminal:shell-1"]')).toHaveCount(0);
  await expect(page.locator('[data-pane="terminal:shell-2"]')).toHaveCount(1);
  await expect(page.getByRole('region', { name: /^Workspace terminal \d+$/ })).toHaveCount(1);
  expect(ended).toEqual(['shell-1']);
  // Closing a tab only hides the shell: nothing is sent to end it.
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  await page.getByRole('button', { name: 'Main agent terminal' }).click();
  const closeTab = tabs.getByRole('button', { name: /^Close Workspace terminal/ });
  if (await closeTab.count()) await closeTab.first().click();
  expect(ended).toEqual(['shell-1']);
});

// Issue 1065: the header was one row at any width. In a narrow pane the name was gone, and then the last
// buttons, Close first, were past the pane's edge.
test('a narrow terminal pane keeps its name and Close on the first row of its header, and End shell under them', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'workspace_terminal') return route.fulfill({ json: { type: 'workspace_terminal', terminal_id: 'shell-1' } });
    if (body.type === 'terminal_screen') return route.fulfill({ json: { type: 'terminal_screen', terminal_data: [], cursor: 0, cols: 60, rows: 20 } });
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  await page.getByRole('button', { name: 'New workspace terminal' }).click();
  const pane = page.locator('[data-pane="terminal:shell-1"]');
  const shell = pane.getByRole('region', { name: /^Workspace terminal/ });
  const head = shell.locator(':scope > .diff-head');
  await expect(head.getByRole('button', { name: 'End shell' })).toBeVisible();
  await expect(head.getByRole('button', { name: 'New terminal' })).toBeVisible();

  const opened = await expectCloseEndsFirstRow(head, 'as opened');
  if (opened.width >= 600) expect(opened.wrapped, 'nothing wraps in a wide pane').toEqual([]);
  for (const width of [600, 480, 400, 360, 340, 320, 300]) {
    await setWidth(pane, width);
    const row = await expectCloseEndsFirstRow(head, `${width} px`);
    if (width >= 600) expect(row.wrapped, `${width} px: nothing wraps in a wide pane`).toEqual([]);
  }
  // In the narrowest pane End shell is under the name, not past the edge: it can be pressed, and so can Close.
  await head.getByRole('button', { name: 'Hide terminal' }).click({ trial: true });
  await head.getByRole('button', { name: 'End shell' }).click();
  await expect(page.getByRole('alertdialog', { name: /^End Workspace terminal/ })).toBeVisible();
});

test('new terminal menu lists installed shells, starts the chosen one and saves the project default', async ({ page, openApp }) => {
  const started: (string | undefined)[] = [];
  const saved: string[] = [];
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'workspace_terminal') { started.push(body.shell); return route.fulfill({ json: { type: 'workspace_terminal', terminal_id: `pick-${started.length}` } }); }
    if (body.type === 'terminal_screen') return route.fulfill({ json: { type: 'terminal_screen', terminal_data: [], cursor: 0, cols: 60, rows: 20 } });
    if (body.type === 'terminal_shells') return route.fulfill({ json: { type: 'terminal_shells', shells: [{ id: 'pwsh', label: 'PowerShell' }, { id: 'cmd', label: 'Command Prompt' }, { id: 'wsl:Ubuntu', label: 'Ubuntu (WSL)' }], default: 'pwsh', chosen: false } });
    if (body.type === 'terminal_shell_default') { saved.push(body.shell); return route.fulfill({ json: { type: 'terminal_shell_default', shell: body.shell } }); }
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  await page.getByRole('button', { name: 'New workspace terminal' }).click();
  const pane = page.locator('[data-pane="terminal:pick-1"]');
  await pane.getByRole('button', { name: 'New terminal' }).click();
  const menu = page.getByRole('menu', { name: 'New terminal' });
  await expect(menu.getByRole('menuitem')).toHaveText(['PowerShellDefault', 'Command Prompt', 'Ubuntu (WSL)']);
  await menu.getByRole('combobox', { name: 'Default for this project' }).click();
  await page.getByRole('option', { name: 'Ubuntu (WSL)' }).click();
  await expect(menu.getByRole('status')).toContainText('open ones keep running');
  expect(saved).toEqual(['wsl:Ubuntu']);
  await menu.getByRole('menuitem', { name: 'Command Prompt' }).click();
  await expect(page.locator('[data-pane="terminal:pick-2"]')).toHaveCount(1);
  expect(started).toEqual([undefined, 'cmd']);
});

test('terminal follows the newest output, and stays where someone scrolled up to read', async ({ page, openApp }) => {
  await page.route('**/vendor/xterm.js', async (route) => route.fulfill({ contentType: 'text/javascript', body: (await readFile(path.resolve(__dirname, '../public/vendor/xterm.js'), 'utf8')) + '\n;window.__testTerminals=[];const OriginalTerminal=window.Terminal;window.Terminal=class extends OriginalTerminal{constructor(...args){super(...args);window.__testTerminals.push(this)}};' }));
  let output = Array.from({ length: 100 }, (_, i) => `line ${i}\r\n`).join('');
  let cursor = 0;
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'workspace_terminal') return route.fulfill({ json: { type: 'workspace_terminal', terminal_id: 'scroll-shell' } });
    if (body.type === 'terminal_screen') {
      const data = new TextEncoder().encode(output);
      output = '';
      cursor += data.length;
      return route.fulfill({ json: { type: 'terminal_screen', terminal_data: Array.from(data), cursor, cols: 80, rows: 10 } });
    }
    if (body.type === 'terminal_input') return route.fulfill({ json: { type: 'terminal_input_ack' } });
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  await page.getByRole('button', { name: 'New workspace terminal' }).click();
  const pane = page.locator('[data-pane="terminal:scroll-shell"]');
  await expect(pane.locator('.xterm')).toBeVisible();
  const buffer = () => page.evaluate(() => { const b = (window as unknown as { __testTerminals: { buffer: { active: { baseY: number; viewportY: number } } }[] }).__testTerminals[0].buffer.active; return { baseY: b.baseY, viewportY: b.viewportY }; });
  await expect.poll(async () => (await buffer()).baseY).toBeGreaterThan(80);
  const scrollUp = () => page.evaluate(() => (window as unknown as { __testTerminals: { scrollToTop(): void }[] }).__testTerminals[0].scrollToTop());
  const expectBottom = () => expect.poll(async () => { const b = await buffer(); return b.baseY - b.viewportY; }).toBe(0);
  output = 'new response\r\n';
  await expect.poll(async () => (await buffer()).baseY).toBeGreaterThan(91);
  await expectBottom();
  // With the wheel, as a person does it. New output, and moving the pane, leave the view alone.
  await pane.locator('.xterm').hover();
  for (let turn = 0; turn < 5; turn += 1) await page.mouse.wheel(0, -400);
  await expect.poll(async () => { const b = await buffer(); return b.baseY - b.viewportY; }).toBeGreaterThan(5);
  await page.waitForTimeout(300);
  const at = (await buffer()).viewportY;
  const end = (await buffer()).baseY;
  output = 'more\r\nand more\r\n';
  await expect.poll(async () => (await buffer()).baseY).toBe(end + 2);
  expect((await buffer()).viewportY).toBe(at);
  for (let turn = 0; turn < 12; turn += 1) await page.mouse.wheel(0, 400);
  await expectBottom();
  output = 'followed again\r\n';
  await expect.poll(async () => (await buffer()).baseY).toBe(end + 3);
  await expectBottom();
  await scrollUp();
  await pane.locator('.xterm-helper-textarea').focus();
  await page.keyboard.type('x');
  await expectBottom();
  await pane.locator('.pane-drag-handle').dragTo(page.locator('[data-pane="chat"]'), { targetPosition: { x: 6, y: 60 } });
  await expectBottom();
  await scrollUp();
  await pane.locator('.pane-drag-handle').hover();
  await page.setViewportSize({ width: 1300, height: 860 });
  await page.waitForTimeout(500);
  expect((await buffer()).viewportY).toBeLessThan(end);
});

test('queued prompts use the delivery queue and cancellation leaves no duplicate bubble', async ({ page, openApp }) => {
  await page.clock.install();
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const session of body.sessions || []) { session.managed = true; session.state = 'running'; }
    await route.fulfill({ response, json: body });
  });
  let queued = false;
  let sends = 0;
  let cancelled = '';
  let legacyCalls = 0;
  await page.route('**/api/v1/sessions/*/prompt', (route) => {
    sends++; queued = true;
    return route.fulfill({ json: { ok: true, status: 'queued', id: 'delivery-id' } });
  });
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type.startsWith('chat_queue_')) legacyCalls++;
    if (body.type === 'setup') return route.fulfill({ json: { type: 'setup', blocker: null, busy: true } });
    if (body.type === 'schedules') return route.fulfill({ json: { type: 'schedules', messages: queued ? [{ id: 'delivery-id', text: 'queued follow-up', status: 'pending', due_at: 0 }] : [] } });
    if (body.type === 'cancel_schedule') { cancelled = body.id; queued = false; return route.fulfill({ json: { type: 'cancel_schedule_ack' } }); }
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  // The chat may still be loading and can clear an early draft, so type until the draft holds.
  const message = page.getByRole('textbox', { name: 'Message', exact: true });
  const send = page.getByRole('button', { name: /^(Send|Queue message)$/ });
  await expect(async () => {
    await message.fill('queued follow-up');
    await expect(message).toHaveValue('queued follow-up', { timeout: 1000 });
    await expect(send).toBeEnabled({ timeout: 1000 });
  }).toPass({ timeout: 15_000 });
  await send.click();
  const item = page.getByRole('group', { name: 'Queued messages' }).locator('.queued');
  await expect(item).toContainText('queued follow-up');
  await page.clock.fastForward(6000);
  await expect(item).toContainText('queued follow-up');
  await item.hover();
  await item.getByRole('button', { name: 'Remove message: queued follow-up', exact: true }).click();
  await expect(item).toHaveCount(0);
  await expect(page.getByRole('region', { name: 'Conversation' })).not.toContainText('queued follow-up');
  expect(cancelled).toBe('delivery-id');
  expect(sends).toBe(1);
  expect(legacyCalls).toBe(0);
});

test('real workspace shells detach from their own group and keep separate processes after reload', async ({ page }) => {
  const daemon = await startDaemon({ seedWith: async (home) => {
    const project = path.join(home, 'workspace');
    const logs = path.join(home, 'claude', 'projects', '-terminal-test');
    await mkdir(project, { recursive: true });
    await mkdir(logs, { recursive: true });
    const sample = await readFile(path.resolve(__dirname, '../../fixtures/claude-code/v2.1/session_sample.jsonl'), 'utf8');
    // A terminal chat, so the new chat screen offers it under Continue (an IDE chat is not offered).
    await writeFile(path.join(logs, '11111111-1111-4111-8111-111111111111.jsonl'), sample.replaceAll('"/workspace/sample-project"', JSON.stringify(project)).replaceAll('"entrypoint":"claude-vscode"', '"entrypoint":"cli"'));
  } });
  const shells: string[] = [];
  const command = async (body: Record<string, unknown>) => {
    const response = await page.request.post(`${daemon.base}/api/v1/command`, { headers: { Authorization: `Bearer ${daemon.token}` }, data: body });
    return response.json();
  };
  let chatId = '';
  try {
    page.on('response', async (response) => {
      if (response.url().endsWith('/api/v1/command') && response.request().postDataJSON()?.type === 'workspace_terminal') {
        const reply = await response.json();
        if (reply.terminal_id && !shells.includes(reply.terminal_id)) shells.push(reply.terminal_id);
        if (reply.session_id) chatId = reply.session_id;
      }
    });
    await page.goto(daemon.consoleUrl);
    await page.getByRole('button', { name: /^Continue "/ }).click();
    await page.getByRole('button', { name: 'Add pane', exact: true }).click();
    await page.getByRole('button', { name: 'New workspace terminal' }).click();
    const first = page.getByRole('region', { name: 'Workspace terminal 1', exact: true });
    await expect(first.locator('.xterm')).toBeVisible();
    await first.getByRole('button', { name: 'New terminal', exact: true }).click();
    // The menu lists the shells installed here; the default is marked and starts like any other.
    await first.getByRole('menu', { name: 'New terminal' }).getByRole('menuitem').filter({ hasText: 'Default' }).click();
    await expect.poll(() => shells.length).toBe(2);
    expect(shells[0]).not.toBe(shells[1]);
    const secondPane = `terminal:${shells[1]}`;
    await page.locator(`[data-tab-pane="${secondPane}"]`).last().dragTo(page.locator(`[data-pane="${secondPane}"]`), { targetPosition: { x: 6, y: 60 } });
    await expect(first.locator('.xterm')).toBeVisible();
    await expect(page.getByRole('region', { name: 'Workspace terminal 2', exact: true }).locator('.xterm')).toBeVisible();
    const sessions = await page.request.get(`${daemon.base}/api/v1/sessions`, { headers: { Authorization: `Bearer ${daemon.token}` } });
    chatId = (await sessions.json()).sessions[0].id;
    // A shell still starting under load can drop early input, so resend the echo until it shows.
    for (let i = 0; i < shells.length; i++) {
      await expect(async () => {
        expect((await command({ type: 'terminal_input', session_id: shells[i], text: `echo pane_marker_${i}\r`, request_id: `pane-test-${i}-${Date.now()}` })).type).toBe('terminal_input_ack');
        await expect.poll(async () => {
          const reply = await command({ type: 'terminal_screen', session_id: shells[i] });
          return Buffer.from(reply.terminal_data ?? []).toString();
        }, { timeout: 5000 }).toContain(`pane_marker_${i}`);
      }).toPass({ timeout: 30_000 });
    }
    await page.reload();
    await expect(first.locator('.xterm')).toBeVisible();
    await expect(page.getByRole('region', { name: 'Workspace terminal 2', exact: true }).locator('.xterm')).toBeVisible();
    expect((await command({ type: 'workspace_terminals', session_id: chatId })).terminals).toEqual(expect.arrayContaining(shells));
    expect(shells).toHaveLength(2);
    await page.screenshot({ path: path.resolve(__dirname, '../../localdocs/sessions/2026-12-02-real-terminal-panes.png'), animations: 'disabled' });
  } finally {
    for (const terminal of shells) await command({ type: 'close_workspace_terminal', session_id: chatId, terminal_id: terminal }).catch(() => undefined);
    await daemon.stop();
  }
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
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
  const picker = page.locator('[data-pane="git"]');
  await expect(picker).toBeVisible();
  // Branches start folded; its header opens the search and puts the cursor in it.
  await expect(picker.getByRole('button', { name: /^Branches/ })).toHaveAttribute('aria-expanded', 'false');
  await picker.getByRole('button', { name: /^Branches/ }).click();
  await picker.getByLabel('Find or create a branch').fill('checkout');
  await expect(picker.getByRole('button', { name: 'feature/checkout', exact: true })).toBeVisible();
  await expect(picker.getByRole('button', { name: 'origin/review', exact: true })).toBeHidden();
  await picker.getByLabel('Find or create a branch').fill('');
  await picker.getByRole('button', { name: /Pull request\.\.\./ }).click();
  const dialog = picker.getByRole('region', { name: 'Remote and pull request' });
  await dialog.getByLabel('PR title', { exact: true }).fill('Test change');
  await expect(dialog.getByRole('button', { name: 'Create pull request', exact: true })).toBeDisabled();
  await expect(dialog.getByText('Choose a target branch different from the source branch.')).toBeVisible();
  const fields = await dialog.locator('form input, form textarea').evaluateAll((elements) => elements.map((el) => { const style = getComputedStyle(el); return { width: el.getBoundingClientRect().width, height: el.getBoundingClientRect().height, background: style.backgroundColor, radius: style.borderRadius }; }));
  expect(Math.abs(fields[0].width - fields[1].width)).toBeLessThan(1);
  expect(Math.abs(fields[0].height - fields[1].height)).toBeLessThan(1);
  expect(fields[0].background).toBe(fields[2].background);
  expect(fields[0].radius).toBe(fields[2].radius);
  expect(fields[0].radius).not.toBe('0px');
  await page.setViewportSize({ width: 390, height: 800 });
  await page.reload();
  // The reload lands in the chat, where the phone hides the tabs; Back to Home opens the list.
  await page.locator('.titlebar').getByRole('button', { name: 'Back to Home' }).click();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
  await expect(picker).toBeVisible();
  const box = (await picker.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(390);
});

test('dirty branch picker confirms recovery actions and creates a branch on a 390px phone', async ({ page, openApp }) => {
  const actions: Record<string, unknown>[] = [];
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') return route.fulfill({ json: { type: 'session_changes', diff: '', git_branch: { name: 'main', ahead: 0, behind: 0 } } });
    if (body.type === 'git_branches') return route.fulfill({ json: { type: 'git_branches', branches: ['main', 'review'], dirty: true } });
    if (['git_switch_branch', 'git_commit', 'worktree_move'].includes(body.type)) {
      actions.push(body);
      if (body.stash) return route.fulfill({ json: { type: 'error', message: 'Review is checked out elsewhere. Your changes are saved in the stash.' } });
      return route.fulfill({ json: { type: 'git_action_ack', ok: true, message: 'Switched branch.' } });
    }
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  const trigger = page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn');
  await trigger.click();
  const picker = page.locator('[data-pane="git"]');
  const search = picker.getByLabel('Find or create a branch');
  // Branches start folded; its header opens the search and puts the cursor in it.
  await expect(search).toHaveCount(0);
  await picker.getByRole('button', { name: /^Branches/ }).click();
  await expect(search).toBeFocused();
  await search.fill('review');
  await expect(picker.getByRole('button', { name: 'review', exact: true })).toBeVisible();
  await search.press('Enter');
  await picker.getByRole('button', { name: /Commit first/ }).click();
  await expect(picker.getByPlaceholder('Commit message')).toBeVisible();
  await expect(picker.getByRole('button', { name: 'Commit first', exact: true })).toBeDisabled();
  await picker.getByRole('button', { name: 'Back', exact: true }).click();
  await picker.getByRole('button', { name: /Move to a new worktree/ }).click();
  await expect(picker.getByRole('button', { name: 'Move to a new worktree', exact: true })).toBeVisible();
  await picker.getByRole('button', { name: 'Back', exact: true }).click();
  await picker.getByRole('button', { name: /Stash and switch/ }).click();
  expect(actions).toHaveLength(0);
  await picker.getByRole('button', { name: 'Stash and switch', exact: true }).click();
  await expect(picker.getByRole('alert').filter({ hasText: 'Your changes are saved in the stash' })).toBeVisible();
  expect(actions[0]).toMatchObject({ type: 'git_switch_branch', branch: 'review', stash: true });

  await page.setViewportSize({ width: 390, height: 800 });
  await page.reload();
  // The reload lands in the chat, where the phone hides the tabs; Back to Home opens the list.
  await page.locator('.titlebar').getByRole('button', { name: 'Back to Home' }).click();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  await trigger.click();
  await expect(picker.getByRole('region', { name: 'Branches' })).toBeVisible();
  await picker.getByRole('button', { name: /^Branches/ }).click();
  const search2 = picker.getByLabel('Find or create a branch');
  const box = (await picker.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(390);
  expect(box.y + box.height).toBeLessThanOrEqual(801);
  await search2.fill('draft-work');
  await expect(picker.getByText('Your uncommitted changes will carry over to the new branch.')).toBeVisible();
  await search2.press('Enter');
  await expect.poll(() => actions[1]).toMatchObject({ type: 'git_switch_branch', branch: 'draft-work', create: true });
});

test('another chat opens as a pane beside the main chat, and closing it leaves its agent running', async ({ page, openApp }) => {
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    const first = body.sessions?.[0];
    if (first) {
      first.managed = true;
      body.sessions.push(
        { ...first, agent: 'codex', id: 'codex:pane-fixture', title: 'Review worker', hosted_id: 'pane-fixture', managed: true, live: { state: 'working' } },
        { ...first, agent: 'codex', id: 'codex:outside-fixture', title: 'Terminal run', managed: false, surface_label: 'a terminal', live: { state: 'working' } },
      );
    }
    await route.fulfill({ response, json: body });
  });
  const stops: string[] = [];
  page.on('request', (request) => {
    const url = request.url();
    if (/\/(interrupt|stop)\b/.test(url) || (url.endsWith('/api/v1/command') && /"type":"(interrupt|stop_session|close_workspace_terminal)"/.test(request.postData() ?? ''))) stops.push(url);
  });
  await openApp();
  await page.locator('.chat-row').filter({ hasNotText: /Review worker|Terminal run/ }).first().click();
  const main = page.locator('[data-pane="chat"]');
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  const chats = page.getByRole('group', { name: 'Open another chat' });
  await expect(chats.getByRole('button', { name: /^Open chat: Review worker · Codex, Working/ })).toBeVisible();
  await chats.getByRole('button', { name: /^Open chat: Review worker · Codex/ }).click();
  const pane = page.getByRole('region', { name: 'Chat pane: Review worker' });
  await expect(pane).toBeVisible();
  // The same chat UI: its own transcript and composer, side by side with the main chat.
  await expect(pane.locator('.chat-scroll')).toBeVisible();
  await expect(pane.getByRole('textbox')).toBeVisible();
  // Panes slide into place over 180ms, so measure once their boxes stop moving.
  const sideBySide = async () => {
    const [a, b] = [(await main.boundingBox())!, (await pane.boundingBox())!];
    return { gap: b.x - (a.x + a.width), rise: Math.abs(b.y - a.y) };
  };
  await expect.poll(async () => (await sideBySide()).gap).toBeGreaterThan(-20);
  expect((await sideBySide()).rise).toBeLessThan(20);
  // Neither transcript scrolls sideways.
  for (const scroller of await page.locator('.chat-scroll').all()) {
    expect(await scroller.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
  }
  // The pane survives a reload, like other panes.
  await page.reload();
  await expect(pane).toBeVisible();
  await pane.getByRole('button', { name: 'Close chat pane: Review worker' }).click();
  await expect(pane).toHaveCount(0);
  expect(stops).toEqual([]);
  // An outside chat opens read-only with the same watch bar as the main view.
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  await chats.getByRole('button', { name: /^Open chat: Terminal run/ }).click();
  const outside = page.getByRole('region', { name: 'Chat pane: Terminal run' });
  await expect(outside.locator('.watch-bar')).toBeVisible();
  await expect(outside.getByRole('textbox')).toHaveCount(0);
  // Opening it as the main chat moves it out of the pane.
  await outside.getByRole('button', { name: 'Open as main chat' }).click();
  await expect(outside).toHaveCount(0);
  await expect(page.locator('[data-pane="chat"] .watch-bar')).toBeVisible();
  expect(stops).toEqual([]);
});

test('Open as main chat swaps the pane and the main chat, keeping the pane where it was', async ({ page, openApp }) => {
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    const first = body.sessions?.[0];
    if (first) {
      first.managed = true;
      body.sessions.push({ ...first, agent: 'codex', id: 'codex:swap-fixture', title: 'Review worker', hosted_id: 'swap-fixture', managed: true, live: { state: 'working' } });
    }
    await route.fulfill({ response, json: body });
  });
  // Give the main chat enough messages to scroll so we can verify its place survives the swap.
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat(\?|$)/, async (route) => {
    if (route.request().url().includes('swap-fixture')) return route.continue();
    const now = Date.now();
    const messages = Array.from({ length: 30 }, (_, i) => ({
      event_id: `swap-msg-${i}`,
      role: i % 2 === 0 ? 'user' : 'assistant',
      content: `Long swap transcript message ${i}\n\n${'Line of context for scrolling. '.repeat(8)}`,
      tool_name: null,
      created_at: new Date(now - (30 - i) * 60_000).toISOString(),
    }));
    await route.fulfill({ json: messages });
  });
  await openApp();
  await page.locator('.chat-row').filter({ hasNotText: /Review worker/ }).first().click();
  const main = page.locator('[data-pane="chat"]');
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  await page.getByRole('group', { name: 'Open another chat' }).getByRole('button', { name: /^Open chat: Review worker/ }).click();
  const worker = page.getByRole('region', { name: 'Chat pane: Review worker' });
  await expect(worker).toBeVisible();
  const mainScroller = main.locator('.chat-scroll');
  await expect.poll(() => mainScroller.evaluate((el) => el.scrollHeight - el.clientHeight)).toBeGreaterThan(1200);
  await mainScroller.evaluate((el) => { el.scrollTop = 600; el.dispatchEvent(new Event('scroll')); });
  await expect.poll(() => mainScroller.evaluate((el) => el.scrollTop)).toBeGreaterThan(500);
  const place = (scroll: import('@playwright/test').Locator) => scroll.evaluate((el) => {
    const message = [...el.querySelectorAll('.bubble-wrap')].find((it) => it.textContent?.includes('transcript message 4'))!;
    return message.getBoundingClientRect().top - el.getBoundingClientRect().top;
  });
  const seenAt = await place(mainScroller);
  const before = (await worker.boundingBox())!;
  await worker.getByRole('button', { name: 'Open as main chat' }).click();
  // The old main chat takes the pane's place, keeps its scroll position, and the worker is now the main chat.
  const old = page.getByRole('region', { name: /^Chat pane: (?!Review worker)/ });
  await expect(old).toBeVisible();
  await expect(worker).toHaveCount(0);
  await expect(page).toHaveURL(/swap-fixture/);
  await expect.poll(() => old.locator('.chat-scroll').evaluate((el) => el.scrollTop)).toBeGreaterThan(400);
  const { restoredTop, maxScroll } = await old.locator('.chat-scroll').evaluate((el) => ({
    restoredTop: el.scrollTop,
    maxScroll: el.scrollHeight - el.clientHeight,
  }));
  // The same message at the same height. Its scroll position may differ: a note above the messages comes and goes.
  expect(Math.abs((await place(old.locator('.chat-scroll'))) - seenAt)).toBeLessThan(4);
  expect(restoredTop).toBeLessThan(maxScroll - 200);
  await expect.poll(async () => Math.abs((await old.boundingBox())!.x - before.x)).toBeLessThan(20);
  expect(Math.abs((await old.boundingBox())!.width - before.width)).toBeLessThan(20);
  expect((await main.boundingBox())!.x).toBeLessThan(before.x);
  // Swapping again puts things back.
  await old.getByRole('button', { name: 'Open as main chat' }).click();
  await expect(worker).toBeVisible();
  await expect(old).toHaveCount(0);
});

test('chat pane docks by drag and keyboard and preserves its position after reload', async ({ page, openApp }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await openApp();
  await page.locator('.chat-row').first().click();
  const chat = page.locator('[data-pane="chat"]');
  const overview = page.locator('[data-pane="overview"]');
  const bounds = (await overview.boundingBox())!;
  await chat.locator('.pane-drag-handle').dragTo(overview, { targetPosition: { x: 100, y: bounds.height - 6 } });
  await expect.poll(async () => (await chat.boundingBox())!.y > (await overview.boundingBox())!.y).toBe(true);
  await page.reload();
  await expect.poll(async () => (await chat.boundingBox())!.y > (await overview.boundingBox())!.y).toBe(true);
  await page.getByLabel('Move workspace pane', { exact: true }).click();
  await page.getByRole('combobox', { name: 'Pane', exact: true }).click();
  await page.getByRole('option', { name: 'Chat', exact: true }).click();
  await page.getByRole('combobox', { name: 'Target', exact: true }).click();
  await page.getByRole('option', { name: 'Overview', exact: true }).click();
  await page.getByRole('combobox', { name: 'Placement', exact: true }).click();
  await page.getByRole('option', { name: 'Right of', exact: true }).click();
  await page.getByRole('button', { name: 'Move pane', exact: true }).click();
  await expect.poll(async () => (await chat.boundingBox())!.x > (await overview.boundingBox())!.x).toBe(true);
});

test('selecting the current chat closes the phone sidebar', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp();
  await page.getByRole('button', { name: 'Home', exact: true }).click();
  await page.locator('.chat-row').first().click();
  await expect(page.locator('#app-sidebar-shell')).toHaveAttribute('data-collapsed', 'true');
  const route = page.url();
  await page.locator('.titlebar').getByRole('button', { name: 'Back to Home' }).click();
  await page.locator('.chat-row[aria-current="page"]').click();
  await expect(page.locator('#app-sidebar-shell')).toHaveAttribute('data-collapsed', 'true');
  expect(page.url()).toBe(route);
});

test('phone uses left and right toggles and full-screen tools without grid controls', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'repo_files') return route.fulfill({ json: { type: 'repo_files', entries: [{ path: 'notes.md', name: 'notes.md', kind: 'file' }] } });
    if (body.type === 'repo_file') return route.fulfill({ json: { type: 'repo_file', path: 'notes.md', name: 'notes.md', kind: 'markdown', content: '# Notes', revision: 'one' } });
    return route.continue();
  });
  await openApp();
  await page.getByRole('button', { name: 'Home', exact: true }).click();
  await page.locator('.chat-row').first().click();
  await expect(page.getByRole('combobox', { name: 'Active workspace pane' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Add pane', exact: true })).toBeHidden();
  const show = page.getByRole('button', { name: 'Show overview', exact: true });
  await expect(show).toBeInViewport({ ratio: 1 });
  await show.click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await overview.getByRole('button', { name: 'Files', exact: true }).click();
  await overview.getByRole('button', { name: 'notes.md', exact: true }).click();
  await expect(page.getByRole('region', { name: 'File notes.md', exact: true })).toBeVisible();
  await expect(overview).toBeHidden();
  await expect(page.getByRole('button', { name: 'Show overview', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Back to chat', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Conversation' })).toBeVisible();
  await page.getByRole('button', { name: 'Show overview', exact: true }).click();
  await expect(overview).toBeVisible();
  await page.getByRole('button', { name: 'Hide overview', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Conversation' })).toBeVisible();
  await page.screenshot({ path: path.resolve(__dirname, '../../localdocs/sessions/2026-12-02-phone-chat.png'), animations: 'disabled' });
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
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
  const gitPane = page.locator('[data-pane="git"]');
  await expect(gitPane.getByText(/Unsaved editor drafts in .*Save or discard them before switching branches\./)).toBeVisible();
  // Branches start folded; open the list to check the switch is blocked.
  await gitPane.getByRole('button', { name: /^Branches/ }).click();
  await expect(gitPane.getByRole('button', { name: 'feature', exact: true })).toBeDisabled();
  await gitPane.getByRole('button', { name: 'Close Git pane' }).click();
  await page.locator('[data-pane="file:a.ts"] .pane-drag-handle').dragTo(page.locator('[data-pane="file:b.ts"]'));
  const fileTab = page.locator('button[data-tab-pane="file:a.ts"]');
  await expect(fileTab).toBeVisible();
  await fileTab.dragTo(page.locator('[data-pane="file:a.ts"]'), { targetPosition: { x: 6, y: 60 } });
  await expect(page.getByRole('region', { name: 'File a.ts', exact: true })).toBeVisible();
  await expect(page.getByRole('region', { name: 'File b.ts', exact: true })).toBeVisible();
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
    await setTheme(page, theme);
    const colors = await page.locator('.insights-page .op-toolbar').evaluate((header) => [getComputedStyle(header).backgroundColor, getComputedStyle(header.closest('main')!).backgroundColor]);
    expect(colors[0]).toBe(colors[1]);
  }
});

test('overview pane scrolls vertically when content overflows', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1440, height: 500 });
  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.locator('.overview');
  await expect(overview).toBeVisible();
  await expect.poll(() => overview.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
  await overview.hover();
  await page.mouse.wheel(0, 3000);
  await expect.poll(() => overview.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  await expect(overview.getByText('Actions', { exact: true })).toBeInViewport();
  await page.setViewportSize({ width: 390, height: 650 });
  const show = page.getByRole('button', { name: 'Show overview', exact: true });
  if (await show.isVisible()) await show.click();
  await overview.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await expect(overview.getByText('Actions', { exact: true })).toBeInViewport({ ratio: 1 });
  const bounds = (await overview.boundingBox())!;
  expect(bounds.y + bounds.height).toBeLessThanOrEqual(650);
});

// Phones (760px and below) hide Add pane on purpose (see the phone toggles test above), so the narrowest reachable layout is checked instead.
for (const [label, viewport] of [['desktop', { width: 1280, height: 800 }], ['narrowest width that offers Add pane (761px)', { width: 761, height: 800 }]] as const) {
  test(`add pane menu lists only running chats and keeps long titles on one line (${label})`, async ({ page, openApp }) => {
    await page.setViewportSize(viewport);
    const long = 'Investigate the intermittent checkout failure across every region and write a very long summary of what happened '.repeat(3).trim();
    await page.route(/\/api\/v1\/sessions\?/, async (route) => {
      const response = await route.fetch();
      const body = await response.json();
      const first = body.sessions?.[0];
      if (first) {
        first.live = undefined; first.home_group = undefined;
        body.sessions.push(
          { ...first, agent: 'codex', id: 'codex:long', title: long, hosted_id: 'long', managed: true, live: { state: 'working' }, last_event_at: '2026-12-02T10:00:00Z' },
          { ...first, agent: 'codex', id: 'codex:old', project_name: 'stale-project', repo_path: 'C:/stale-project', title: 'yeH', hosted_id: 'old', managed: true, last_event_at: new Date(Date.now() - 20 * 60000).toISOString() },
          { ...first, agent: 'codex', id: 'codex:pause', project_name: 'pause-project', repo_path: 'C:/pause-project', title: 'Paused ten minutes', hosted_id: 'pause', managed: true, last_event_at: new Date(Date.now() - 10 * 60000).toISOString() },
          { ...first, agent: 'codex', id: 'codex:cli', title: 'Terminal run', managed: false, surface_label: 'a terminal', live: { state: 'working' }, last_event_at: '2026-12-01T10:00:00Z' },
        );
      }
      await route.fulfill({ response, json: body });
    });
    await openApp();
    await page.locator('.chat-row').filter({ hasNotText: /Paused ten minutes|yeH|Terminal run|Investigate the/ }).first().click();
    await page.getByRole('button', { name: 'Add pane', exact: true }).click();
    const menu = page.locator('.add-pane-menu');
    const terminals = menu.getByRole('group', { name: "Attach another running agent's terminal" });
    await expect(terminals.getByRole('button', { name: new RegExp(`^${long.slice(0, 20)}`) })).toHaveAttribute('title', `${long} · codex`);
    await expect(terminals.getByRole('button', { name: /yeH/ })).toHaveCount(0);
    // A chat idle for 10 minutes is still active: the sidebar dot and the menu agree. At 20 minutes neither shows it.
    await expect(terminals.getByRole('button', { name: /Paused ten minutes/ })).toBeVisible();
    // Any recent chat, running or not, can open as a chat pane; outside chats too, read-only.
    const chats = menu.getByRole('group', { name: 'Open another chat' });
    await expect(chats.getByRole('button', { name: /^Open chat: yeH · Codex, Idle.*in stale-project/ })).toBeVisible();
    await expect(chats.getByRole('button', { name: /^Open chat: Terminal run · Codex, Working.*read-only here/ })).toBeVisible();
    await expect(chats.getByText('Other projects')).toBeVisible();
    await expect(page.locator('.chat-row', { hasText: 'Paused ten minutes' }).locator('.dot.running')).toHaveCount(1);
    await expect(page.locator('.chat-row', { hasText: 'yeH' }).locator('.dot.running')).toHaveCount(0);
    await expect(menu.getByText('Running outside Noyce')).toBeVisible();
    await expect(menu.getByText(/Continue in Noyce to take it over/)).toBeVisible();
    await expect(menu.locator('.add-pane-outside')).toHaveCount(1);
    const box = (await menu.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(viewport.width);
    expect(box.width).toBeLessThanOrEqual(360);
    for (const row of await menu.locator('.add-pane-item').all()) {
      const r = (await row.boundingBox())!;
      expect(r.height).toBeLessThanOrEqual(48);
      expect(r.x + r.width).toBeLessThanOrEqual(box.x + box.width);
    }
  });
}

test('clickable controls show the pointer cursor across the main screens', async ({ page, openApp }) => {
  const cursor = (loc: import('@playwright/test').Locator) => loc.first().evaluate((el) => getComputedStyle(el).cursor);
  await openApp();
  await expect.poll(() => cursor(page.locator('.chat-row'))).toBe('pointer');
  await page.locator('.chat-row').first().click();
  await expect.poll(() => cursor(page.getByRole('button', { name: 'Add pane', exact: true }))).toBe('pointer');
  await page.getByRole('button', { name: 'Add pane', exact: true }).click();
  await expect.poll(() => cursor(page.getByRole('button', { name: 'New workspace terminal' }))).toBe('pointer');
  await expect.poll(() => cursor(page.getByRole('button', { name: 'New workspace terminal' }).locator('xpath=..'))).not.toBe('text');
  for (const hash of ['#/settings', '#/limits', '#/insights', '#/automations']) {
    await openApp(hash);
    await expect.poll(() => cursor(page.locator('main button:not([disabled]), .btn:not([disabled])'))).toBe('pointer');
  }
});

test('dragging a pane shows where it will land, and most of another pane takes it as a tab', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
  const git = page.locator('[data-pane="git"]'), chat = page.locator('[data-pane="chat"]'), preview = page.locator('.pane-drop-preview');
  await expect(git).toBeVisible();
  const box = async (of: typeof git) => (await of.boundingBox())!;
  const hold = async (x: number, y: number) => {
    const from = await box(git.locator('.pane-drag-handle').first()), to = await box(chat);
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(from.x + 40, from.y + 40, { steps: 3 });
    await expect(page.locator('.pane-drop-layer')).toBeAttached();
    await page.mouse.move(to.x + to.width * x, to.y + to.height * y, { steps: 4 });
  };

  // An edge splits, and the preview is the place itself.
  await hold(0.02, 0.5);
  await expect(preview).toHaveText('Dock left');
  await preview.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  const shown = await box(preview);
  await page.mouse.up();
  await expect(preview).toHaveCount(0);
  await expect.poll(async () => Math.abs((await box(git)).x - shown.x)).toBeLessThan(12);
  expect(Math.abs((await box(git)).width - shown.width)).toBeLessThan(12);

  // Well off the middle it still joins as a tab, and so does the header.
  await hold(0.35, 0.72);
  await expect(preview).toHaveText('Add as a tab');
  await page.mouse.move((await box(chat)).x + 200, (await box(chat)).y + 12, { steps: 3 });
  await expect(preview).toHaveText('Add as a tab');
  await page.mouse.up();
  const tabs = page.getByRole('group', { name: 'Grouped panes' });
  await expect(tabs.getByRole('button', { name: 'Git', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(tabs.getByRole('button', { name: 'Chat', exact: true })).toBeVisible();
  await expect(page.locator('.pane-drop-layer')).toHaveCount(0);
});

test('folder navigation keeps its listing until the next directory arrives', async ({ page, openApp }) => {
  let release: (() => void) | undefined;
  const waiting = new Promise<void>((resolve) => { release = resolve; });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type !== 'repo_files') return route.continue();
    if (body.path === 'src') {
      await waiting;
      return route.fulfill({ json: { type: 'repo_files', entries: [{ name: 'answer.ts', path: 'src/answer.ts', kind: 'file' }] } });
    }
    return route.fulfill({ json: { type: 'repo_files', entries: [{ name: 'src', path: 'src', kind: 'dir' }] } });
  });
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  const toggle = page.getByRole('button', { name: /^(Show|Hide) overview$/ });
  if ((await toggle.getAttribute('aria-pressed')) !== 'true') await toggle.click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await overview.getByText('Files', { exact: true }).click();
  const folder = overview.getByRole('button', { name: 'src', exact: true });
  await folder.click();
  await expect(overview.locator('.ov-tree')).toHaveAttribute('aria-busy', 'true');
  await expect(folder).toBeVisible();
  await expect(overview.locator('.sk-rows')).toHaveCount(0);
  release?.();
  await expect(overview.getByRole('button', { name: 'answer.ts', exact: true })).toBeVisible();
  await expect(overview.getByRole('button', { name: 'Up one folder from src', exact: true })).toBeVisible();
  await overview.getByRole('button', { name: 'Up one folder from src', exact: true }).click();
  await expect(folder).toBeVisible();
});
