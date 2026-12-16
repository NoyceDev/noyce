import path from 'node:path';
import type { Page } from '@playwright/test';
import { test, expect } from './fixtures';

// R3: an agent inspects the workspace, opens and selects panes, and sets a split ratio through the
// noyce_workspace queue. It never closes a pane, and it fails clearly with no desktop window.

type Observed = { pane: string; kind: string; title: string; active: boolean; x: number; y: number; w: number; h: number; width: number; height: number };
type Layout = { width: number; height: number; panes: Observed[] };

async function prepare(page: Page, desktop: boolean) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.route('**/app/app.js', (route) => route.fulfill({
    path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript',
  }));
  await page.route('**/app/app.css', (route) => route.fulfill({
    path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css',
  }));
  if (!desktop) return;
  await page.addInitScript(() => {
    const tabs = new Map<string, string>();
    Object.defineProperty(window, 'noyceDesktop', { value: { browser: {
      open: async ({ paneId, url }: { paneId: string; url: string }) => { tabs.set(paneId, url); },
      navigate: async (url: string, paneId: string) => { tabs.set(paneId, url); return url; },
      setBounds: async () => {},
      setVisible: async () => {},
      history: async () => {},
      state: async (paneId: string) => ({ url: tabs.get(paneId) || '', loading: false, canGoBack: false, canGoForward: false }),
      close: async (paneId: string) => { tabs.delete(paneId); },
      proof: async () => '',
      act: async () => ({}),
    } } });
  });
}

test('an agent reads, opens and resizes panes and never closes one', async ({ page, openApp, daemon }) => {
  await prepare(page, true);
  await openApp();
  const poll = page.waitForRequest((request) => request.method() === 'POST'
    && request.url().endsWith('/api/v1/command') && request.postDataJSON().type === 'browser_poll');
  await page.locator('.chat-row').first().click();
  const sessionId = (await poll).postDataJSON().session_id as string;
  const ask = (data: Record<string, unknown>) => page.request.post(`${daemon.base}/api/v1/command`, {
    headers: { Authorization: `Bearer ${daemon.token}` }, data: { type: 'browser_agent', session_id: sessionId, ...data },
  }).then((response) => response.json() as Promise<{ type: string; result?: Layout; message?: string }>);

  const first = await ask({ action: 'panes' });
  expect(first.type, first.message).toBe('browser_agent');
  const chat = first.result!.panes.find((pane) => pane.pane === 'chat');
  expect(chat, JSON.stringify(first.result)).toBeTruthy();
  expect(chat!.width).toBeGreaterThan(100);

  const git = await ask({ action: 'pane_open', pane: 'git' });
  expect(git.type, git.message).toBe('browser_agent');
  expect(git.result!.panes.some((pane) => pane.pane === 'git')).toBe(true);
  await expect(page.getByRole('region', { name: 'Git', exact: true })).toBeVisible();

  const browser = await ask({ action: 'pane_open', pane: 'browser', url: 'http://localhost:3021/' });
  expect(browser.type, browser.message).toBe('browser_agent');
  const browserPane = browser.result!.panes.find((pane) => pane.kind === 'browser');
  expect(browserPane, JSON.stringify(browser.result)).toBeTruthy();
  await expect(page.getByRole('region', { name: 'Browser preview' }).getByRole('textbox', { name: 'Address or search' }))
    .toHaveValue('http://localhost:3021/');
  const openBefore = browser.result!.panes.map((pane) => pane.pane).sort();

  // Out-of-bounds ratios never reach the window.
  for (const ratio of [0.1, 0.9]) {
    const refused = await ask({ action: 'pane_split', pane: 'browser', ratio });
    expect(refused.type).toBe('error');
    expect(refused.message).toContain('0.2 to 0.8');
  }
  // Closing is not an agent action.
  const close = await ask({ action: 'pane_close', pane: 'git' });
  expect(close.type).toBe('error');

  for (const ratio of [0.3, 0.7]) {
    const split = await ask({ action: 'pane_split', pane: 'browser', ratio });
    expect(split.type, split.message).toBe('browser_agent');
    const panes = split.result!.panes;
    const target = panes.find((pane) => pane.kind === 'browser')!;
    // The neighbour shares the browser's row (a column split) and touches its edge.
    const neighbour = panes.find((pane) => pane !== target && Math.abs(pane.y - target.y) < 1 && Math.abs(pane.h - target.h) < 1
      && (Math.abs(pane.x + pane.w - target.x) < 1.5 || Math.abs(target.x + target.w - pane.x) < 1.5));
    expect(neighbour, JSON.stringify(panes)).toBeTruthy();
    const share = target.w / (target.w + neighbour!.w);
    expect(share).toBeGreaterThan(ratio - 0.06);
    expect(share).toBeLessThan(ratio + 0.06);
    // Every pane that was open is still open.
    expect(panes.map((pane) => pane.pane).sort()).toEqual(openBefore);
  }
  await expect(page.getByRole('region', { name: 'Git', exact: true })).toBeVisible();
});

test('a pane action with no desktop window fails clearly and quickly', async ({ page, openApp, daemon }) => {
  await prepare(page, false);
  await openApp();
  await page.locator('.chat-row').first().click();
  const started = Date.now();
  const reply = await page.request.post(`${daemon.base}/api/v1/command`, {
    headers: { Authorization: `Bearer ${daemon.token}` },
    data: { type: 'browser_agent', session_id: 'no-desktop-window', action: 'pane_open', pane: 'git' },
  }).then((response) => response.json());
  expect(reply.type).toBe('error');
  expect(reply.message).toContain('No Noyce Desktop window has this chat open');
  expect(Date.now() - started).toBeLessThan(10_000);
});
