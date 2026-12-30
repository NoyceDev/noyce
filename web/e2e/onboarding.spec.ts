import path from 'node:path';
import type { Page, Route } from '@playwright/test';
import { expect, reportInstalled, test } from './fixtures';
import { type Daemon, startDaemon } from './daemon';
// Tests here use the new chat's message box, which shows only with an agent installed (fixtures.ts).
test.use({ claudeInstalled: true });

// First-run setup against the real daemon. It opens by itself on a fresh install (history in the
// agents' own logs does not count as using Noyce), and for anyone when no agent is installed at
// all, at most once a day. Otherwise it never opens by itself. Progress is saved by the daemon
// and resumes. Agent checks come from the live endpoint, except where a test pins them.

// Set NOYCE_E2E_APP_JS to a freshly built bundle to test sources newer than app-ui.js.
const APP_JS = process.env.NOYCE_E2E_APP_JS || path.resolve(__dirname, '../../crates/daemon/src/app-ui.js');

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: APP_JS, contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

type State = 'done' | 'todo' | 'waiting' | 'unknown';
const finished = { version: 1, step: 'phone', selected: ['claude'], picked: true, project: null, skipped: [], finished: true, closed: false, checklistCollapsed: false, dismissed: [], nudgedAt: null };
const step = (id: string, label: string, state: State, command?: string) => ({ id, label, state, optional: false, trust: 'exact', note: state === 'done' ? 'Checked' : 'Not yet', command });

/**
 * Pins the live checks to known answers; `world` can change between polls. With `pinUsable`, the
 * desktop's `agent_usable` follows the pinned Claude sign-in too.
 */
async function pinStatus(page: Page, world: { claudeSignedIn: boolean; pinUsable?: boolean }) {
  if (world.pinUsable) {
    await page.route('**/api/v1/onboarding/state', async (route: Route) => {
      if (route.request().method() !== 'GET') return route.fallback();
      // A reload can cut the request short; the page asks again.
      const response = await route.fetch().catch(() => null);
      if (!response) return route.abort().catch(() => undefined);
      await route.fulfill({ response, json: { ...(await response.json()), agent_usable: world.claudeSignedIn } });
    });
  }
  await page.route('**/api/v1/onboarding/status**', async (route: Route) => {
    await route.fulfill({ json: { providers: [
      { provider: 'claude', name: 'Claude Code', ready: false, steps: [step('installed', 'Installed', 'done'), step('signed_in', 'Signed in', world.claudeSignedIn ? 'done' : 'todo', 'claude  (then type /login)'), step('integrated', 'Noyce hook', 'done')] },
      { provider: 'codex', name: 'Codex', ready: false, steps: [step('installed', 'Installed', 'todo', 'npm install -g @openai/codex'), step('signed_in', 'Signed in', 'todo', 'codex login')] },
      { provider: 'antigravity', name: 'Antigravity', ready: false, steps: [step('installed', 'Installed', 'todo', 'Download Antigravity from https://antigravity.google/download'), step('signed_in', 'Signed in', 'todo', 'agy  (then finish sign-in in the browser)')] },
      { provider: 'opencode', name: 'OpenCode', ready: false, steps: [step('installed', 'Installed', 'done'), { ...step('signed_in', 'Signed in', 'unknown', 'opencode auth login'), note: 'Noyce cannot check OpenCode sign-in.' }] },
    ] } });
  });
}

