import { test as base, expect } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';

interface Fixtures {
  /** Opens the app the way the desktop shell does and waits until it is interactive. */
  openApp: (hash?: string) => Promise<void>;
}

/** One real daemon per worker; every test opens the app in a fresh browser context. */
export const test = base.extend<Fixtures, { daemon: Daemon }>({
  daemon: [
    async ({}, use) => {
      const daemon = await startDaemon();
      await use(daemon);
      await daemon.stop();
    },
    { scope: 'worker' },
  ],
  // CI machines have no agent CLIs, and a new chat with none shows a setup card instead of the
  // message box (issue #709). Unless a test answers the catalog itself, the test daemon's console
  // runs as on a developer's computer with Claude Code installed.
  page: async ({ page, daemon }, use) => {
    await page.route(`${daemon.base}/api/v1/model-catalog**`, async (route) => {
      const response = await route.fetch();
      const json = await response.json() as { providers?: { agent?: string; installed?: boolean | null }[] };
      for (const p of json.providers ?? []) if (p.agent === 'claude' && p.installed === false) p.installed = true;
      await route.fulfill({ response, json });
    });
    await use(page);
  },
  openApp: async ({ page, daemon }, use) => {
    await use(async (hash = '') => {
      await page.goto(`${daemon.consoleUrl}${hash}`);
      await expect(page.locator('.app')).toBeVisible();
    });
    // The console keeps polling; a route handler still awaiting a response when the test ends
    // would fail with "Response has been disposed". Let in-flight handlers finish quietly.
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  },
});

export { expect };
