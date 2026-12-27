// Issue #709: the new chat screen opens on the message box. The last folder and agent are already
// picked, so a returning person types and sends; every other choice is one click away.
import path from 'node:path';
import type { Locator, Page, Route } from '@playwright/test';
import { AxeBuilder, expect, test } from './fixtures';

const APP_JS = process.env.NOYCE_E2E_APP_JS || path.resolve(__dirname, '../../crates/daemon/src/app-ui.js');
const SITE = process.platform === 'win32' ? 'C:\\work\\site' : '/work/site';
const REPOS = Array.from({ length: 9 }, (_, i) => ({
  provider: 'github', full_name: `acme/repo-${i + 1}`, owner: 'acme', name: `repo-${i + 1}`, clone_url: `https://github.com/acme/repo-${i + 1}.git`,
  default_branch: 'main', private: false, updated_at: `2026-12-${String(10 - i).padStart(2, '0')}T00:00:00Z`,
}));

interface World {
  /** Whether the agent CLIs are installed on this computer, as the model catalog says. */
  installed?: boolean;
  /** Patches each listed chat, e.g. to make it one Noyce cannot continue. */
  chat?: Record<string, unknown> | null;
  /** Only these catalog agents (`claude`, `codex`, ...) are installed; overrides `installed`. */
  only?: string[];
  /** The terminal agents found on this computer, and how long that answer takes in ms. */
  terminals?: { id: string; name: string; binary: string }[];
  terminalsDelay?: number;
  /** The desktop's own answer to "can any agent start here", when it differs from the list. */
  agentFound?: boolean;
}

/** Answers projects, repositories and launches here; the real daemon answers the rest. */
async function world(page: Page, setup: World = {}) {
  const seen = { launches: [] as Record<string, unknown>[] };
  const installed = setup.installed ?? true;
  await page.addInitScript(() => localStorage.setItem('noyce-new-chat-agent', JSON.stringify('codex')));
  await page.route('**/app/app.js', (route) => route.fulfill({ path: APP_JS, contentType: 'text/javascript' }));
  await page.route('**/api/v1/projects?**', (route) => route.fulfill({ json: [{ id: 'site', name: 'site', repo_root: SITE, last_active: new Date().toISOString(), archived: false, place: { kind: 'local' } }] }));
  await page.route('**/api/v1/model-catalog**', async (route) => {
    const response = await route.fetch();
    const json = await response.json() as { providers?: Record<string, unknown>[]; agent_found?: boolean };
    for (const p of json.providers ?? []) p.installed = setup.only ? setup.only.includes(String(p.agent)) : installed;
    // The desktop's own answer to "can any agent start here", terminal agents included.
    json.agent_found = setup.agentFound ?? (Boolean(setup.terminals?.length) || (setup.only ? setup.only.length > 0 : installed));
    return route.fulfill({ response, json });
  });
  if (setup.chat !== undefined) {
    await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
      const response = await route.fetch();
      const json = await response.json() as { sessions?: Record<string, unknown>[] };
      json.sessions = setup.chat === null ? [] : (json.sessions ?? []).map((s) => ({ ...s, ...setup.chat }));
      return route.fulfill({ response, json });
    });
    if (setup.chat === null) await page.route('**/api/v1/sessions/hosted', (route) => route.fulfill({ json: { sessions: [] } }));
  }
  await page.route('**/api/v1/command', async (route: Route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    const type = String(body.type || '');
    if (type === 'generic_clis' && setup.terminals) {
      if (setup.terminalsDelay) await new Promise((done) => setTimeout(done, setup.terminalsDelay));
      return route.fulfill({ json: { type, clis: setup.terminals.map((t) => ({ ...t, installed: true })) } });
    }
    if (type === 'generic_clis' && !installed) return route.fulfill({ json: { type, clis: [] } });
    if (type === 'project_trust_get' || type === 'project_trust') return route.fulfill({ json: { type: 'project_trust', level: 'ask', projects: [] } });
    if (type === 'repo_sources') return route.fulfill({ json: { type, providers: [{ provider: 'github', name: 'GitHub', via: 'connection' }] } });
    if (type === 'repo_list') {
      const query = String(body.query || '');
      return route.fulfill({ json: { type, provider: 'github', items: REPOS.filter((r) => r.full_name.includes(query)), page: 1, has_more: false, owners: ['acme', 'me'] } });
    }
    if (type === 'repo_branches') return route.fulfill({ json: { type, branches: ['main', 'develop'], default_branch: 'main' } });
    return route.fallback();
  });
  await page.route('**/api/v1/sessions/launch', (route) => {
    seen.launches.push(route.request().postDataJSON());
    return route.fulfill({ status: 422, json: { ok: false, message: 'The agent stopped before it started' } });
  });
  return seen;
}

