import path from 'node:path';
import { test, expect } from './fixtures';

// Project trust against the real daemon: the project menu reads and saves the level through the
// command protocol, the chat header shows it, and the first chat in a new folder asks once.
test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

test('the project menu changes project trust, warns at Trust fully, and the choice sticks', async ({ page, openApp }) => {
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
  await expect(dialog.getByRole('note')).toContainText('can affect this computer, not just this project');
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
