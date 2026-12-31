// Issue #711: a new chat runs where its folder lives. The target (This computer, a WSL distro or an
// SSH machine) follows the folder, the folder list follows the target, and the two never disagree.
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
// Tests here use the new chat's message box, which shows only with an agent installed (fixtures.ts).
test.use({ claudeInstalled: true });

const APP_JS = process.env.NOYCE_E2E_APP_JS || path.resolve(__dirname, '../../crates/daemon/src/app-ui.js');
const UBUNTU = '\\\\wsl.localhost\\Ubuntu-22.04\\home\\a\\shop';
const DEBIAN = '\\\\wsl$\\Debian\\srv\\billing';
const LOCAL = process.platform === 'win32' ? 'C:\\work\\site' : '/work/site';
const ago = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();

type Row = { id: string; name: string; repo_root: string; last_active: string; archived: boolean; place: unknown };
const row = (id: string, repo_root: string, hours: number, place: unknown): Row => ({ id, name: id, repo_root, last_active: ago(hours), archived: false, place });
const site = (hours: number) => row('site', LOCAL, hours, { kind: 'local' });
const shop = (hours: number) => row('shop', UBUNTU, hours, { kind: 'wsl', distro: 'Ubuntu-22.04' });
const billing = (hours: number) => row('billing', DEBIAN, hours, { kind: 'wsl', distro: 'Debian' });
const ssh = (id: string, machine: string, folder: string, hours: number) => ({
  ...row(folder.split('/').pop() as string, '', hours, { kind: 'ssh', machine_id: id, machine, folder, workspace: `ssh://ubuntu@${id}${folder}` }),
  id: `${id}:${folder}`,
});

interface World {
  projects: Row[];
  distros?: { name: string; label: string; running?: boolean }[];
  machines?: { id: string; name: string; blocked?: boolean }[];
  /** How long the machine list takes to answer, in ms. */
  machinesDelay?: number;
}

