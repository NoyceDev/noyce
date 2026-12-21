// A popover opened from a button takes focus when it opens and gives it back to that button when it
// closes (Escape or its Close button), so a keyboard or screen reader user is never left on the page.
import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import type { Locator, Page } from '@playwright/test';
import { expect, test } from './fixtures';
// The new chat's message box shows only with an agent installed (fixtures.ts).
test.use({ claudeInstalled: true });

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

/** Whether focus is inside `popup`. */
const focusInside = (popup: Locator) => popup.evaluate((el) => el.contains(document.activeElement));

/** Opens the first chat as one Noyce runs, so its message box has Approval settings and Send later. */
async function openManagedChat(page: Page, openApp: (hash?: string) => Promise<void>, width: number) {
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const s of body.sessions || []) s.managed = true;
    return route.fulfill({ response, json: body });
  });
  await openApp();
  if (width < 761) await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
  await page.locator('.chat-row').first().click();
  const box = page.getByRole('textbox', { name: 'Message' });
  // The box may still be settling on the chat it opened: fill until its focused controls are there.
  await expect(async () => {
    await box.fill('check the build');
    await expect(page.locator('.composer').getByRole('button', { name: width < 761 ? 'More actions' : 'Send later', exact: true })).toBeVisible({ timeout: 1000 });
  }).toPass();
  return box;
}

for (const [width, height] of [[1440, 900], [390, 844]] as const) {
  test.describe(`at ${width} px`, () => {
    test.beforeEach(async ({ page }) => { await page.setViewportSize({ width, height }); });

    test('Approval settings and Send later take focus and give it back to their button', async ({ page, openApp }) => {
      await openManagedChat(page, openApp, width);
      for (const name of width < 761 ? ['Approval settings'] : ['Approval settings', 'Send later']) {
        const trigger = page.locator('.composer').getByRole('button', { name, exact: true });
        await expect(trigger).toHaveAttribute('aria-haspopup', 'dialog');
        const dialog = page.getByRole('dialog', { name });
        // Enter opens it with focus on its first control.
        await trigger.focus();
        await page.keyboard.press('Enter');
        await expect(dialog).toBeVisible();
        await expect.poll(() => focusInside(dialog), name).toBe(true);
        await page.keyboard.press('Escape');
        await expect(dialog).toHaveCount(0);
        await expect(trigger, name).toBeFocused();
        // On a phone it is a sheet whose Close button says what it does, and also gives focus back.
        if (width < 761) {
          await page.keyboard.press('Enter');
          await dialog.getByRole('button', { name: 'Close', exact: true }).click();
          await expect(dialog).toHaveCount(0);
          await expect(trigger, name).toBeFocused();
        }
      }
    });

    test('Limits for every agent takes focus and gives it back to the agent button', async ({ page, openApp }) => {
      await openApp();
      const trigger = page.locator('.home .composer .bar .model-btn').first();
      await trigger.focus();
      await page.keyboard.press('Enter');
      const item = page.getByRole('menu', { name: 'Agent' }).getByRole('menuitem', { name: 'Limits for every agent' });
      await item.focus();
      await page.keyboard.press('Enter');
      const limits = page.getByRole('dialog', { name: 'Limits', exact: true });
      await expect(limits).toBeVisible();
      await expect.poll(() => focusInside(limits)).toBe(true);
      await page.keyboard.press('Escape');
      await expect(limits).toHaveCount(0);
      await expect(trigger).toBeFocused();
      if (width < 761) {
        await page.keyboard.press('Enter');
        await page.getByRole('menu', { name: 'Agent' }).getByRole('menuitem', { name: 'Limits for every agent' }).click();
        await limits.getByRole('button', { name: 'Close limits' }).click();
        await expect(trigger).toBeFocused();
      }
    });

    test('Options takes focus when it opens', async ({ page, openApp }) => {
      await openApp();
      const trigger = page.locator('.home .composer .bar').getByRole('button', { name: /^Options/ });
      await trigger.focus();
      await page.keyboard.press('Enter');
      const options = page.getByRole('dialog', { name: 'Options' });
      await expect(options).toBeVisible();
      await expect.poll(() => focusInside(options)).toBe(true);
      if (width < 761) await options.getByRole('button', { name: 'Close', exact: true }).click();
      else await page.keyboard.press('Escape');
      await expect(options).toHaveCount(0);
      await expect(trigger).toBeFocused();
    });

    test('the Folder menu is a whole menu while it still looks for WSL distributions and SSH machines', async ({ page, openApp }) => {
      // Hold both lists, as on Windows where WSL can take seconds to answer.
      const held: (() => void)[] = [];
      await page.route('**/api/v1/command', async (route) => {
        const type = String(route.request().postDataJSON()?.type || '');
        if (type !== 'wsl_distros' && type !== 'ssh_targets') return route.fallback();
        await new Promise<void>((release) => held.push(release));
        return type === 'wsl_distros'
          ? route.fulfill({ json: { type, distros: [{ name: 'Ubuntu', label: 'Ubuntu (WSL)' }] } })
          : route.fulfill({ json: { type, targets: [] } });
      });
      await openApp();
      await page.getByRole('button', { name: /^Folder: / }).click();
      const menu = page.getByRole('menu', { name: 'Folder' });
      const looking = menu.getByRole('menuitem', { name: 'Looking for more places to run...' });
      await expect(looking).toBeVisible();
      await expect(looking).toHaveAttribute('aria-disabled', 'true');
      const axe = await new AxeBuilder({ page }).include('.folder-menu-pop').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
      expect(axe.violations).toEqual([]);
      for (const release of held) release();
      await expect(menu.getByRole('menuitemradio', { name: 'Ubuntu (WSL)' })).toBeVisible();
      await expect(looking).toHaveCount(0);
    });
  });
}