test.describe('a fresh install whose agents already have history', () => {
  let fresh: Daemon;
  // The default seed is Claude Code and Codex logs: outside history, not Noyce use. Its console
  // reports Claude Code installed, as the file's `claudeInstalled` does for the worker's daemon.
  test.beforeEach(async ({ page }) => {
    fresh = await startDaemon({ setup: 'fresh' });
    await reportInstalled(page, fresh.base, ['claude']);
  });
  test.afterEach(async ({ page }) => {
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await fresh.stop();
  });

  test('opens setup with live agent checks, moves focus to each step and resumes where it was left', async ({ page }) => {
    await page.goto(fresh.consoleUrl);
    const dialog = page.getByRole('dialog', { name: 'Set up Noyce' });
    await expect(dialog).toBeVisible();
    const heading = dialog.getByRole('heading', { name: 'Which agents do you use?' });
    await expect(heading).toBeFocused();
    const progress = dialog.getByRole('list', { name: 'Setup progress' });
    await expect(progress.locator('[aria-current="step"]')).toContainText('Your agents');

    // The real daemon lists every agent it checks, each with a state from that check.
    const agents = dialog.getByRole('list', { name: 'Agents' });
    for (const name of ['Claude Code', 'Codex', 'Antigravity', 'OpenCode']) {
      await expect(agents.getByText(name, { exact: true })).toBeVisible();
    }
    await expect(dialog.getByRole('button', { name: 'Check again' })).toBeEnabled();

    await dialog.getByRole('button', { name: 'Continue' }).click();
    await expect(dialog.getByRole('heading', { name: 'Pick your first project' })).toBeFocused();
    await expect(progress.locator('[aria-current="step"]')).toContainText('Your first project');

    // Progress is kept by the desktop: a reload comes back to the same step.
    await page.reload();
    await expect(page.getByRole('dialog', { name: 'Set up Noyce' }).getByRole('heading', { name: 'Pick your first project' })).toBeFocused();

    // Close keeps progress and does not reopen by itself; Settings runs it again. (An agent is
    // pinned as installed and signed in so a machine with none does not get the no-agent reminder here.)
    await pinStatus(page, { claudeSignedIn: true, pinUsable: true });
    await page.getByRole('button', { name: /^Close setup/ }).click();
    await expect(dialog).toBeHidden();
    await page.reload();
    await expect(page.locator('.app')).toBeVisible();
    await expect(dialog).toBeHidden();
    await page.getByRole('button', { name: 'Settings' }).first().click();
    await page.getByRole('button', { name: 'Agents' }).click();
    await page.getByRole('button', { name: 'Run setup again' }).click();
    await expect(dialog.getByRole('heading', { name: 'Which agents do you use?' })).toBeFocused();
  });

  test('saves Skip all permissions only once the person says they understand it', async ({ page }) => {
    const saved: unknown[] = [];
    page.on('request', (request) => {
      const body = request.url().endsWith('/api/v1/command') ? request.postDataJSON() as { type?: string; level?: string } : null;
      if (body?.type === 'set_project_trust') saved.push(body.level);
    });
    await page.goto(fresh.consoleUrl);
    const dialog = page.getByRole('dialog', { name: 'Set up Noyce' });
    await dialog.getByRole('button', { name: 'Continue' }).click();
    await dialog.locator('input[name="setup-folder"]').first().click();
    const levels = dialog.getByRole('radiogroup', { name: /^How much may agents do in/ });
    await levels.getByRole('radio', { name: /^Trust fully/ }).click();
    await expect(dialog.getByText('Saved: Trust fully.')).toBeVisible();

    // The arrow keys pick as they move: that alone must not take the last safeguard away.
    await levels.getByRole('radio', { name: /^Trust fully/ }).press('ArrowDown');
    await expect(levels.getByRole('radio', { name: /^Skip all permissions/ })).toBeChecked();
    const understood = dialog.getByRole('checkbox', { name: /^I understand the risk/ });
    await expect(understood).toBeVisible();
    await expect(dialog.getByRole('note')).toContainText('Dangerous');
    await expect(dialog.getByText('Saved: Trust fully.')).toBeVisible();
    expect(saved).toEqual(['full']);

    await understood.click();
    await expect(dialog.getByText('Saved: Skip all permissions.')).toBeVisible();
    await expect(understood).toHaveCount(0);
    expect(saved).toEqual(['full', 'skip_all']);
  });

  test('says when an agent cannot be checked, ticks a step once its check passes, and finishes into a real first chat', async ({ page }) => {
    const world = { claudeSignedIn: false, pinUsable: true };
    await pinStatus(page, world);
    await page.goto(fresh.consoleUrl);
    const dialog = page.getByRole('dialog', { name: 'Set up Noyce' });
    const claude = dialog.locator('[data-agent="claude"]');
    // Installed agents start picked; the step that is missing shows its fix and a copy button.
    await expect(claude.getByRole('checkbox')).toBeChecked();
    await expect(dialog.locator('[data-agent="codex"]').getByRole('checkbox')).not.toBeChecked();
    await expect(claude).toContainText('Sign-in needed');
    await expect(claude.getByRole('button', { name: 'Copy claude' })).toBeVisible();
    await expect(dialog.locator('[data-agent="opencode"]')).toContainText('Installed, sign-in not checked');
    await expect(dialog.locator('[data-agent="opencode"]')).toContainText('Noyce cannot check OpenCode sign-in.');

    world.claudeSignedIn = true;
    await dialog.getByRole('button', { name: 'Check again' }).click();
    await expect(claude).toContainText('Ready');

    await dialog.getByRole('button', { name: 'Continue' }).click();
    // Skip the project, then finish.
    await dialog.getByRole('button', { name: 'Skip' }).click();
    await expect(dialog.getByRole('heading', { name: 'Phone and notifications' })).toBeFocused();
    await expect(dialog).toContainText('Finishing opens the message box with Claude Code.');
    await dialog.getByRole('button', { name: 'Start your first chat' }).click();
    await expect(dialog).toBeHidden();
    const box = page.locator('#composer-input');
    await expect(box).toBeFocused();
    await expect(box).toHaveValue('');
    await expect(page.locator('.model-btn')).toContainText('Claude Code');

    // The skipped project shows on Home until it is done, and Not now sets it aside.
    const checklist = page.getByRole('region', { name: 'Finish setting up' });
    await expect(checklist).toContainText('Pick your first project');
    await checklist.getByRole('button', { name: 'Not now: Pick your first project' }).click();
    await expect(checklist.getByText('Pick your first project')).toHaveCount(0);

    // Hide folds the list into one quiet line that stays after a reload and opens again.
    const left = await checklist.locator('li').count();
    expect(left).toBeGreaterThan(0);
    await checklist.getByRole('button', { name: 'Hide' }).click();
    const line = page.getByRole('button', { name: `Finish setting up · ${left} left` });
    await expect(line).toBeFocused();
    await expect(line).toHaveAttribute('aria-expanded', 'false');
    await page.reload();
    await expect(line).toBeVisible();
    await line.click();
    await expect(checklist.getByRole('button', { name: 'Hide' })).toBeFocused();
    await expect(checklist.locator('li')).toHaveCount(left);
  });

  test('checks agents in WSL once history from projects there is read, even after setup opened', async ({ page }) => {
    // The daemon reads WSL history after it starts: projects there arrive after setup opens.
    const world = { wslRead: false };
    await pinStatus(page, { claudeSignedIn: true });
    await page.route('**/api/v1/projects?**', async (route) => {
      if (!world.wslRead) return route.fallback();
      const response = await route.fetch();
      const local = await response.json();
      await route.fulfill({ response, json: [{ id: 'wsl-shop', name: 'shop', repo_root: '\\\\wsl.localhost\\Ubuntu-22.04\\home\\a\\shop', place: { kind: 'wsl', distro: 'Ubuntu-22.04' }, last_active: new Date().toISOString(), archived: false }, ...local] });
    });
    await page.goto(fresh.consoleUrl);
    const dialog = page.getByRole('dialog', { name: 'Set up Noyce' });
    const lede = dialog.locator('.setup-lede');
    await expect(lede).toContainText('on this computer');
    world.wslRead = true;
    await expect(lede).toContainText('in WSL: Ubuntu-22.04, where your projects are', { timeout: 15000 });
    await expect(dialog.getByRole('radio', { name: 'WSL: Ubuntu-22.04' })).toBeChecked();
  });
});

