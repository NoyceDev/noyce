import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { test, expect } from './fixtures';

// Files Noyce cannot render get an "Open in external app" button; web links (pdf and html too) open in
// Noyce's own browser pane on the desktop app, with a right-click menu for the system browser.

async function prepare(page: Page, { desktop }: { desktop: boolean }, reply: string) {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat(\?.*)?$/, (route) => route.fulfill({ json: [
    { event_id: 'a-1', role: 'assistant', content: reply, tool_name: null, created_at: new Date().toISOString() },
  ] }));
  if (desktop) {
    // A stand-in for the desktop app's browser bridge, as browser-pane.spec.ts uses.
    await page.addInitScript(() => {
      const tabs = new Map<string, string>();
      Object.defineProperty(window, 'noyceDesktop', { value: { browser: {
        open: async ({ paneId, url }: { paneId: string; url: string }) => { tabs.set(paneId, url); },
        navigate: async (url: string, paneId: string) => { tabs.set(paneId, url); return url; },
        setBounds: async () => {}, setVisible: async () => {}, history: async () => {},
        state: async (paneId: string) => ({ url: tabs.get(paneId) || '', loading: false, canGoBack: false, canGoForward: false }),
        close: async (paneId: string) => { tabs.delete(paneId); },
      } } });
    });
  }
}

test('a file that cannot be shown offers Open in external app and Show in folder', async ({ page, openApp }) => {
  await prepare(page, { desktop: false }, 'The export is in `data.bin`.');
  const sent: Record<string, unknown>[] = [];
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'repo_file') return route.fulfill({ json: { type: 'repo_file', path: 'out/data.bin', name: 'data.bin', kind: 'binary', language: '', content: '\u0000\u0001', truncated: false } });
    if (body.type === 'open_file' || body.type === 'reveal_file') { sent.push(body); return route.fulfill({ json: { type: 'open_file_ack' } }); }
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('link', { name: 'data.bin' }).click();
  const file = page.getByRole('region', { name: 'File data.bin' });
  await expect(file).toContainText("Noyce can't show this file type here.");
  await file.getByRole('button', { name: 'Open in external app' }).click();
  await expect(file.getByRole('status')).toContainText('Opened in your default app.');
  await file.getByRole('button', { name: 'Show in folder' }).click();
  await expect(file.getByRole('status')).toContainText('Showing the file in its folder.');
  expect(sent.map((b) => [b.type, b.path])).toEqual([['open_file', 'out/data.bin'], ['reveal_file', 'out/data.bin']]);
  const axe = await new AxeBuilder({ page }).include('[aria-label="File data.bin"]').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(axe.violations).toEqual([]);
});

test('an open failure says what happened and how to recover', async ({ page, openApp }) => {
  await prepare(page, { desktop: false }, 'See `data.bin`.');
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'repo_file') return route.fulfill({ json: { type: 'repo_file', path: 'data.bin', name: 'data.bin', kind: 'binary', content: '', truncated: false } });
    if (body.type === 'open_file') return route.fulfill({ json: { type: 'error', message: 'No app on this computer could open the file.' } });
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('link', { name: 'data.bin' }).click();
  await page.getByRole('button', { name: 'Open in external app' }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'Could not open the file' })).toContainText('Try again');
});

test('on the desktop app web links, pdf and html included, open in the Noyce browser pane', async ({ page, openApp }) => {
  await prepare(page, { desktop: true }, 'Read [the paper](https://example.com/paper.pdf) and [the page](https://example.com/index.html).');
  await openApp();
  await page.locator('.chat-row').first().click();
  const reply = page.locator('.reply .md').filter({ hasText: 'Read the paper' });
  const popups: string[] = [];
  page.on('popup', (popup) => popups.push(popup.url()));
  await reply.getByRole('link', { name: 'the paper' }).click();
  await expect(page.locator('[data-pane^="browser:"]')).toBeVisible();
  await expect(page.getByRole('textbox', { name: /address/i })).toHaveValue(/paper\.pdf/);
  await reply.getByRole('link', { name: 'the page' }).click();
  expect(popups).toEqual([]);
});

test('right-clicking a link offers Noyce browser, external browser and Copy link address', async ({ page, openApp, context }) => {
  await prepare(page, { desktop: true }, 'Read [the docs](https://example.com/docs).');
  await openApp();
  await page.locator('.chat-row').first().click();
  const link = page.locator('.reply .md').getByRole('link', { name: 'the docs' });
  await link.click({ button: 'right' });
  const menu = page.getByRole('menu', { name: 'Link' });
  await expect(menu.getByRole('menuitem')).toHaveText(['Open in Noyce browser', 'Open in external browser', 'Copy link address']);
  await expect(menu.getByRole('menuitem', { name: 'Open in Noyce browser' })).toBeFocused();
  const axe = await new AxeBuilder({ page }).include('.link-menu').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(axe.violations).toEqual([]);
  const popup = page.waitForEvent('popup');
  await menu.getByRole('menuitem', { name: 'Open in external browser' }).click();
  await popup;
  await expect(menu).toHaveCount(0);
  await link.click({ button: 'right' });
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu', { name: 'Link' })).toHaveCount(0);
  await expect(link).toBeFocused();
  void context;
});

test('in a plain browser tab links open in a new tab, and the Noyce browser item is off', async ({ page, openApp }) => {
  await prepare(page, { desktop: false }, 'Read [the docs](https://example.com/docs).');
  await openApp();
  await page.locator('.chat-row').first().click();
  const link = page.locator('.reply .md').getByRole('link', { name: 'the docs' });
  const popup = page.waitForEvent('popup');
  await link.click();
  await popup;
  await link.click({ button: 'right' });
  await expect(page.getByRole('menuitem', { name: 'Open in Noyce browser' })).toBeDisabled();
});