test('the sidebar filter and a project\'s menu take focus and give it back', async ({ page, openApp }) => {
  await openApp();
  const sidebar = page.getByRole('navigation', { name: 'Projects and chats' });
  const filter = sidebar.getByRole('button', { name: 'Filter and sort chats' });
  await filter.focus();
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog', { name: 'Filter and sort chats' });
  await expect(dialog.getByRole('searchbox', { name: 'Search chats' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(filter).toBeFocused();

  const more = sidebar.getByRole('button', { name: /^More for / }).first();
  await more.focus();
  await page.keyboard.press('Enter');
  const menu = sidebar.getByRole('menu');
  await expect(menu.getByRole('menuitem').first()).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(menu.getByRole('menuitem').nth(1)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(more).toBeFocused();
});

test('the hosts list in the status bar takes focus and gives it back', async ({ page, openApp }) => {
  await openApp();
  const trigger = page.getByRole('contentinfo', { name: 'Status' }).locator('.status-host-btn');
  await trigger.focus();
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog', { name: 'Where agents can run' });
  await expect(dialog).toBeVisible();
  await expect.poll(() => focusInside(dialog)).toBe(true);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(trigger).toBeFocused();
});

test('the running activity dialog takes focus, keeps it and gives it back', async ({ page, openApp }) => {
  const base = { agent: 'claude-code', project_name: 'Atlas', repo_path: 'C:/work/atlas', state: 'idle', last_event_at: new Date().toISOString(), started_at: '2026-12-02T09:00:00Z' };
  await page.route('**/api/v1/sessions?page=1*', (route) => route.fulfill({ json: { sessions: [
    { ...base, id: 'p1', title: 'Plan the release', subagents: [{ id: 'c1', title: 'Review the tests', state: 'working', live: { state: 'working' }, last_event_at: base.last_event_at }] },
  ], total: 1 } }));
  await openApp('#/chat/p1');
  const pill = page.locator('.live-activity-pill');
  await pill.focus();
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog', { name: 'Running activity' });
  await expect(dialog).toBeVisible();
  await expect.poll(() => focusInside(dialog)).toBe(true);
  // A modal: Tab stays inside it.
  for (let i = 0; i < 4; i++) {
    await page.keyboard.press('Tab');
    expect(await focusInside(dialog)).toBe(true);
  }
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(pill).toBeFocused();
});
