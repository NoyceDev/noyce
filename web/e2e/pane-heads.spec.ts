import path from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { componentFixture } from './component-fixture';
import { expectCloseEndsFirstRow, setWidth } from './pane-head';

// The headers of the workspace's panes, by themselves: the real panes with the controls the workspace
// puts in their headers, no daemon. A header holds the pane's name, its controls and Close. At any
// width a pane can have, and on a phone, the name keeps some room, every control can be pressed and
// Close ends the first row.
// Issue 1065: the headers with more than a name and icons (End shell, Pause all, Resume all and New
// plan; the chat pane's Find, Share, Export and Open as main chat; the agent graph's summary) were
// one row at any width, so in a narrow pane the name was gone and then the last controls, Close
// first, were past the pane's edge. They wrap under the name now. The browser's header stays one
// row: the name of its profile shortens.

let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { test.setTimeout(120_000); fixture = await componentFixture('fixtures/pane-heads.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

const button = (name: string | RegExp) => (head: Locator) => head.getByRole('button', { name, exact: typeof name === 'string' });
/** Each pane of the fixture: what to call it, its Close, and the controls of its header that must stay in reach. */
const PANES: Record<string, { name: string; close: string | RegExp; controls: ((head: Locator) => Locator)[]; phoneOnly?: ((head: Locator) => Locator)[] }> = {
  shell: { name: 'a workspace shell', close: 'Hide terminal', controls: [button('New terminal'), button('End shell')] },
  agent: { name: "the agent's terminal", close: 'Hide terminal', controls: [] },
  workers: { name: 'Workers with some running and one paused', close: 'Close Workers', controls: [button('Pause all workers'), button('Resume all workers'), button('New plan'), button('Refresh workers')] },
  chat: { name: 'another chat as a pane', close: /^Close chat pane/, controls: [button(/^Find in chat/), button('Share chat'), (head) => head.locator('details.chat-export > summary'), button('Open as main chat')] },
  side: { name: 'a side chat that is starting', close: /^Close chat pane/, controls: [] },
  browser: { name: 'the browser with a long profile name', close: 'Close preview', controls: [(head) => head.locator('.browser-profile-chip')], phoneOnly: [button(/^Tabs \(/)] },
  graph: { name: 'the agent graph', close: 'Close Agent graph', controls: [(head) => head.locator('.ag-summary')] },
  pr: { name: 'a pull request', close: 'Close pull request tab', controls: [button('Refresh PR #512'), (head) => head.getByRole('link', { name: 'Open on GitHub' })] },
  prnew: { name: 'a new pull request', close: 'Close tab', controls: [button('Refresh')] },
  plugin: { name: "a plugin's panel", close: 'Close Release notes', controls: [button('Reload Release notes')] },
  task: { name: 'a background task', close: /^Close npm run/, controls: [] },
};

async function openPane(page: Page, pane: string, phone = false) {
  // A secure origin, as the app has: the browser pane needs it.
  await page.route('https://pane-heads.test/**', (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript; charset=utf-8' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css; charset=utf-8' });
    // The terminal's own drawing is not part of this: its header is.
    if (pathname.startsWith('/vendor/')) return route.fulfill({ status: 404, body: '' });
    return route.fulfill({ contentType: 'text/html; charset=utf-8', body: '<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"></head><body><div id="root"></div><script src="/fixture.js"></script></body></html>' });
  });
  await page.goto(`https://pane-heads.test/?pane=${pane}`);
  const head = page.locator('.diff-head');
  await expect(head.getByRole('button', { name: PANES[pane].close })).toBeVisible();
  for (const control of controlsOf(pane, phone)) await expect(control(head)).toBeVisible();
  return head;
}
const controlsOf = (pane: string, phone: boolean) => [...PANES[pane].controls, ...(phone ? PANES[pane].phoneOnly ?? [] : [])];

/** Every control of the header, and Close, is where a press reaches it. */
async function expectInReach(head: Locator, pane: string, phone = false) {
  for (const control of controlsOf(pane, phone)) await control(head).click({ trial: true });
  await head.getByRole('button', { name: PANES[pane].close }).click({ trial: true });
}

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
          if (width >= 700) expect(row.wrapped, `${width} px: nothing wraps in a wide pane`).toEqual([]);
          if (width === 320) await expectInReach(head, pane);
        }
        // In the narrowest pane the controls that wrapped are under the name, where they can be pressed.
        await expectInReach(head, pane);
      });
    });
  }
  for (const width of [390, 320]) {
    test.describe(`${name}, a phone ${width} px wide`, () => {
      test.use({ hasTouch: true, isMobile: true, viewport: { width, height: 800 } });
      test('Close ends the first row of the header', async ({ page }) => {
        const head = await openPane(page, pane, true);
        await expectCloseEndsFirstRow(head, `${width} px`);
        await expectInReach(head, pane, true);
      });
    });
  }
}