/** Waits for Home, then long enough for setup's own checks to have answered. */
async function expectNoSetup(page: Page) {
  await expect(page.locator('.home')).toBeVisible();
  await page.waitForResponse((r) => r.url().includes('/api/v1/onboarding/status'), { timeout: 15000 }).catch(() => undefined);
  await page.waitForTimeout(1000);
  await expect(page.getByRole('dialog', { name: 'Set up Noyce' })).toHaveCount(0);
}

test.describe('an existing user', () => {
  let daemon: Daemon;
  test.afterEach(async () => { await daemon.stop(); });

  test('with an agent installed never sees setup by itself', async ({ page }) => {
    // A terminal agent on PATH is an agent that can start a chat.
    daemon = await startDaemon({ setup: finished, noAgents: true, standIns: ['aider'] });
    await pinStatus(page, { claudeSignedIn: true });
    await page.goto(daemon.consoleUrl);
    await expectNoSetup(page);
  });

  test('with carried-over Gnomcode data and an agent installed never sees setup by itself', async ({ page }) => {
    // Nothing saved for setup: the ~/.gnomcode folder alone marks an existing install.
    daemon = await startDaemon({ setup: 'fresh', gnomcodeHome: true, noAgents: true, standIns: ['aider'] });
    await pinStatus(page, { claudeSignedIn: true });
    await page.goto(daemon.consoleUrl);
    await expectNoSetup(page);
  });

  test('with carried-over Gnomcode data and no agent that can start a chat sees setup', async ({ page }) => {
    // Leftover data, or an installed agent that is not signed in, used to keep setup shut (#708).
    daemon = await startDaemon({ setup: 'fresh', gnomcodeHome: true, noAgents: true, standIns: ['codex'] });
    await page.goto(daemon.consoleUrl);
    const dialog = page.getByRole('dialog', { name: 'Set up Noyce' });
    await expect(dialog.getByRole('heading', { name: 'Which agents do you use?' })).toBeFocused({ timeout: 20000 });
    // Closed: it stays closed on the next launch (#719); the daily nudge is what reopens it.
    await page.getByRole('button', { name: /^Close setup/ }).click();
    await expect(dialog).toBeHidden();
    await page.reload();
    await expect(page.locator('.home')).toBeVisible();
    await page.waitForTimeout(2500);
    await expect(dialog).toHaveCount(0);
  });

  test('with no agent installed gets setup on the agents step, at most once a day', async ({ page }) => {
    // A PATH with no programs: the live checks find no agent CLI and no terminal agent.
    daemon = await startDaemon({ setup: finished, noAgents: true });
    await page.goto(daemon.consoleUrl);
    const dialog = page.getByRole('dialog', { name: 'Set up Noyce' });
    await expect(dialog.getByRole('heading', { name: 'Which agents do you use?' })).toBeFocused({ timeout: 20000 });
    await expect(dialog.locator('[data-agent="claude"]')).toContainText('Not installed');
    // The fix is the install command for this system, with a copy button.
    await expect(dialog.locator('[data-agent="claude"]').getByRole('button', { name: /^Copy (curl|irm) / })).toBeVisible();

    // Closed: not again the same day.
    await page.getByRole('button', { name: /^Close setup/ }).click();
    await expect(dialog).toBeHidden();
    await page.reload();
    await expect(page.locator('.home')).toBeVisible();
    await page.waitForTimeout(2500);
    await expect(dialog).toHaveCount(0);

    // A day later, with still nothing installed, it opens once more.
    const saved = await (await fetch(`${daemon.base}/api/v1/onboarding/state`, { headers: { Authorization: `Bearer ${daemon.token}` } })).json();
    expect(saved.state.closed).toBe(true);
    const dayAgo = Date.now() - 25 * 60 * 60 * 1000;
    await fetch(`${daemon.base}/api/v1/onboarding/state`, { method: 'PUT', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ ...saved.state, nudgedAt: dayAgo }) });
    await page.reload();
    await expect(dialog.getByRole('heading', { name: 'Which agents do you use?' })).toBeFocused({ timeout: 20000 });
  });
});
