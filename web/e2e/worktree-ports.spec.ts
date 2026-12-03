import { test, expect } from '@playwright/test';
import path from 'node:path';

const origin = 'http://127.0.0.1:43210';
const previewUrl = 'http://127.0.0.1:20001';
const daemonAssets = path.resolve(__dirname, '../../crates/daemon/src');

for (const width of [1200, 390]) {
  test(`worktree previews show listeners and port conflicts at ${width}px`, async ({ page, context }) => {
    await page.setViewportSize({ width, height: 840 });
    await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin });
    if (width === 1200) {
      await page.addInitScript(() => {
        Object.assign(window, { gnomcodeDesktop: { browser: {
          open: async ({ url }: { url: string }) => { document.body.dataset.previewUrl = url; },
          setVisible: async () => {},
          setBounds: async () => {},
          close: async () => {},
          state: async () => ({ url: document.body.dataset.previewUrl, loading: false, canGoBack: false, canGoForward: false }),
        } } });
      });
    }
    let listening = true;
    await page.route(`${origin}/**`, (route) => {
      const url = new URL(route.request().url());
      switch (url.pathname) {
        case '/': return route.fulfill({ path: path.join(daemonAssets, 'app-ui.html') });
        case '/app/app.js': return route.fulfill({ path: path.join(daemonAssets, 'app-ui.js') });
        case '/app/app.css': return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css') });
        case '/api/v1/sessions': return route.fulfill({ json: { sessions: [
          { id: 'lane-fixture', title: 'Preview worktree', agent: 'codex', repo_path: '/workspace/preview', managed: true },
        ] } });
        case '/api/v1/command': {
          const request = route.request().postDataJSON();
          if (request.type !== 'worktree_ports') return route.fulfill({ json: { type: request.type } });
          expect(request.session_id).toBe('lane-fixture');
          return route.fulfill({ json: {
            type: 'worktree_ports', range: { base: 20000, end: 20019 },
            previews: listening ? [{ port: 20001, url: previewUrl, outside_range: false }] : [],
            busy: [20000],
          } });
        }
        default: return route.fulfill({ status: 404 });
      }
    });
    await page.goto(origin);
    if (width === 390) {
      await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
    }
    await page.locator('.chat-row').first().click();
    const trigger = page.getByRole('button', { name: 'Preview ports' });
    await trigger.click();
    const dialog = page.getByRole('dialog', { name: 'Preview ports' });
    await expect(dialog.getByText('20000–20019')).toBeVisible();
    await expect(dialog.getByText(/Another or unidentified process is listening on port 20000/)).toBeVisible();
    await expect(dialog.getByRole('link', { name: 'Open in browser' })).toHaveAttribute('href', previewUrl);
    // Notices are calm notes, not errors, and both row actions have the same button chrome.
    const note = dialog.getByRole('status').filter({ hasText: /Another or unidentified process/ });
    const dangerRed = await page.evaluate(() => { const probe = document.createElement('i'); probe.style.color = 'var(--danger)'; document.body.append(probe); const c = getComputedStyle(probe).color; probe.remove(); return c; });
    expect(await note.evaluate((el) => getComputedStyle(el).color)).not.toBe(dangerRed);
    const chrome = (name: string) => dialog.getByRole(name === 'Open in browser' ? 'link' : 'button', { name }).evaluate((el) => { const s = getComputedStyle(el); return `${s.borderTopWidth} ${s.textDecorationLine}`; });
    expect(await chrome('Open in browser')).toBe('1px none');
    expect(await chrome('Copy URL')).toBe('1px none');
    await dialog.getByRole('button', { name: 'Copy URL' }).click();
    await expect(dialog.getByRole('status').filter({ hasText: 'URL copied.' })).toBeVisible();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(previewUrl);
    if (width === 390) {
      const sheet = await dialog.boundingBox();
      expect(sheet!.x).toBeGreaterThanOrEqual(0);
      expect(sheet!.x + sheet!.width).toBeLessThanOrEqual(width);
      expect(sheet!.y + sheet!.height).toBeCloseTo(840, 0);
    } else {
      await dialog.getByRole('button', { name: 'Open in pane' }).click();
      await expect(page.getByRole('region', { name: 'Browser preview' })).toBeVisible();
      await expect(page.locator('body')).toHaveAttribute('data-preview-url', previewUrl);
      await trigger.click();
    }
    listening = false;
    await dialog.getByRole('button', { name: 'Refresh' }).click();
    await expect(dialog.getByText(/No listening servers detected in this worktree/)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(trigger).toBeFocused();
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}