async function world(page: Page, setup: World) {
  const seen = { launches: [] as Record<string, unknown>[], sshLaunches: [] as Record<string, unknown>[], projectReads: 0 };
  await page.route('**/app/app.js', (route) => route.fulfill({ path: APP_JS, contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
  await page.route('**/api/v1/projects?**', (route) => {
    seen.projectReads += 1;
    return route.fulfill({ json: setup.projects });
  });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON?.() ?? {};
    if (body.type === 'wsl_distros') return route.fulfill({ json: { type: 'wsl_distros', distros: setup.distros ?? [] } });
    if (body.type === 'ssh_targets') {
      if (setup.machinesDelay) await new Promise((done) => setTimeout(done, setup.machinesDelay));
      const machines = setup.machines ?? [];
      return route.fulfill({ json: {
        type: 'ssh_targets', tunnels: [], sessions: [],
        targets: machines.map((m) => ({ id: m.id, name: m.name, host: `${m.id}.example`, user: 'ubuntu', cwd: '~' })),
        checks: Object.fromEntries(machines.map((m) => [m.id, {
          reachable: !m.blocked, checked_at: new Date().toISOString(), git: true, folder: '/home/ubuntu', folder_exists: true, git_repo: true, tmux: '/usr/bin/tmux',
          agents: [{ id: 'claude', path: '/home/ubuntu/.local/bin/claude' }, { id: 'codex', path: '/home/ubuntu/.local/bin/codex' }],
        }])),
        // What the daemon decides from that check (ssh_remote.rs launch_view).
        launch: Object.fromEntries(machines.map((m) => [m.id, m.blocked
          ? { agents: [], blocked: 'Offline at the last Test. Press Test in Settings, Machines once it is back.' }
          : { agents: ['claude-code', 'codex'], blocked: null }])),
      } });
    }
    if (body.type === 'project_trust_get' || body.type === 'project_trust') return route.fulfill({ json: { type: 'project_trust', level: 'ask', projects: [] } });
    if (body.type === 'ssh_launch') {
      seen.sshLaunches.push(body);
      return route.fulfill({ json: { type: 'error', code: 'test', message: 'stopped here by the test' } });
    }
    return route.fallback();
  });
  await page.route('**/api/v1/sessions/launch', (route) => {
    seen.launches.push(route.request().postDataJSON());
    return route.fulfill({ status: 422, json: { ok: false, message: 'stopped here by the test' } });
  });
  return seen;
}

// One chip (issue #709) names the folder and, in its accessible name, where it runs.
const folderChip = (page: Page) => page.getByRole('button', { name: /^Folder: / });
const runsOn = (page: Page, label: string) => expect(folderChip(page)).toHaveAccessibleName(new RegExp(` on ${label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`));

async function send(page: Page) {
  await page.locator('#composer-input').fill('hello');
  await page.keyboard.press('Enter');
}

async function folderMenu(page: Page): Promise<string[]> {
  await folderChip(page).click();
  await expect(page.getByRole('menu', { name: 'Folder' }).getByRole('menuitemradio', { name: 'This computer' })).toBeVisible();
  const items = page.getByRole('group', { name: 'Folders' }).getByRole('menuitemradio');
  const names = (await items.allInnerTexts()).map((t) => t.trim()).filter(Boolean);
  await page.keyboard.press('Escape');
  return names;
}

async function runOn(page: Page, label: string) {
  await folderChip(page).click();
  await page.getByRole('menuitemradio', { name: label }).click();
}

test('the last project in WSL starts the new chat in that distro', async ({ page, openApp }) => {
  const seen = await world(page, { projects: [shop(1), site(5)], distros: [{ name: 'Ubuntu-22.04', label: 'WSL: Ubuntu-22.04', running: true }] });
  await openApp('#/home');
  await runsOn(page, 'WSL: Ubuntu-22.04');
  await expect(folderChip(page)).toContainText('shop');
  await expect(page.locator('.home')).not.toContainText('is not running');
  expect(await folderMenu(page)).toEqual(['shop']);
  await send(page);
  await expect.poll(() => seen.launches.length).toBe(1);
  expect(seen.launches[0].repo_path).toBe(UBUNTU);
});

test('on This computer the folder list holds only this computer\'s folders', async ({ page, openApp }) => {
  await world(page, {
    projects: [site(1), shop(2), ssh('vm1', 'oracle-vm', '/home/ubuntu/api', 3)],
    distros: [{ name: 'Ubuntu-22.04', label: 'WSL: Ubuntu-22.04', running: true }],
    machines: [{ id: 'vm1', name: 'oracle-vm' }],
  });
  await openApp('#/home');
  await runsOn(page, 'This computer');
  await expect(folderChip(page)).toContainText('site');
  expect(await folderMenu(page)).toEqual(['site']);
});

test('the last chat on an SSH machine starts the new chat on that machine, in its folder', async ({ page, openApp }) => {
  const seen = await world(page, {
    projects: [ssh('vm1', 'oracle-vm', '/home/ubuntu/api', 1), ssh('vm1', 'oracle-vm', '/home/ubuntu/web', 2), ssh('t2', 'devbox', '/srv/other', 3), site(4)],
    machines: [{ id: 'vm1', name: 'oracle-vm' }, { id: 't2', name: 'devbox' }],
  });
  await openApp('#/home');
  await runsOn(page, 'oracle-vm');
  await expect(folderChip(page)).toContainText('api');
  // Only that machine's folders, newest first, and a note that does not contradict them.
  expect(await folderMenu(page)).toEqual(['api', 'web']);
  await folderChip(page).click();
  await expect(page.getByRole('group', { name: 'Folders' })).toContainText('Folders on oracle-vm that chats used before. For another folder there, change the machine\'s folder in Settings, Machines.');
  await page.keyboard.press('Escape');
  await send(page);
  await expect.poll(() => seen.sshLaunches.length).toBe(1);
  expect(seen.sshLaunches[0]).toMatchObject({ target_id: 'vm1', folder: '/home/ubuntu/api' });
  expect(seen.launches).toEqual([]);
});

test('choosing another machine brings its own folder; choosing This computer brings a local one', async ({ page, openApp }) => {
  await world(page, {
    projects: [ssh('vm1', 'oracle-vm', '/home/ubuntu/api', 1), ssh('t2', 'devbox', '/srv/other', 2), site(3)],
    machines: [{ id: 'vm1', name: 'oracle-vm' }, { id: 't2', name: 'devbox' }],
  });
  await openApp('#/home');
  await expect(folderChip(page)).toContainText('api');
  await runOn(page, 'devbox');
  await expect(folderChip(page)).toContainText('other');
  expect(await folderMenu(page)).toEqual(['other']);
  await runOn(page, 'This computer');
  await expect(folderChip(page)).toContainText('site');
});

test('a stopped distro keeps the folder and the distro, and says it starts on send', async ({ page, openApp }) => {
  const seen = await world(page, { projects: [shop(1), site(5)], distros: [{ name: 'Ubuntu-22.04', label: 'WSL: Ubuntu-22.04', running: false }] });
  await openApp('#/home');
  await runsOn(page, 'WSL: Ubuntu-22.04');
  await expect(folderChip(page)).toContainText('shop');
  await expect(page.locator('.home')).toContainText('WSL: Ubuntu-22.04 is not running. Noyce starts it when you send.');
  await send(page);
  await expect.poll(() => seen.launches.length).toBe(1);
  expect(seen.launches[0].repo_path).toBe(UBUNTU);
});

test('a distro that is not registered falls back to the newest folder on This computer', async ({ page, openApp }) => {
  const seen = await world(page, { projects: [shop(1), site(5)], distros: [] });
  await openApp('#/home');
  await runsOn(page, 'This computer');
  await expect(folderChip(page)).toContainText('site');
  await send(page);
  await expect.poll(() => seen.launches.length).toBe(1);
  expect(seen.launches[0].repo_path).toBe(LOCAL);
});

test('a distro that is not registered, with no folder on This computer, asks for one', async ({ page, openApp }) => {
  const seen = await world(page, { projects: [shop(1)], distros: [] });
  await openApp('#/home');
  await runsOn(page, 'This computer');
  await expect(folderChip(page)).toContainText('Choose a folder');
  await send(page);
  await expect(page.locator('.home .error')).toContainText('Choose a folder for the new chat first.');
  expect(seen.launches).toEqual([]);
});

test('a removed or blocked machine falls back to the newest folder on This computer', async ({ page, openApp }) => {
  await world(page, { projects: [ssh('gone', 'old-vm', '/home/ubuntu/api', 1), site(5)], machines: [{ id: 't2', name: 'devbox' }] });
  await openApp('#/home');
  await runsOn(page, 'This computer');
  await expect(folderChip(page)).toContainText('site');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
  await world(page, { projects: [ssh('t2', 'devbox', '/home/ubuntu/api', 1), site(5)], machines: [{ id: 't2', name: 'devbox', blocked: true }] });
  await openApp('#/home');
  await runsOn(page, 'This computer');
  await expect(folderChip(page)).toContainText('site');
});

// Issue #719: only the automatic pick gives way. A place the person asked for stays, says why it
// cannot take a chat in words above the box, and nothing is sent anywhere else.
test('a new chat asked for in a project on a machine that cannot take one stays there and says why', async ({ page, openApp }) => {
  const seen = await world(page, { projects: [ssh('t2', 'devbox', '/home/ubuntu/api', 1), site(5)], machines: [{ id: 't2', name: 'devbox', blocked: true }] });
  await openApp('#/home');
  await runsOn(page, 'This computer');
  await page.keyboard.press('Control+p');
  const quickOpen = page.getByRole('dialog', { name: 'Quick open' });
  await quickOpen.getByRole('textbox', { name: 'Quick open' }).fill('api');
  await quickOpen.getByRole('option', { name: /api/ }).first().click();
  await runsOn(page, 'devbox');
  await expect(folderChip(page)).toContainText('api');
  await expect(page.locator('.home .notice[role="status"]')).toContainText('New chats cannot start on devbox now. Offline at the last Test.');
  await send(page);
  await expect(page.getByRole('button', { name: 'Send' })).toBeDisabled();
  // The disabled Send says why, for a screen reader too.
  await expect(page.getByRole('button', { name: 'Send' })).toHaveAccessibleDescription(/^New chats cannot start on devbox now\. Offline at the last Test\./);
  await page.waitForTimeout(500);
  expect(seen.sshLaunches).toEqual([]);
  expect(seen.launches).toEqual([]);
});

test('an old link to a folder in a distro that is not registered keeps it and says why', async ({ page, openApp }) => {
  // The desktop names the link's place (folder_place); the console reads nothing out of the path.
  const seen = await world(page, { projects: [site(5)], distros: [] });
  await openApp(`#chat?folder=${encodeURIComponent(UBUNTU)}`);
  await runsOn(page, 'WSL: Ubuntu-22.04');
  await expect(folderChip(page)).toContainText('shop');
  await expect(page.locator('.home .notice[role="status"]')).toContainText('New chats cannot start in WSL: Ubuntu-22.04: that distribution is not installed on this computer, or WSL is off.');
  await send(page);
  await expect(page.getByRole('button', { name: 'Send' })).toHaveAccessibleDescription(/^New chats cannot start in WSL: Ubuntu-22.04/);
  await page.waitForTimeout(500);
  expect(seen.launches).toEqual([]);
});

test('an SSH machine whose list is still loading never shows the setup card', async ({ page, openApp }) => {
  // Records whether the "Set up an agent" card was ever on screen.
  await page.addInitScript(() => {
    new MutationObserver(() => { if (document.querySelector('.agent-setup')) (window as unknown as { setupSeen: boolean }).setupSeen = true; })
      .observe(document, { childList: true, subtree: true });
  });
  await world(page, { projects: [ssh('vm1', 'oracle-vm', '/home/ubuntu/api', 1), site(5)], machines: [{ id: 'vm1', name: 'oracle-vm' }], machinesDelay: 2500 });
  await openApp('#/home');
  await runsOn(page, 'oracle-vm');
  await expect(folderChip(page)).toContainText('api');
  await page.waitForResponse((r) => r.url().includes('/api/v1/command') && r.request().postDataJSON()?.type === 'ssh_targets', { timeout: 10000 });
  await expect(page.locator('#composer-input')).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as { setupSeen?: boolean }).setupSeen ?? false)).toBe(false);
});

