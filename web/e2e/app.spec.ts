import AxeBuilder from '@axe-core/playwright';
import { expect, test } from './fixtures';

// The shared app against a real daemon seeded with anonymized fixtures (sample-project, Claude
// Code and Codex). Covers every screen, the overview panel, settings that save, old links,
// phone width and WCAG 2.2 AA.

test('home greets, lists projects with their chats and offers a composer', async ({ page, openApp }) => {
  await openApp();
  await expect(page.getByRole('heading', { level: 1 })).toContainText('What are we building');
  await expect(page.getByRole('navigation', { name: 'Projects and chats' })).toContainText('sample-project');
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Send' })).toBeDisabled();
});

test('the agent menu shows limits for every agent', async ({ page, openApp }) => {
  await openApp();
  await page.locator('.model-btn').click();
  const menu = page.getByRole('menu', { name: 'Agent' });
  await expect(menu).toBeVisible();
  await menu.getByRole('button', { name: 'Limits for every agent' }).click();
  await expect(page.getByLabel('Limits')).toContainText('Codex');
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();
});

test('a chat opens with its messages and the overview panel toggles', async ({ page, openApp }) => {
  await openApp();
  await page.locator('.chat-row').first().click();
  await expect(page).toHaveURL(/#\/chat\//);
  await expect(page.getByRole('region', { name: 'Conversation' })).toBeVisible();
  await expect(page.locator('.crumb')).toBeVisible();
  const toggle = page.getByRole('button', { name: /overview/i });
  const overview = page.getByRole('complementary', { name: 'Overview' });
  const before = await overview.isVisible();
  await toggle.click();
  await expect(overview).toBeVisible({ visible: !before });
});

test('the chat column never squeezes below a readable width', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1100, height: 800 });
  await openApp();
  await page.locator('.chat-row').first().click();
  const width = await page.locator('.chat').evaluate((el) => el.getBoundingClientRect().width);
  expect(width).toBeGreaterThanOrEqual(419);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
});

test('settings open as a dialog, save the fallback order and close with Escape', async ({ page, openApp }) => {
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  const names = () => dialog.locator('.order li .grow').allInnerTexts();
  const first = (await names())[0];
  await dialog.getByRole('button', { name: `Move ${first} down` }).click();
  await expect.poll(async () => (await names())[1]).toBe(first);
  await dialog.getByRole('button', { name: 'Agents' }).click();
  await expect(dialog.getByRole('heading', { level: 1 })).toHaveText('Agents');
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
});

test('insights summarise spend in a sentence with a full-width year of activity', async ({ page, openApp }) => {
  await openApp('#/insights');
  await expect(page.getByRole('heading', { name: 'Insights' })).toBeVisible();
  await page.getByRole('radio', { name: 'All time' }).click();
  await expect(page.locator('.summary')).toContainText('tokens');
  await expect(page.getByRole('table').first()).toBeVisible();
  const heat = await page.locator('.heat').evaluate((el) => el.getBoundingClientRect().width / (el.parentElement?.getBoundingClientRect().width || 1));
  expect(heat).toBeGreaterThan(0.95);
});

test('automations add and delete a spending rule', async ({ page, openApp }) => {
  await openApp('#/automations');
  await page.getByLabel('Spend limit in dollars').fill('25');
  await page.getByRole('button', { name: 'Add rule' }).click();
  await expect(page.getByText('over $25')).toBeVisible();
  await page.getByRole('button', { name: 'Delete' }).first().click();
  await expect(page.getByText('over $25')).toBeHidden();
});

test('old links from the tray and notifications still land in the right place', async ({ page, openApp }) => {
  await openApp('#usage');
  await expect(page).toHaveURL(/#\/insights$/);
  await expect(page.getByRole('heading', { name: 'Insights' })).toBeVisible();
  await openApp('#settings');
  await expect(page.getByRole('dialog')).toBeVisible();
});

test('a phone shows bottom tabs and never scrolls sideways', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  for (const hash of ['', '#/insights', '#/automations']) {
    await openApp(hash);
    await expect(page.getByRole('navigation', { name: 'Main' })).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
  }
  const tabs = await page.locator('.tab').evaluateAll((els) => els.map((el) => el.getBoundingClientRect().height));
  for (const h of tabs) expect(h).toBeGreaterThanOrEqual(44);
});

for (const size of [{ width: 1440, height: 900 }, { width: 390, height: 844 }]) {
  for (const theme of ['dark', 'light'] as const) {
    test(`axe finds no serious issues at ${size.width}px in ${theme} mode`, async ({ page, openApp }) => {
      test.setTimeout(120_000);
      await page.setViewportSize(size);
      await page.addInitScript((mode) => localStorage.setItem('gnomcode-theme', mode), theme);
      for (const hash of ['', '#/insights', '#/automations', '#settings']) {
        await openApp(hash);
        await page.waitForTimeout(400);
        const { violations } = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']).analyze();
        const serious = violations
          .filter((v) => v.impact === 'serious' || v.impact === 'critical')
          .map((v) => `${v.id}: ${v.nodes.slice(0, 3).map((n) => n.target.join(' ')).join(' | ')}`);
        expect(serious, `view ${hash || 'home'}`).toEqual([]);
      }
    });
  }
}

test('on a phone the chat list and overview open as full-width sheets', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
  const list = page.getByRole('navigation', { name: 'Projects and chats' });
  await expect(list).toBeVisible();
  await list.locator('.chat-row').first().click();
  await expect(list).toBeHidden();
  await page.getByRole('button', { name: 'Show overview' }).click();
  const box = await page.getByRole('complementary', { name: 'Overview' }).boundingBox();
  expect(box?.x).toBe(0);
  expect(box?.width).toBe(390);
});