const folderChip = (page: Page) => page.getByRole('button', { name: /^Folder: / });
const optionsButton = (page: Page) => page.locator('.home .composer .bar').getByRole('button', { name: /^Options/ });

async function box(locator: Locator) {
  const b = await locator.boundingBox();
  if (!b) throw new Error('not on screen');
  return b;
}

for (const [width, height] of [[1440, 900], [390, 844]] as const) {
  test.describe(`at ${width} px`, () => {
    test.beforeEach(async ({ page }) => { await page.setViewportSize({ width, height }); });

    test('a returning person sends in one step, in the last folder with the last agent', async ({ page, openApp }) => {
      const seen = await world(page);
      await openApp('#/home');
      await expect(folderChip(page)).toHaveAccessibleName('Folder: site on This computer');
      await expect(page.locator('.home .composer .bar .model-btn').first()).toContainText('Codex');
      // Nothing else stands between the greeting and the box.
      for (const gone of [page.getByRole('radiogroup', { name: 'Start from' }), page.getByRole('combobox', { name: 'Compare with another agent' }), page.getByRole('checkbox', { name: 'Isolate in worktree' }), page.getByRole('listbox', { name: /repositories/ })]) {
        await expect(gone).toHaveCount(0);
      }
      await page.locator('#composer-input').fill('Fix the flaky test');
      await page.keyboard.press('Enter');
      await expect.poll(() => seen.launches.length).toBe(1);
      expect(seen.launches[0]).toMatchObject({ agent: 'codex', repo_path: SITE, worktree: false });

      // A launch that fails says so right by the box, and keeps the message.
      const alert = page.locator('.home .composer-wrap > [role="alert"]');
      await expect(alert).toContainText('The agent stopped before it started');
      const [a, c] = [await box(alert), await box(page.locator('.home .composer'))];
      expect(c.y - (a.y + a.height)).toBeGreaterThanOrEqual(0);
      expect(c.y - (a.y + a.height)).toBeLessThanOrEqual(16);
      await expect(page.locator('#composer-input')).toHaveValue('Fix the flaky test');
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
      if (width < 900) for (const control of [folderChip(page), optionsButton(page), page.getByRole('button', { name: 'Send' })]) expect((await box(control)).height).toBeGreaterThanOrEqual(44);
    });

    test('Options next to Send holds Compare with and Isolate in worktree', async ({ page, openApp }) => {
      const seen = await world(page);
      await openApp('#/home');
      const options = optionsButton(page);
      const [o, s] = [await box(options), await box(page.getByRole('button', { name: 'Send' }))];
      expect(s.x - (o.x + o.width)).toBeLessThanOrEqual(56);
      expect(Math.abs((o.y + o.height / 2) - (s.y + s.height / 2))).toBeLessThanOrEqual(4);
      await expect(options).toHaveAttribute('aria-expanded', 'false');
      await options.click();
      const menu = page.getByRole('dialog', { name: 'Options' });
      await expect(menu.getByRole('combobox', { name: 'Compare with another agent' })).toBeVisible();
      const isolate = menu.getByRole('checkbox', { name: 'Isolate in worktree' });
      await isolate.check();
      await page.keyboard.press('Escape');
      await expect(menu).toHaveCount(0);
      await expect(options).toBeFocused();
      await expect(options).toHaveAccessibleName(/Isolate in worktree/);
      await page.locator('#composer-input').fill('Try it in a worktree');
      await page.keyboard.press('Enter');
      await expect.poll(() => seen.launches.length).toBe(1);
      expect(seen.launches[0]).toMatchObject({ worktree: true });
    });

    test('Repository opens a picker with at most five recent repositories and a search', async ({ page, openApp }) => {
      await world(page);
      await openApp('#/home');
      const chip = folderChip(page);
      await chip.click();
      await page.getByRole('menuitem', { name: 'Start from a repository...' }).click();
      const dialog = page.getByRole('dialog', { name: 'Start from a repository' });
      await expect(dialog).toBeVisible();
      // Where the repository is, the account and Refresh sit in the picker's header.
      await expect(dialog.getByRole('radiogroup', { name: 'Where the repository is' }).getByRole('radio', { name: 'Clone URL' })).toBeVisible();
      await expect(dialog.getByRole('combobox', { name: 'Account or organization' })).toBeVisible();
      await expect(dialog.getByRole('button', { name: 'Refresh' })).toBeVisible();
      const list = dialog.getByRole('listbox', { name: 'Recent GitHub repositories' });
      await expect(list.getByRole('option')).toHaveCount(5);
      await expect(list.getByRole('option').first()).toContainText('acme/repo-1');
      await dialog.getByRole('searchbox', { name: 'Search GitHub repositories' }).fill('repo-9');
      const found = dialog.getByRole('listbox', { name: 'GitHub repositories' });
      await expect(found.getByRole('option')).toHaveCount(1);
      await found.getByRole('option', { name: /acme\/repo-9/ }).click();
      await expect(dialog.getByRole('combobox', { name: 'Branch' })).toContainText('Default branch (main)');
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
      await dialog.getByRole('button', { name: 'Use repository' }).click();
      await expect(dialog).toHaveCount(0);
      await expect(page.getByRole('button', { name: /^Repository: acme\/repo-9/ })).toBeFocused();

      // Escape closes the picker without a choice and puts focus back where it was.
      await page.getByRole('button', { name: /^Repository: / }).click();
      await page.getByRole('menuitemradio', { name: 'site' }).click();
      await expect(folderChip(page)).toHaveAccessibleName('Folder: site on This computer');
      await folderChip(page).click();
      await page.getByRole('menuitem', { name: 'Start from a repository...' }).click();
      await expect(dialog).toBeVisible();
      await page.keyboard.press('Escape');
      await expect(dialog).toHaveCount(0);
      await expect(folderChip(page)).toBeFocused();
    });
  });
}

