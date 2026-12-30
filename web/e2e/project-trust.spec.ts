import path from 'node:path';
import { test, expect } from './fixtures';
// Tests here use the new chat's message box, which shows only with an agent installed (fixtures.ts).
test.use({ claudeInstalled: true });

// Project trust against the real daemon: the project menu reads and saves the level through the
// command protocol, the chat header shows it, and the first chat in a new folder asks once.
test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

test('the project menu changes project trust, warns at Trust fully, and the choice sticks', async ({ page, openApp }) => {
  // Whether Antigravity's command sandbox works depends on this computer's kernel (CI's Ubuntu
  // blocks it, many desktops do not): pin the daemon's answer so the dialog shows it every time.
  const agyNote = 'Antigravity cannot use its command sandbox on this computer, so at Trust fully it still asks before every command it runs there, and a scheduled task stops at the first one until you answer.';
  await page.route('**/api/v1/command', async (route) => {
    const type = (route.request().postDataJSON() as { type?: string } | null)?.type;
    if (type !== 'project_trust' && type !== 'set_project_trust') return route.fallback();
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...(await response.json()), agy_sandbox: agyNote } });
  });
  await openApp('#/');
  const sidebar = page.getByRole('navigation', { name: 'Projects and chats' });
  const more = sidebar.getByRole('button', { name: /^More for / }).first();
  await more.click();
  await page.getByRole('menuitem', { name: 'Project trust...' }).click();

  const dialog = page.getByRole('dialog', { name: /^Project trust for / });
  const group = dialog.getByRole('radiogroup', { name: 'Project trust' });
  await expect(group.getByRole('radio', { name: /^Ask/ })).toBeChecked();
  await expect(dialog.getByText('Recommended', { exact: true })).toBeVisible();
  await expect(dialog.getByRole('note')).toHaveCount(0);

  await group.getByRole('radio', { name: /^Trust fully/ }).check();
  const notes = dialog.getByRole('note');
  await expect(notes).toHaveCount(2);
  await expect(notes.first()).toContainText('can affect this computer, not just this project');
  await expect(notes.last()).toHaveText(agyNote);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toBeHidden();

  await more.click();
  await page.getByRole('menuitem', { name: 'Project trust...' }).click();
  await expect(page.getByRole('dialog').getByRole('radio', { name: /^Trust fully/ })).toBeChecked();
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();

  // The chat header shows the level and opens the same setting.
  await sidebar.locator('.chat-row').first().click();
  const shield = page.getByRole('button', { name: /^Trusted: fully\. Change project trust/ });
  await expect(shield).toBeVisible();
  await shield.click();
  await expect(page.getByRole('dialog', { name: /^Project trust for / })).toBeVisible();
});

test('the message box marks every level that lets agents go on without asking, and says so', async ({ page, openApp }) => {
  let level = 'ask';
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const session of body.sessions || []) session.managed = true;
    await route.fulfill({ response, json: body });
  });
  await page.route('**/api/v1/command', async (route) => {
    const type = (route.request().postDataJSON() as { type?: string } | null)?.type;
    if (type !== 'project_trust') return route.fallback();
    return route.fulfill({ json: { type, folder: '/repo', project_folder: '/repo', level, running: [] } });
  });
  await openApp('#/');
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  const shield = page.getByRole('button', { name: 'Approval settings', exact: true });
  const menu = page.getByRole('dialog', { name: 'Approval settings' });
  for (const next of ['ask', 'edits', 'full', 'skip_all']) {
    level = next;
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('noyce:project-trust-changed', { detail: {} })));
    await expect(shield).toHaveAttribute('data-trust', next);
    await expect(shield.locator('.trust-dot')).toHaveCount(next === 'ask' ? 0 : 1);
    await shield.click();
    await expect(menu.getByText(next === 'skip_all' ? 'Agents do not ask here' : 'When an agent asks', { exact: true })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);
  }
});

test('the first chat in a folder with no setting asks once, with Ask selected', async ({ page, openApp }) => {
  const sent: Record<string, unknown>[] = [];
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    if (body.type === 'project_trust') {
      return route.fulfill({ json: { type: 'project_trust', folder: body.folder, project_folder: body.folder, level: null, trust: 'ask', projects: [], running: [] } });
    }
    if (body.type === 'set_project_trust') {
      sent.push(body);
      return route.fulfill({ json: { type: 'project_trust', folder: body.folder, project_folder: body.folder, level: body.level, trust: body.level, projects: [], running: [] } });
    }
    return route.fallback();
  });
  let launches = 0;
  await page.route('**/api/v1/sessions/launch', (route) => { launches += 1; return route.fulfill({ status: 500, json: { message: 'test: no agent launched' } }); });
  await openApp('#/');

  const box = page.getByRole('textbox').first();
  await box.fill('Add a README');
  await box.press('Enter');
  const dialog = page.getByRole('dialog', { name: /^How should agents work in / });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('radio', { name: /^Ask/ })).toBeChecked();
  expect(launches).toBe(0);

  // Cancel starts nothing and keeps the message.
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await expect(dialog).toBeHidden();
  expect(launches).toBe(0);

  await box.press('Enter');
  await dialog.getByRole('radio', { name: /^Trust edits/ }).check();
  await dialog.getByRole('button', { name: 'Start chat' }).click();
  await expect(dialog).toBeHidden();
  expect(sent).toEqual([expect.objectContaining({ type: 'set_project_trust', level: 'edits' })]);
  await expect.poll(() => launches).toBe(1);
});