const many = () => [
  ...Array.from({ length: 8 }, (_, i) => row(`site-${i + 1}`, `${LOCAL}-${i + 1}`, i + 1, { kind: 'local' })),
];
const fourMachines = [{ id: 'vm1', name: 'oracle-vm' }, { id: 't2', name: 'devbox' }, { id: 't3', name: 'build-box' }, { id: 't4', name: 'gpu-box', blocked: true }];

for (const [width, height] of [[1280, 720], [1440, 900], [375, 740]] as const) {
  test(`with 8 folders and 4 machines the folder menu fits the window and scrolls at ${width}x${height}`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height });
    await world(page, { projects: many(), machines: fourMachines, distros: [{ name: 'Ubuntu-22.04', label: 'WSL: Ubuntu-22.04', running: true }] });
    await openApp('#/home');
    await expect(folderChip(page)).toContainText('site-1');
    await folderChip(page).click();
    const menu = page.getByRole('menu', { name: 'Folder' });
    await expect(menu.getByRole('menuitemradio', { name: 'gpu-box' })).toHaveCount(1);
    // The popup (on a phone, the sheet) holds the menu under its title and scrolls.
    const pop = page.locator('.menu.folder-menu-pop');
    const box = await pop.boundingBox();
    if (!box) throw new Error('no menu');
    expect(box.y).toBeGreaterThanOrEqual(0);
    expect(box.y + box.height).toBeLessThanOrEqual(height);
    // Every row can be reached: the menu scrolls inside, from its header to the last machine.
    const radio = (name: string | RegExp) => menu.getByRole('menuitemradio', { name });
    for (const row of [pop.locator('.menu-head'), radio('site-1'), radio('site-8'), menu.getByRole('menuitem', { name: 'Browse folders...' }),
      menu.getByRole('menuitem', { name: 'Start from a repository...' }), radio('This computer'), radio(/gpu-box/)]) {
      await row.scrollIntoViewIfNeeded();
      const b = await row.boundingBox();
      if (!b) throw new Error('a row has no box');
      expect(b.y).toBeGreaterThanOrEqual(0);
      expect(b.y + b.height).toBeLessThanOrEqual(height);
      // Not cut off by the page around the box either: the row is what is under its own center.
      expect(await row.evaluate((el) => { const r = el.getBoundingClientRect(); return el.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); })).toBe(true);
    }
  });
}