// A chat Noyce runs (as the phone lists it: managed, and so never a Continue here candidate) and a
// terminal chat Continue here can move in (as the desktop lists it) are both offered.
for (const [what, chat] of [['a chat Noyce runs', { managed: true, can_continue_here: false }], ['a terminal chat it can move in', { managed: false, can_continue_here: true }]] as const) {
  test(`Continue shows ${what}, on one line`, async ({ page, openApp }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await world(page, { chat });
    await openApp('#/home');
    const resume = page.getByRole('button', { name: /^Continue "/ });
    await expect(resume).toBeVisible();
    const line = await resume.evaluate((el) => parseFloat(getComputedStyle(el.querySelector('.t') ?? el).lineHeight) || 20);
    expect((await box(resume)).height).toBeLessThanOrEqual(Math.max(44, line * 1.5 + 16));
  });
}

for (const [what, chat] of [
  ['only chats Noyce cannot continue', { managed: false, can_continue_here: false }],
  ['only outside chats it has not checked', { managed: false, can_continue_here: undefined }],
  ['no chats', null],
] as const) {
  test(`Continue is not shown with ${what}`, async ({ page, openApp }) => {
    await world(page, { chat });
    const listed = page.waitForResponse(/\/api\/v1\/sessions\?page=1/);
    await openApp('#/home');
    await expect(page.locator('.home .composer')).toBeVisible();
    // Only once the chat list is in: its chats are in the sidebar, or the empty list has rendered.
    await listed;
    if (chat) await expect(page.locator('.chat-row').first()).toBeVisible();
    else await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    await expect(page.getByRole('button', { name: /^Continue "/ })).toHaveCount(0);
  });
}

test('a catalog that lists only agents not installed is not read as no agent when the desktop found one (#719)', async ({ page, openApp }) => {
  // A profile that turns off the installed agents leaves only missing ones in the list; the
  // desktop still found an agent here, so the box stays and no setup card shows.
  await world(page, { installed: false, agentFound: true });
  await openApp('#/home');
  await expect(page.locator('#composer-input')).toBeVisible();
  await page.waitForTimeout(1500);
  await expect(page.getByRole('region', { name: 'Set up an agent' })).toHaveCount(0);
});

test('the agent menu names the agents not installed here, with their install commands', async ({ page, openApp }) => {
  await world(page, { only: ['claude'] });
  await openApp('#/home');
  await expect(page.locator('.home .composer .bar .model-btn').first()).toContainText('Claude Code');
  await page.locator('.home .composer .bar > button[aria-haspopup="menu"]').first().click();
  const menu = page.getByRole('menu', { name: 'Agent' });
  const more = menu.getByRole('menuitem', { name: /^More agents: install .*Codex/ });
  await expect(more).toHaveAttribute('aria-expanded', 'false');
  await more.click();
  await expect(more).toHaveAttribute('aria-expanded', 'true');
  await expect(menu.getByText('npm install -g @openai/codex')).toBeVisible();
  await expect(menu.getByRole('menuitem', { name: /^Copy the .*Codex install command$/ })).toBeVisible();
  // The same next step as the setup card, which describes Refresh.
  await expect(menu.getByRole('menuitem', { name: 'Refresh' })).toHaveAccessibleDescription('Select Install to run a command from here, or run it in a terminal, then refresh.');
});

for (const [width, height] of [[1440, 900], [390, 844]] as const) {
  test(`every install command, its Copy and Refresh are in full view and reached with the arrow keys at ${width} px (#719)`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height });
    await world(page, { only: ['claude'], terminals: [{ id: 'gemini', name: 'Gemini CLI', binary: 'gemini' }], terminalsDelay: 3000 });
    await openApp('#/home');
    await expect(page.locator('.home .composer .bar .model-btn').first()).toContainText('Claude Code');
    await page.locator('.home .composer .bar > button[aria-haspopup="menu"]').first().click();
    const menu = page.getByRole('menu', { name: 'Agent' });
    const more = menu.getByRole('menuitem', { name: /^More agents: install / });
    // The terminal agents above it come with a slower answer of their own. It shows up after them, so nothing moves it.
    await expect(more).toBeVisible();
    expect(await menu.getByRole('menuitemradio', { name: 'Gemini CLI' }).count()).toBe(1);
    await more.click();
    const copies = menu.getByRole('menuitem', { name: /^Copy the .* install command$/ });
    await expect(copies.first()).toBeVisible();
    const refresh = menu.getByRole('menuitem', { name: 'Refresh' });
    // Down from More agents reaches each Copy and its Install, then Refresh, then Limits.
    await more.focus();
    const reached: string[] = [];
    for (let i = 0; i < 8; i++) {
      await page.keyboard.press('ArrowDown');
      reached.push(await page.evaluate(() => document.activeElement?.getAttribute('aria-label') || document.activeElement?.textContent?.trim() || ''));
    }
    const names = await copies.evaluateAll((all) => all.map((b) => b.getAttribute('aria-label') ?? ''));
    expect(names.length).toBeGreaterThan(0);
    const inOrder = names.flatMap((name) => [name, name.replace(/^Copy the (.*) install command$/, 'Install $1')]);
    expect(reached.slice(0, inOrder.length + 1)).toEqual([...inOrder, 'Refresh']);
    // Nothing in the panel is cut off: each command sits on one line with its Copy and Install, inside the
    // popup (on a phone, the sheet), which scrolls.
    const m = await box(page.locator('.menu.agent-menu'));
    expect(m.y).toBeGreaterThanOrEqual(0);
    expect(m.y + m.height).toBeLessThanOrEqual(height);
    for (const line of await menu.locator('.install-line').all()) {
      await line.scrollIntoViewIfNeeded();
      const c = await box(line.locator('code'));
      const buttons = await line.getByRole('menuitem').all();
      expect(buttons).toHaveLength(2);
      for (const button of buttons) {
        const b = await box(button);
        expect(b.x + b.width).toBeLessThanOrEqual(m.x + m.width);
        expect(b.x).toBeGreaterThanOrEqual(c.x + c.width - 1);
        expect(b.y).toBeLessThan(c.y + c.height);
        expect(b.y + b.height).toBeGreaterThan(c.y);
      }
    }
    await refresh.scrollIntoViewIfNeeded();
    const r = await box(refresh);
    expect(r.y).toBeGreaterThanOrEqual(m.y);
    expect(r.y + r.height).toBeLessThanOrEqual(m.y + m.height);
    // Only menu items, groups and separators sit in the menu (axe: aria-required-children).
    await page.waitForTimeout(300);
    const axe = await new AxeBuilder({ page }).include('.agent-menu').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
    expect(axe.violations).toEqual([]);
  });
}

for (const [width, height] of [[1440, 900], [390, 844]] as const) {
  test(`a double-click on More agents opens it once and refreshes nothing at ${width} px (#719)`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height });
    await world(page, { only: ['claude'] });
    const refreshes: string[] = [];
    page.on('request', (r) => { if (r.url().includes('/api/v1/model-catalog') && r.url().includes('refresh=true')) refreshes.push(r.url()); });
    await openApp('#/home');
    await expect(page.locator('.home .composer .bar .model-btn').first()).toContainText('Claude Code');
    await page.locator('.home .composer .bar > button[aria-haspopup="menu"]').first().click();
    const more = page.getByRole('menu', { name: 'Agent' }).getByRole('menuitem', { name: /^More agents: install / });
    const at = await box(more);
    // The menu grows upward as it opens, so the second click lands on another row.
    await page.mouse.dblclick(at.x + at.width - 12, at.y + at.height / 2);
    await expect(more).toHaveAttribute('aria-expanded', 'true');
    await page.waitForTimeout(500);
    expect(refreshes).toEqual([]);
  });
}

