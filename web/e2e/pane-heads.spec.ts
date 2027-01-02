import path from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { componentFixture } from './component-fixture';
import { expectCloseEndsFirstRow, setWidth } from './pane-head';

// The headers of the terminal and Workers panes, by themselves: the real panes with the controls the
// workspace puts in their headers, no daemon. They hold buttons with words (End shell, Pause all,
// Resume all, New plan), which do not get narrower. In a narrow pane those wrap under the pane's name,
// and Close stays at the end of the first row (issue 1065: the header was one row at any width, so the
// name was gone and then the last buttons, Close first, were past the pane's edge).

let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { test.setTimeout(120_000); fixture = await componentFixture('fixtures/pane-heads.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

async function openPane(page: Page, pane: string) {
  await page.route('http://pane-heads.test/**', (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    // The terminal's own drawing is not part of this: its header is.
    if (pathname.startsWith('/vendor/')) return route.fulfill({ status: 404, body: '' });
    return route.fulfill({ contentType: 'text/html', body: '<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"></head><body><div id="root"></div><script src="/fixture.js"></script></body></html>' });
  });
  await page.goto(`http://pane-heads.test/?pane=${pane}`);
  const head = page.locator('.diff-head');
  await expect(head.getByRole('button', { name: PANES[pane].close })).toBeVisible();
  for (const button of PANES[pane].buttons) await expect(head.getByRole('button', { name: button, exact: true })).toBeVisible();
  return head;
}

const PANES: Record<string, { name: string; close: string; buttons: string[] }> = {
  shell: { name: 'a workspace shell', close: 'Hide terminal', buttons: ['New terminal', 'End shell'] },
  agent: { name: "the agent's terminal", close: 'Hide terminal', buttons: [] },
  workers: { name: 'Workers with some running and one paused', close: 'Close Workers', buttons: ['Pause all workers', 'Resume all workers', 'New plan', 'Refresh workers'] },
};

for (const [pane, { name }] of Object.entries(PANES)) {
  for (const touch of [false, true]) {
    test.describe(`${name}, ${touch ? 'buttons of touch size' : 'a mouse'}`, () => {
      test.use({ hasTouch: touch, viewport: { width: 1440, height: 800 } });
      test('Close ends the first row of the header from a wide pane to a narrow one', async ({ page }) => {
        const head = await openPane(page, pane);
        const stage = page.locator('#stage');
        for (let width = 900; width >= 280; width -= 10) {
          await setWidth(stage, width);
          const row = await expectCloseEndsFirstRow(head, `${width} px`);
          // While everything fits, the header is one row.
          if (width >= 600) expect(row.wrapped, `${width} px: nothing wraps in a wide pane`).toEqual([]);
        }
        // In the narrowest pane the buttons that wrapped are under the name, where they can be pressed.
        for (const button of PANES[pane].buttons) await head.getByRole('button', { name: button, exact: true }).click({ trial: true });
        await head.getByRole('button', { name: PANES[pane].close }).click({ trial: true });
      });
    });
  }
  for (const width of [390, 320]) {
    test.describe(`${name}, a phone ${width} px wide`, () => {
      test.use({ hasTouch: true, isMobile: true, viewport: { width, height: 800 } });
      test('Close ends the first row of the header', async ({ page }) => {
        const head = await openPane(page, pane);
        await expectCloseEndsFirstRow(head, `${width} px`);
        await head.getByRole('button', { name: PANES[pane].close }).click({ trial: true });
      });
    });
  }
}