test('the folder menu works from the keyboard: arrows move, Escape and Tab give focus back', async ({ page, openApp }) => {
  await world(page, { projects: [site(1), row('docs', `${LOCAL}-docs`, 2, { kind: 'local' })], machines: [{ id: 'vm1', name: 'oracle-vm' }] });
  await openApp('#/home');
  await expect(folderChip(page)).toContainText('site');
  await folderChip(page).focus();
  await page.keyboard.press('Enter');
  const menu = page.getByRole('menu', { name: 'Folder' });
  await expect(menu.getByRole('menuitemradio', { name: 'site' })).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(menu.getByRole('menuitemradio', { name: 'docs' })).toBeFocused();
  await expect(menu.getByRole('menuitemradio', { name: 'oracle-vm' })).toBeVisible();
  await page.keyboard.press('End');
  await expect(menu.getByRole('menuitemradio', { name: 'oracle-vm' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(folderChip(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(menu.getByRole('menuitemradio', { name: 'site' })).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(menu).toHaveCount(0);
  await expect(page.locator('#composer-input')).toBeFocused();
  // Choosing with the keyboard closes the menu and keeps focus on the chip.
  await folderChip(page).focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(menu).toHaveCount(0);
  await expect(folderChip(page)).toContainText('docs');
  await expect(folderChip(page)).toBeFocused();
});

test('Browse folders keeps focus in its dialog and gives it back to the chip', async ({ page, openApp }) => {
  await world(page, { projects: [site(1)] });
  await openApp('#/home');
  await expect(folderChip(page)).toContainText('site');
  await folderChip(page).focus();
  await page.keyboard.press('Enter');
  await page.getByRole('menuitem', { name: 'Browse folders...' }).press('Enter');
  const dialog = page.getByRole('dialog', { name: 'Choose a folder' });
  await expect(dialog).toBeVisible();
  const inDialog = () => page.evaluate(() => Boolean(document.activeElement?.closest('[role="dialog"]')));
  await expect.poll(inDialog).toBe(true);
  for (let i = 0; i < 12; i += 1) {
    await page.keyboard.press(i % 2 ? 'Shift+Tab' : 'Tab');
    await page.keyboard.press('Tab');
    expect(await inDialog()).toBe(true);
  }
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(folderChip(page)).toBeFocused();
});

test('the agent menu works from the keyboard and gives focus back', async ({ page, openApp }) => {
  await world(page, { projects: [site(1)] });
  await openApp('#/home');
  const button = page.locator('.home .composer .bar .model-btn').first();
  await expect(button).toBeVisible();
  await button.focus();
  await page.keyboard.press('Enter');
  const menu = page.getByRole('menu', { name: 'Agent' });
  await expect(menu.locator('[role^="menuitem"][aria-checked="true"]').first()).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(menu.locator('[role^="menuitem"]:focus')).toHaveCount(1);
  await page.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(button).toBeFocused();
});

for (const moved of [false, true]) test(`the agent menu opened before the agents are known ${moved ? 'leaves the focus where the person put it' : 'moves the focus to the chosen one when it comes'}`, async ({ page, openApp }) => {
  await world(page, { projects: [site(1)] });
  let answer = () => {};
  const asked = new Promise<void>((done) => { answer = done; });
  await page.route(/\/api\/v1\/(?!changes)/, async (route) => { await asked; await route.fallback(); });
  await openApp('#/home');
  const button = page.locator('.home .composer .bar .model-btn').first();
  await button.focus();
  await page.keyboard.press('Enter');
  const menu = page.getByRole('menu', { name: 'Agent' });
  const chosen = menu.locator('[role^="menuitem"][aria-checked="true"]').first();
  const focused = menu.locator('[role^="menuitem"]:focus');
  await expect(focused).toHaveCount(1);
  await expect(chosen).toHaveCount(0);
  const message = page.locator('.home .composer textarea');
  if (moved) await message.focus();
  answer();
  await expect(chosen).toBeVisible();
  // The agents are all there before it is looked at.
  await expect(menu.getByRole('menuitemradio')).not.toHaveCount(1);
  await expect(moved ? message : chosen).toBeFocused();
});

test('switching the target clears a folder that lives elsewhere, and a project-list change never refills it', async ({ page, openApp, daemon }) => {
  const seen = await world(page, {
    projects: [site(1), shop(2), billing(3)],
    distros: [{ name: 'Ubuntu-22.04', label: 'WSL: Ubuntu-22.04', running: true }, { name: 'Debian', label: 'WSL: Debian', running: true }, { name: 'Alpine', label: 'WSL: Alpine', running: true }],
  });
  await openApp('#/home');
  await expect(folderChip(page)).toContainText('site');
  await runOn(page, 'WSL: Debian');
  await expect(folderChip(page)).toContainText('billing');
  await runOn(page, 'WSL: Alpine');
  await expect(folderChip(page)).toContainText('Choose a folder');
  // Any project change announces itself; the list is read again.
  const before = seen.projectReads;
  const res = await fetch(`${daemon.base}/api/v1/projects/site/archive`, {
    method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ archived: false }),
  });
  expect(res.ok).toBe(true);
  await expect.poll(() => seen.projectReads).toBeGreaterThan(before);
  await page.waitForTimeout(300);
  await runsOn(page, 'WSL: Alpine');
  await expect(folderChip(page)).toContainText('Choose a folder');
  await send(page);
  await expect(page.locator('.home .error')).toContainText('Choose a folder for the new chat first.');
  expect(seen.launches).toEqual([]);
});
