// Issue #711: a new chat runs where its folder lives. The target (This computer, a WSL distro or an
// SSH machine) follows the folder, the folder list follows the target, and the two never disagree.
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';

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
}

async function world(page: Page, setup: World) {
  const seen = { launches: [] as Record<string, unknown>[], sshLaunches: [] as Record<string, unknown>[], projectReads: 0 };
  await page.route('**/app/app.js', (route) => route.fulfill({ path: APP_JS, contentType: 'text/javascript' }));
  await page.route('**/api/v1/projects?**', (route) => {
    seen.projectReads += 1;
    return route.fulfill({ json: setup.projects });
  });
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON?.() ?? {};
    if (body.type === 'wsl_distros') return route.fulfill({ json: { type: 'wsl_distros', distros: setup.distros ?? [] } });
    if (body.type === 'ssh_targets') {
      const machines = setup.machines ?? [];
      return route.fulfill({ json: {
        type: 'ssh_targets', tunnels: [], sessions: [],
        targets: machines.map((m) => ({ id: m.id, name: m.name, host: `${m.id}.example`, user: 'ubuntu', cwd: '~' })),
        checks: Object.fromEntries(machines.map((m) => [m.id, {
          reachable: !m.blocked, checked_at: new Date().toISOString(), git: true, folder: '/home/ubuntu', folder_exists: true, git_repo: true, tmux: '/usr/bin/tmux',
          agents: [{ id: 'claude', path: '/home/ubuntu/.local/bin/claude' }, { id: 'codex', path: '/home/ubuntu/.local/bin/codex' }],
        }])),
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
  await openApp();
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
  await openApp();
  await runsOn(page, 'This computer');
  await expect(folderChip(page)).toContainText('site');
  expect(await folderMenu(page)).toEqual(['site']);
});

test('the last chat on an SSH machine starts the new chat on that machine, in its folder', async ({ page, openApp }) => {
  const seen = await world(page, {
    projects: [ssh('vm1', 'oracle-vm', '/home/ubuntu/api', 1), ssh('vm1', 'oracle-vm', '/home/ubuntu/web', 2), ssh('t2', 'devbox', '/srv/other', 3), site(4)],
    machines: [{ id: 'vm1', name: 'oracle-vm' }, { id: 't2', name: 'devbox' }],
  });
  await openApp();
  await runsOn(page, 'oracle-vm');
  await expect(folderChip(page)).toContainText('api');
  // Only that machine's folders, newest first.
  expect(await folderMenu(page)).toEqual(['api', 'web']);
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
  await openApp();
  await expect(folderChip(page)).toContainText('api');
  await runOn(page, 'devbox');
  await expect(folderChip(page)).toContainText('other');
  expect(await folderMenu(page)).toEqual(['other']);
  await runOn(page, 'This computer');
  await expect(folderChip(page)).toContainText('site');
});

test('a stopped distro keeps the folder and the distro, and says it starts on send', async ({ page, openApp }) => {
  const seen = await world(page, { projects: [shop(1), site(5)], distros: [{ name: 'Ubuntu-22.04', label: 'WSL: Ubuntu-22.04', running: false }] });
  await openApp();
  await runsOn(page, 'WSL: Ubuntu-22.04');
  await expect(folderChip(page)).toContainText('shop');
  await expect(page.locator('.home')).toContainText('WSL: Ubuntu-22.04 is not running. Noyce starts it when you send.');
  await send(page);
  await expect.poll(() => seen.launches.length).toBe(1);
  expect(seen.launches[0].repo_path).toBe(UBUNTU);
});

test('a distro that is not registered falls back to This computer with no folder', async ({ page, openApp }) => {
  const seen = await world(page, { projects: [shop(1), site(5)], distros: [] });
  await openApp();
  await runsOn(page, 'This computer');
  await expect(folderChip(page)).toContainText('Choose a folder');
  await send(page);
  await expect(page.locator('.home .error')).toContainText('Choose a folder for the new chat first.');
  expect(seen.launches).toEqual([]);
});

test('a removed or blocked machine falls back to This computer with no folder', async ({ page, openApp }) => {
  await world(page, { projects: [ssh('gone', 'old-vm', '/home/ubuntu/api', 1), site(5)], machines: [{ id: 't2', name: 'devbox' }] });
  await openApp();
  await runsOn(page, 'This computer');
  await expect(folderChip(page)).toContainText('Choose a folder');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
  await world(page, { projects: [ssh('t2', 'devbox', '/home/ubuntu/api', 1), site(5)], machines: [{ id: 't2', name: 'devbox', blocked: true }] });
  await openApp();
  await runsOn(page, 'This computer');
  await expect(folderChip(page)).toContainText('Choose a folder');
});

test('switching the target clears a folder that lives elsewhere, and a project-list change never refills it', async ({ page, openApp, daemon }) => {
  const seen = await world(page, {
    projects: [site(1), shop(2), billing(3)],
    distros: [{ name: 'Ubuntu-22.04', label: 'WSL: Ubuntu-22.04', running: true }, { name: 'Debian', label: 'WSL: Debian', running: true }, { name: 'Alpine', label: 'WSL: Alpine', running: true }],
  });
  await openApp();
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