test('Compare with offers only the agents that can start here, terminal agents included', async ({ page, openApp }) => {
  await world(page, { only: ['claude'], terminals: [{ id: 'opencode', name: 'OpenCode', binary: 'opencode' }] });
  await openApp('#/home');
  // Codex is not installed: the new chat moves to Claude Code, which is.
  await expect(page.locator('.home .composer .bar .model-btn').first()).toContainText('Claude Code');
  await optionsButton(page).click();
  await page.getByRole('combobox', { name: 'Compare with another agent' }).click();
  const offered = (await page.getByRole('option').allInnerTexts()).map((t) => t.trim());
  expect(offered).toEqual(['Off', 'OpenCode']);
});

test('a terminal agent still being looked for never flashes the setup card', async ({ page, openApp }) => {
  await page.addInitScript(() => {
    new MutationObserver(() => { if (document.querySelector('.agent-setup')) (window as unknown as { setupSeen: boolean }).setupSeen = true; })
      .observe(document, { childList: true, subtree: true });
  });
  await world(page, { only: [], terminals: [{ id: 'opencode', name: 'OpenCode', binary: 'opencode' }], terminalsDelay: 2000 });
  await openApp('#/home');
  await page.waitForResponse((r) => r.url().includes('/api/v1/command') && r.request().postDataJSON()?.type === 'generic_clis', { timeout: 10000 });
  await expect(page.locator('#composer-input')).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as { setupSeen?: boolean }).setupSeen ?? false)).toBe(false);
});

