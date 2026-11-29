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
  // The list arrives after the settings load.
  await expect(dialog.locator('.order li')).toHaveCount(3);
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

test('the overview browses files, previews one and lists the queue and actions', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  // Wait for the chat's toggle so the open state is settled before reading it.
  const toggle = page.getByRole('button', { name: /^(Show|Hide) overview$/ });
  await expect(toggle).toBeVisible();
  if ((await toggle.getAttribute('aria-pressed')) !== 'true') await toggle.click();
  await overview.getByRole('button', { name: 'Files' }).click();
  // The fixture folders may not exist on this machine: a listing or a plain reason, never a spinner.
  await expect(overview.locator('.ov-tree')).not.toContainText('Loading...');
  await expect(overview.locator('.ov-tree .ov-file, .ov-tree .ov-empty').first()).toBeVisible();
  await expect(overview.getByText('Queued')).toBeVisible();
  await expect(overview.getByText('Actions')).toBeVisible();
  await overview.getByRole('button', { name: 'Agent terminal' }).click();
  await expect(page.getByRole('region', { name: 'Agent terminal' })).toBeVisible();
});

test('typing / offers quick actions and attachments show as chips', async ({ page, openApp }) => {
  await openApp();
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill('/');
  const actions = page.getByRole('listbox', { name: 'Quick actions' });
  await expect(actions).toBeVisible();
  await actions.getByRole('option').first().click();
  await expect(box).not.toHaveValue('/');
  await page.locator('.composer input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('hello') });
  await expect(page.getByRole('list', { name: 'Attached files' })).toContainText('notes.txt');
  await page.getByRole('button', { name: 'Remove notes.txt' }).click();
  await expect(page.getByRole('list', { name: 'Attached files' })).toBeHidden();
});

test('the folder browser opens from the folder menu and lists folders', async ({ page, openApp }) => {
  await openApp();
  await page.locator('.chip').nth(1).click();
  await page.getByRole('button', { name: 'Browse folders...' }).click();
  const dialog = page.getByRole('dialog', { name: 'Choose a folder' });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('textbox', { name: 'Folder path' })).not.toHaveValue('');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await expect(dialog).toBeHidden();
});

test('quick actions can be added and removed in Settings', async ({ page, openApp }) => {
  await openApp('#settings');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Quick actions' }).click();
  await dialog.getByLabel('Name').fill('Check docs');
  await dialog.getByLabel('Message').fill('Check the docs are current.');
  await dialog.getByRole('button', { name: 'Add quick action' }).click();
  const row = dialog.locator('.set-row', { hasText: 'Check docs' });
  await expect(row).toBeVisible();
  await row.getByRole('button', { name: 'Delete' }).click();
  await expect(row).toBeHidden();
});

test('copying a reply confirms with a check and a click on it works', async ({ page, openApp, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await openApp();
  await page.locator('.chat-row').first().click();
  const copy = page.getByRole('button', { name: 'Copy reply' }).first();
  await copy.scrollIntoViewIfNeeded();
  await copy.click();
  await expect(page.getByRole('button', { name: 'Copied' }).first()).toBeVisible();
  const text = await page.evaluate(() => navigator.clipboard.readText());
  expect(text.length).toBeGreaterThan(0);
  // The check goes back to the copy icon on its own.
  await expect(page.getByRole('button', { name: 'Copy reply' }).first()).toBeVisible({ timeout: 5000 });
});

test('a password field shows and hides what was typed with an eye icon, not a text button', async ({ page, openApp }) => {
  await openApp('#settings');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Account' }).click();
  const field = dialog.locator('#acc-password');
  await expect(field).toHaveAttribute('type', 'password');
  const eye = dialog.getByRole('button', { name: 'Show' });
  expect((await eye.innerText()).trim()).toBe('');
  await eye.click();
  await expect(field).toHaveAttribute('type', 'text');
  await dialog.getByRole('button', { name: 'Hide' }).click();
  await expect(field).toHaveAttribute('type', 'password');
});

test('every row of a diff highlights to the end of the longest line when scrolled sideways', async ({ page, openApp }) => {
  await openApp();
  const widths = await page.evaluate(() => {
    const pre = document.createElement('pre');
    pre.className = 'diff-body';
    pre.style.cssText = 'width:300px;height:120px;position:fixed;left:10px;top:10px;z-index:99';
    pre.innerHTML = `<div class="diff-lines"><span class="ins">short</span><span class="ins">${'x'.repeat(120)}</span><span class="rem">mid</span></div>`;
    document.body.appendChild(pre);
    const spans = [...pre.querySelectorAll('span')].map((s) => Math.round(s.getBoundingClientRect().width));
    const out = { client: pre.clientWidth, scroll: pre.scrollWidth, spans };
    pre.remove();
    return out;
  });
  expect(widths.scroll).toBeGreaterThan(widths.client);
  expect(new Set(widths.spans).size).toBe(1);
  expect(widths.spans[0]).toBe(widths.scroll);
});

test('the message rail keeps the first and the latest message at its two ends', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await openApp();
  const fit = await page.evaluate(() => {
    const chat = document.createElement('section');
    chat.className = 'chat';
    chat.style.cssText = 'position:fixed;left:20px;top:20px;width:600px;height:500px;min-width:0';
    const rail = document.createElement('nav');
    rail.className = 'ask-rail';
    rail.innerHTML = Array.from({ length: 150 }, () => '<button class="ask-tick"></button>').join('');
    chat.appendChild(rail);
    document.body.appendChild(chat);
    const box = rail.getBoundingClientRect();
    const ticks = rail.querySelectorAll('.ask-tick');
    const first = ticks[0].getBoundingClientRect();
    const last = ticks[ticks.length - 1].getBoundingClientRect();
    const out = { top: first.top - box.top, bottom: box.bottom - last.bottom, scrolls: rail.scrollHeight > rail.clientHeight + 1 };
    chat.remove();
    return out;
  });
  // Neither end is cut off, and the ticks shrink to fit instead of overflowing.
  expect(fit.top).toBeGreaterThanOrEqual(-0.5);
  expect(fit.bottom).toBeGreaterThanOrEqual(-0.5);
  expect(fit.scrolls).toBe(false);
});

