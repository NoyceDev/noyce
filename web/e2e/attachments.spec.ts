import path from 'node:path';
import { access, mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import AxeBuilder from '@axe-core/playwright';
import { startDaemon } from './daemon';
import { test, expect } from './fixtures';

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

const exists = (file: string) => access(file).then(() => true, () => false);

test('settings list attachments older builds left in a project and move them only after a confirm', async ({ page }) => {
  let project = '';
  const daemon = await startDaemon({ seedWith: async (home) => {
    project = path.join(home, 'photo-project');
    const legacy = path.join(project, '.gnomcode', 'attachments');
    await mkdir(legacy, { recursive: true });
    await writeFile(path.join(legacy, 'a1b2c3-holiday.png'), Buffer.alloc(2048, 1));
    const logs = path.join(home, 'claude', 'projects', '-photo-project');
    await mkdir(logs, { recursive: true });
    const sample = await readFile(path.resolve(__dirname, '../../fixtures/claude-code/v2.1/session_sample.jsonl'), 'utf8');
    await writeFile(path.join(logs, '11111111-1111-4111-8111-111111111111.jsonl'), sample.replaceAll('"/workspace/sample-project"', JSON.stringify(project)));
  } });
  const legacyFile = path.join(project, '.gnomcode', 'attachments', 'a1b2c3-holiday.png');
  try {
    // Wait until the daemon has read the fixture chat and knows its project folder.
    await expect.poll(async () => {
      const response = await page.request.get(`${daemon.base}/api/v1/attachments/project-folders`, { headers: { Authorization: `Bearer ${daemon.token}` } });
      return ((await response.json()).folders || []).map((f: { path: string }) => f.path);
    }, { timeout: 20000 }).toContain(project);
    await page.goto(daemon.consoleUrl);
    await expect(page.locator('.app')).toBeVisible();
    await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('button', { name: 'Advanced' }).click();
    await dialog.locator('details.set-advanced > summary').click();
    const group = dialog.locator('.set-group').filter({ has: page.getByRole('heading', { name: 'Chat attachments' }) });
    await expect(group).toContainText('Kept outside your projects');
    await expect(group).toContainText('deleted with their chat, or 30 days after you attach them');
    const row = group.locator('.set-row').filter({ hasText: project });
    await expect(row).toContainText('1 file, 2.0 KB');

    // Delete asks first; Cancel is focused and Escape leaves the file alone.
    await row.getByRole('button', { name: 'Delete' }).click();
    const confirm = page.getByRole('alertdialog');
    await expect(confirm).toContainText('cannot be undone');
    await expect(confirm.getByRole('button', { name: 'Cancel' })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(confirm).toBeHidden();
    await expect(dialog, 'Escape closes only the confirm, not Settings').toBeVisible();
    expect(await exists(legacyFile)).toBe(true);

    expect((await new AxeBuilder({ page }).include('.set-body').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);

    await row.getByRole('button', { name: 'Move to Noyce' }).click();
    await expect(confirm).toContainText('still open them');
    await confirm.getByRole('button', { name: 'Move files' }).click();
    await expect(group.getByRole('status')).toHaveText('Moved 1 file from photo-project.');
    await expect(group).toContainText('No older attachments in your projects');
    expect(await exists(path.join(project, '.gnomcode'))).toBe(false);
    const moved = path.join(daemon.home, 'attachments', 'from-project-folders');
    const kept = await readdir(moved, { recursive: true });
    expect(kept.some((name) => String(name).endsWith('a1b2c3-holiday.png'))).toBe(true);
  } finally {
    await daemon.stop();
  }
});

test('a failed move explains what went wrong and how to recover', async ({ page, openApp }) => {
  await page.route('**/api/v1/attachments/project-folders', (route) => route.fulfill({ json: { folders: [{ path: 'C:\\work\\busy', bytes: 10, files: 1 }], data_folder: 'C:\\Users\\me\\.noyce\\attachments' } }));
  await page.route('**/api/v1/attachments/project-folders/move', (route) => route.fulfill({ status: 409, json: { ok: false, message: '1 of 1 files could not be changed. Another app may have them open. Close it, then try again.' } }));
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Advanced' }).click();
  await dialog.locator('details.set-advanced > summary').click();
  await dialog.getByRole('button', { name: 'Move to Noyce' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Move files' }).click();
  await expect(dialog.getByRole('alert')).toHaveText('Could not move the attachments in busy: 1 of 1 files could not be changed. Another app may have them open. Close it, then try again.');
  await expect(dialog.getByRole('button', { name: 'Refresh list' })).toBeVisible();
});