for (const width of [1440, 390]) {
  test(`with no agent CLI one setup card replaces the controls at ${width} px`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height: 844 });
    await world(page, { installed: false });
    await openApp('#/home');
    const card = page.getByRole('region', { name: 'Set up an agent' });
    await expect(card).toBeVisible({ timeout: 30000 });
    await expect(card).toContainText('No agent CLI found on this computer. Install Claude Code, Codex, Antigravity or OpenCode.');
    // The step after an install is said in the same words as under More agents in the Agent menu.
    await expect(card).toContainText('Select Install to run a command from here, or run it in a terminal, then refresh.');
    await expect(card.getByText('npm install -g @openai/codex')).toBeVisible();
    await expect(page.locator('#composer-input')).toHaveCount(0);
    await expect(optionsButton(page)).toHaveCount(0);
    const refreshed = page.waitForResponse((r) => r.url().includes('/api/v1/model-catalog') && r.url().includes('refresh=true'));
    await card.getByRole('button', { name: 'Refresh' }).click();
    await refreshed;
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
  });
}

test('in a short window the Folder menu opens past the panel up to the title bar', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 480 });
  await world(page);
  await page.route('**/api/v1/projects?**', (route) => route.fulfill({ json: Array.from({ length: 12 }, (_, i) => ({ id: `p${i}`, name: `project-${i}`, repo_root: `/work/p${i}`, last_active: new Date().toISOString(), archived: false, place: { kind: 'local' } })) }));
  await openApp('#/home');
  await folderChip(page).click();
  const menu = page.getByRole('menu', { name: 'Folder' });
  await expect(menu).toBeVisible();
  await page.locator('.menu.folder-menu-pop').evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  const [m, bar, composer] = await Promise.all([box(page.locator('.menu.folder-menu-pop')), box(page.locator('.titlebar')), box(page.locator('.home .composer'))]);
  // Up to the title bar with its 8px gap, not cut lower down, and never over the window controls.
  expect(m.y - (bar.y + bar.height)).toBeLessThanOrEqual(9);
  expect(m.y).toBeGreaterThanOrEqual(bar.y + bar.height);
  expect(m.height).toBeGreaterThanOrEqual(180);
  // The box stays whole in the window.
  expect(composer.y + composer.height).toBeLessThanOrEqual(480);
});