// Two projects may share a name (a folder here and its copy on a VM): the sidebar keeps them
// apart by id, says where each lives, and its menu acts on the project it is under.
test('same-named projects stay apart, and each menu acts on its own project', async ({ page, openApp }) => {
  const VM_FOLDER = 'ssh://ubuntu@vm.example/srv/shop';
  await page.route('**/api/v1/projects?**', (route) => route.fulfill({ json: [
    { id: 'p-local', name: 'shop', repo_root: '/work/shop', last_active: '2026-12-18T10:00:00Z', archived: false, place: { kind: 'local' } },
    { id: 'p-vm', name: 'shop', repo_root: '', last_active: '2026-12-18T09:00:00Z', archived: false, place: { kind: 'ssh', machine_id: 'vm', machine: 'build-vm', folder: '/srv/shop', workspace: VM_FOLDER } },
  ] }));
  // The daemon's two seeded chats, one in each project.
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json() as { sessions?: Record<string, unknown>[] };
    (body.sessions ?? []).filter((row) => !row.parent_session_id).forEach((row, i) => Object.assign(row, { project_name: 'shop', project_id: i === 0 ? 'p-local' : 'p-vm' }));
    await route.fulfill({ response, json: body });
  });
  const asked: Record<string, unknown>[] = [];
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    if (body.type === 'project_trust') { asked.push(body); return route.fulfill({ json: { type: 'project_trust', folder: body.folder, project_folder: body.folder, level: null, trust: 'ask', projects: [], running: [] } }); }
    return route.fallback();
  });
  const archived: string[] = [];
  await page.route('**/api/v1/projects/*/archive', (route) => { archived.push(new URL(route.request().url()).pathname); return route.fulfill({ json: { ok: true, archived: true } }); });
  await openApp('#/');
  const sidebar = page.getByRole('navigation', { name: 'Projects and chats' });
  await expect(sidebar.locator('.folder').filter({ hasText: 'shop' })).toHaveCount(2);
  await expect(sidebar.getByRole('button', { name: 'More for shop on this computer' })).toBeVisible();
  await sidebar.getByRole('button', { name: 'More for shop on build-vm' }).click();
  await page.getByRole('menuitem', { name: 'Project trust...' }).click();
  await expect.poll(() => asked.at(-1)?.folder).toBe(VM_FOLDER);
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
  await sidebar.getByRole('button', { name: 'More for shop on build-vm' }).click();
  await page.getByRole('menuitem', { name: 'Archive project' }).click();
  await expect.poll(() => archived).toEqual(['/api/v1/projects/p-vm/archive']);
});

// Two projects with one name in the same place: where each lives says nothing, so the sidebar
// names the folder each sits in instead, on screen and in its buttons (#719).
test('same-named projects in one place are told apart by their parent folder', async ({ page, openApp }) => {
  const home = process.platform === 'win32' ? 'C:\\Users\\dev' : '/home/dev';
  const sep = process.platform === 'win32' ? '\\' : '/';
  await page.route('**/api/v1/projects?**', (route) => route.fulfill({ json: [
    { id: 'p-oss', name: 'api', repo_root: `${home}${sep}oss${sep}api`, last_active: '2026-12-18T10:00:00Z', archived: false, place: { kind: 'local' } },
    { id: 'p-work', name: 'api', repo_root: `${home}${sep}work${sep}api`, last_active: '2026-12-18T09:00:00Z', archived: false, place: { kind: 'local' } },
  ] }));
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json() as { sessions?: Record<string, unknown>[] };
    (body.sessions ?? []).filter((row) => !row.parent_session_id).forEach((row, i) => Object.assign(row, { project_name: 'api', project_id: i === 0 ? 'p-oss' : 'p-work' }));
    await route.fulfill({ response, json: body });
  });
  await openApp('#/');
  const sidebar = page.getByRole('navigation', { name: 'Projects and chats' });
  const folders = sidebar.locator('.folder').filter({ hasText: 'api' });
  await expect(folders).toHaveCount(2);
  await expect(folders.first()).toHaveText(`api · ~${sep}oss`);
  await expect(folders.last()).toHaveText(`api · ~${sep}work`);
  await expect(sidebar.getByRole('button', { name: `New chat in api in ~${sep}oss` })).toBeVisible();
  await expect(sidebar.getByRole('button', { name: `More for api in ~${sep}work` })).toBeVisible();
});
