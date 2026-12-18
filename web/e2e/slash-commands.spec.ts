import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test } from './fixtures';
// Tests here use the new chat's message box, which shows only with an agent installed (fixtures.ts).
test.use({ claudeInstalled: true });

// The composer's "/" menu lists the agent's own commands: skills from its folders, built-ins its
// protocol leaves out, and how each runs. Commands that cannot answer in the chat say so.

test('"/" lists the agent\'s skills and terminal-only built-ins, and the keyboard picks one', async ({ page, openApp, daemon }) => {
  const skill = path.join(daemon.home, 'claude', 'skills', 'e2e-skill');
  await mkdir(skill, { recursive: true });
  await writeFile(path.join(skill, 'SKILL.md'), '---\nname: e2e-skill\ndescription: Skill written by the test\n---\nBody\n');
  await openApp();
  await page.locator('.model-btn').first().click();
  await page.getByRole('menuitemradio', { name: /^Claude Code/ }).first().click();
  await page.keyboard.press('Escape');
  const box = page.locator('#composer-input');
  await box.fill('/');
  const menu = page.getByRole('listbox', { name: 'Quick actions, skills and commands' });
  await expect(menu.getByRole('option', { name: /\/e2e-skill/ })).toBeVisible({ timeout: 20000 });
  const rewind = menu.getByRole('option', { name: /\/rewind/ });
  await expect(rewind).toContainText('Terminal');
  await box.fill('/e2e-sk');
  await box.press('ArrowDown');
  await box.press('Tab');
  await expect(box).toHaveValue('/e2e-skill ');
});

test('a terminal-only command in a chat without a terminal is kept and explained, and /status shows limits', async ({ page, openApp }) => {
  const launches: unknown[] = [];
  await page.route('**/api/v1/sessions/launch', (route) => { launches.push(route.request().postDataJSON()); return route.fulfill({ status: 400, json: { message: 'not in this test' } }); });
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON?.() ?? {};
    if (body.type !== 'agent_commands') return route.continue();
    return route.fulfill({ json: { type: 'agent_commands', agent: body.agent, host: 'protocol', truncated: false, items: [
      { kind: 'command', name: 'diff', insert: '/diff ', description: 'Show git diff', source: 'builtin', run: 'terminal' },
      { kind: 'command', name: 'status', insert: '/status ', description: 'Show token usage', source: 'builtin', run: 'limits' },
    ] } });
  });
  await openApp();
  const box = page.locator('#composer-input');
  await box.fill('/di');
  await expect(page.getByRole('option', { name: /\/diff/ })).toBeVisible();
  await box.fill('/diff');
  await box.press('Escape');
  await box.press('Enter');
  const notice = page.getByRole('status').filter({ hasText: "This command runs in the agent's terminal" });
  await expect(notice).toBeVisible();
  await expect(notice).toContainText('was not sent');
  await expect(box).toHaveValue('/diff');
  await box.fill('/status');
  await box.press('Escape');
  await box.press('Enter');
  await expect(page.getByRole('status').filter({ hasText: 'Noyce has the same limits' })).toBeVisible();
  expect(launches).toHaveLength(0);
});

test('the "/" list is a whole listbox while the agent\'s commands load and when they fail (#719)', async ({ page, openApp }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  const held: (() => void)[] = [];
  await page.route('**/api/v1/command', async (route) => {
    if (route.request().postDataJSON?.()?.type !== 'agent_commands') return route.fallback();
    await new Promise<void>((release) => held.push(release));
    return route.fulfill({ status: 500, json: { message: 'the desktop did not answer' } });
  });
  await openApp();
  await page.locator('#composer-input').fill('/');
  const menu = page.locator('.slash-menu');
  await expect(menu.getByRole('status')).toBeVisible();
  await expect.poll(() => held.length).toBeGreaterThan(0);
  const loading = await new AxeBuilder({ page }).include('.slash-menu').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(loading.violations).toEqual([]);
  // A failed load offers Retry in the popup, next to the list rather than inside it.
  for (const release of held) release();
  await expect(menu.getByRole('button', { name: /^Retry/ })).toBeVisible();
  const failed = await new AxeBuilder({ page }).include('.slash-menu').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(failed.violations).toEqual([]);
});