test('a long prompt collapses with Show more, and a short one never shows the toggle', async ({ page, openApp }) => {
  const lines = Array.from({ length: 30 }, (_, i) => `line ${i + 1} of a long pasted log`).join('\n');
  await page.route('**/api/v1/sessions/*/chat', (route) => route.fulfill({
    json: [
      { event_id: 'long-1', role: 'user', content: lines, tool_name: null, created_at: new Date().toISOString() },
      { event_id: 'reply-1', role: 'assistant', content: 'Got it.', tool_name: null, created_at: new Date().toISOString() },
      { event_id: 'short-1', role: 'user', content: 'thanks', tool_name: null, created_at: new Date().toISOString() },
    ],
  }));
  await openApp();
  await page.locator('.chat-row').first().click();
  const long = page.locator('.bubble', { hasText: 'line 1 of a long pasted log' });
  await expect(long).toHaveClass(/clamped/);
  const toggle = page.getByRole('button', { name: 'Show more' });
  await expect(toggle).toHaveCount(1);
  const collapsed = (await long.boundingBox())!.height;
  await toggle.click();
  await expect(long).not.toHaveClass(/clamped/);
  expect((await long.boundingBox())!.height).toBeGreaterThan(collapsed * 2);
  await expect(page.getByRole('button', { name: 'Show less' })).toHaveCount(1);
  // A short prompt is never collapsed and never faded.
  await expect(page.locator('.bubble', { hasText: 'thanks' })).not.toHaveClass(/clamped/);
});

test('links in a reply never replace the app: files open in the file pane, web links open in a new tab', async ({ page, openApp }) => {
  const reply = 'See [AGENTS.md](AGENTS.md) and [the docs](./docs/guide.md#top), plus AGENTS.md and README.md as plain words, and [GitHub](https://example.com/releases).';
  await page.route('**/api/v1/sessions/*/chat', (route) => route.fulfill({
    json: [
      { event_id: 'u-1', role: 'user', content: 'where is it', tool_name: null, created_at: new Date().toISOString() },
      { event_id: 'a-1', role: 'assistant', content: reply, tool_name: null, created_at: new Date().toISOString() },
    ],
  }));
  await openApp();
  await page.locator('.chat-row').first().click();
  const text = page.locator('.reply .md').filter({ hasText: 'See AGENTS.md' });
  await expect(text).toBeVisible();
  // File names written as plain words are not turned into web links (".md" is a country domain).
  await expect(text.locator('a')).toHaveCount(3);
  const before = page.url();
  await text.getByRole('link', { name: 'AGENTS.md' }).click();
  await page.locator('.notice, [aria-label^="File "]').first().waitFor();
  expect(page.url()).toBe(before);
  await expect(page.locator('.sidebar, .titlebar').first()).toBeVisible();
  await text.getByRole('link', { name: 'the docs' }).click();
  expect(page.url()).toBe(before);
  const popup = page.waitForEvent('popup');
  await text.getByRole('link', { name: 'GitHub' }).click();
  expect((await popup).url()).toContain('example.com/releases');
  expect(page.url()).toBe(before);
});
