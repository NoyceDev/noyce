import AxeBuilder from '@axe-core/playwright';
import fs from 'node:fs';
import path from 'node:path';
import { test, expect } from './fixtures';

function writeShot(dir: string | undefined, name: string) {
  return dir ? path.join(dir, name) : undefined;
}

async function openBrowser(page: import('@playwright/test').Page, width: number) {
  if (width === 1440) {
    await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Browser', exact: true }).click();
  } else {
    if (width === 390) await page.getByRole('button', { name: 'Chats', exact: true }).click();
    await page.locator('.chat-row').first().click();
    // Phones and tablets start with the Overview closed.
    await page.getByRole('button', { name: 'Show overview', exact: true }).click();
    await page.getByRole('complementary', { name: 'Overview' }).getByRole('button', { name: /^Browser\b/ }).click();
  }
  return page.getByRole('region', { name: 'Browser preview' });
}

const seedQaData = async (page: import('@playwright/test').Page, opts: { stress?: boolean; errorMode?: '' | 'offline' | 'refused' } = {}) => {
  await page.route('**/app/app.js', (route) => route.fulfill({
    path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'),
    contentType: 'text/javascript',
  }));
  await page.route('**/app/app.css', (route) => route.fulfill({
    path: path.resolve(__dirname, '../app-ui/app.css'),
    contentType: 'text/css',
  }));

  const now = Date.now();
  const bookmarks = opts.stress
    ? Array.from({ length: 12 }, (_, i) => ({
      url: `https://service-${i + 1}.acme.dev/docs`,
      title: i === 0 ? 'Production Telemetry & Incident Runbooks Very Long Name' : `Acme Service ${i + 1}`,
      favicon: '',
      time: now - i * 1000,
    }))
    : [
      { url: 'https://noyce.dev/docs', title: 'Noyce Documentation', favicon: '', time: now - 5000 },
      { url: 'https://github.com/NoyceDev/noyce', title: 'GitHub · NoyceDev', favicon: '', time: now - 4000 },
      { url: 'http://localhost:3000/dashboard', title: 'Local Dashboard', favicon: '', time: now - 3000 },
      { url: 'https://linear.app/', title: 'Linear Issues', favicon: '', time: now - 2000 },
    ];

  const visits = opts.stress
    ? Array.from({ length: 10 }, (_, i) => ({
      id: `v-${i}`,
      url: `https://api-${i + 1}.acme.dev/v2/health`,
      title: `API Cluster ${i + 1} Health & Latency`,
      favicon: '',
      time: now - i * 60_000,
    }))
    : [
      { id: 'v1', url: 'https://noyce.dev/docs/remote', title: 'Remote Setup Guide', favicon: '', time: now - 120_000 },
      { id: 'v2', url: 'http://localhost:5173/settings', title: 'Vite Preview App', favicon: '', time: now - 240_000 },
      { id: 'v3', url: 'https://react.dev/reference', title: 'React API Reference', favicon: '', time: now - 360_000 },
      { id: 'v4', url: 'https://docs.rs/axum', title: 'axum - Rust Docs', favicon: '', time: now - 480_000 },
    ];

  const servers = opts.stress
    ? [
      { port: 3000, url: 'http://localhost:3000/', process: 'next-server', trust: 'exact' },
      { port: 3001, url: 'http://localhost:3001/', process: 'vite', trust: 'exact' },
      { port: 4173, url: 'http://localhost:4173/', process: 'playwright', trust: 'exact' },
      { port: 5173, url: 'http://localhost:5173/', process: 'node', trust: 'exact' },
      { port: 5432, url: 'http://localhost:5432/', process: 'postgres', trust: 'exact' },
      { port: 8080, url: 'http://localhost:8080/', process: 'noyce-worker', trust: 'exact' },
      { port: 8787, url: 'http://localhost:8787/', process: 'wrangler', trust: 'exact' },
      { port: 9000, url: 'http://localhost:9000/', process: 'storybook', trust: 'exact' },
    ]
    : [
      { port: 3000, url: 'http://localhost:3000/', process: 'next-dev', trust: 'exact' },
      { port: 5173, url: 'http://localhost:5173/', process: 'vite', trust: 'exact' },
      { port: 8787, url: 'http://localhost:8787/', process: 'wrangler-relay', trust: 'exact' },
    ];

  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    if (body.type === 'local_ports') {
      return route.fulfill({ json: { type: 'local_ports', servers } });
    }
    if (body.type === 'browser_library') {
      if (body.action === 'bookmark_list') return route.fulfill({ json: { type: 'browser_library', entries: bookmarks } });
      if (body.action === 'list') return route.fulfill({ json: { type: 'browser_library', entries: visits } });
      if (body.action === 'tabs_load') return route.fulfill({ json: { type: 'browser_library', state: null } });
      return route.fulfill({ json: { type: 'browser_library' } });
    }
    if (body.type === 'profiles_list') {
      return route.fulfill({
        json: {
          type: 'profiles_list',
          active_profile_id: 'work',
          profiles: [
            { id: 'default', name: 'Personal', color: '#3b82f6', is_default: true },
            { id: 'work', name: 'Work', color: '#f97316', is_default: false },
          ],
        },
      });
    }
    return route.continue();
  });

  await page.addInitScript((errorMode) => {
    const views = new Map<string, string>();
    Object.defineProperty(window, 'noyceDesktop', {
      value: {
        browser: {
          open: async ({ paneId, url }: { paneId: string; url: string }) => { views.set(paneId, url); return { url }; },
          navigate: async (url: string, paneId: string) => { views.set(paneId, url); return url; },
          setBounds: async () => {},
          setVisible: async () => {},
          history: async () => {},
          close: async (paneId: string) => { views.delete(paneId); },
          state: async (paneId: string) => {
            const url = views.get(paneId) || '';
            if (errorMode === 'offline') {
              return {
                url: '', loading: false, loadProgress: 0, canGoBack: false, canGoForward: false,
                error: 'You appear to be offline.', errorCategory: 'offline', errorCode: 'ERR_INTERNET_DISCONNECTED', failedUrl: url || 'https://noyce.dev/docs',
                title: '', favicon: '', zoom: 1, find: { query: '', matches: 0, active: 0 }, events: [],
              };
            }
            if (errorMode === 'refused') {
              return {
                url: '', loading: false, loadProgress: 0, canGoBack: false, canGoForward: false,
                error: 'Could not load the page because nothing is listening at this address. Start the development server or check its port.',
                errorCategory: 'refused', errorCode: 'ERR_CONNECTION_REFUSED', failedUrl: url || 'http://localhost:4321/',
                title: '', favicon: '', zoom: 1, find: { query: '', matches: 0, active: 0 }, events: [],
              };
            }
            const loading = url.includes('loading-demo');
            return {
              url, loading, loadProgress: loading ? 0.62 : 1,
              canGoBack: true, canGoForward: false, error: '', errorCategory: '', errorCode: '', failedUrl: '',
              title: loading ? 'Building Workspace Graph...' : 'Dashboard · Acme Staging',
              favicon: '', zoom: 1, find: { query: '', matches: 0, active: 0 }, events: [],
            };
          },
          find: async () => {}, stopFind: async () => {}, zoom: async () => 1, print: async () => {}, devTools: async () => {},
          downloads: async () => [], cancelDownload: async () => {}, openDownload: async () => {}, showDownload: async () => {}, clearFinishedDownloads: async () => {}, clearData: async () => {},
        },
      },
    });
  }, opts.errorMode || '');
};

test('PR 4B-UI QA: Normal Browser Start Page (1440px Dark & Light, WCAG AA)', async ({ page, openApp }) => {
  const qaDir = process.env.NOYCE_BROWSER_QA_DIR;
  if (qaDir) fs.mkdirSync(qaDir, { recursive: true });

  await page.setViewportSize({ width: 1440, height: 900 });
  await seedQaData(page);
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Browser', exact: true }).click();
  const pane = page.getByRole('region', { name: 'Browser preview' });
  await expect(pane.getByRole('region', { name: 'Project previews' }).getByRole('button', { name: /localhost:3000/ })).toBeVisible();
  await expect(pane.getByRole('region', { name: 'Pinned bookmarks' }).getByRole('button', { name: /^Noyce Documentation/ })).toBeVisible();

  await page.evaluate(() => { document.documentElement.dataset.theme = 'dark'; });
  const darkAxe = await new AxeBuilder({ page }).include('.browser-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(darkAxe.violations).toEqual([]);
  const startDark = writeShot(qaDir, 'browser-start-1440-dark.png');
  if (startDark) await pane.screenshot({ path: startDark });

  await page.evaluate(() => { document.documentElement.dataset.theme = 'light'; });
  const lightAxe = await new AxeBuilder({ page }).include('.browser-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(lightAxe.violations).toEqual([]);
  const startLight = writeShot(qaDir, 'browser-start-1440-light.png');
  if (startLight) await pane.screenshot({ path: startLight });
});

for (const width of [1440, 960, 390]) {
test(`PR 4B-UI QA: Stress Browser at ${width}px (Dark & Light, WCAG AA)`, async ({ page, openApp }) => {
  const qaDir = process.env.NOYCE_BROWSER_QA_DIR;
  if (qaDir) fs.mkdirSync(qaDir, { recursive: true });

  await page.setViewportSize({ width, height: width === 1440 ? 900 : 844 });
  await seedQaData(page, { stress: true });
  await openApp();
  const pane = await openBrowser(page, width);

  for (let i = 0; i < 7; i++) {
    if (width === 390) await pane.getByRole('button', { name: /^Tabs \(/ }).click();
    await pane.locator('.browser-new-tab').click();
  }
  await expect(pane.locator('.browser-tab')).toHaveCount(8);

  const address = pane.getByRole('textbox', { name: 'Address or search' });
  await address.fill('https://loading-demo.acme.dev/build');
  await address.press('Enter');
  await expect(pane.locator('.browser-progress-bar')).toBeVisible();
  if (width === 390) await pane.getByRole('button', { name: /^Tabs \(/ }).click();
  await expect(pane.locator('.browser-tab-spinner')).toBeVisible();

  // Open 9th tab (Start Page at cap with 8 dev servers + 12 bookmarks) and trigger autocomplete dropdown.
  await pane.locator('.browser-new-tab').click();
  if (width === 390) await pane.getByRole('button', { name: /^Tabs \(/ }).click();
  await expect(pane.locator('.browser-new-tab')).toBeDisabled();
  if (width === 390) await pane.getByRole('button', { name: /^Tabs \(/ }).click();
  await address.focus();
  await address.fill('acme');
  await expect(pane.getByRole('listbox', { name: /Suggestions/ })).toBeVisible();

  for (const theme of ['dark', 'light']) {
    await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
    const stressAxe = await new AxeBuilder({ page }).include('.browser-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
    expect(stressAxe.violations).toEqual([]);
    const stressShot = writeShot(qaDir, `browser-stress-${width}-${theme}.png`);
    if (stressShot) await pane.screenshot({ path: stressShot });
  }
});
}

test('PR 4B-UI QA: Themed Offline Error page (Dark, WCAG AA)', async ({ page, openApp }) => {
  const qaDir = process.env.NOYCE_BROWSER_QA_DIR;
  if (qaDir) fs.mkdirSync(qaDir, { recursive: true });

  await page.setViewportSize({ width: 1440, height: 900 });
  await seedQaData(page, { errorMode: 'offline' });
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Browser', exact: true }).click();
  const pane = page.getByRole('region', { name: 'Browser preview' });
  await pane.getByRole('textbox', { name: 'Search web or enter address' }).fill('https://noyce.dev/docs');
  await pane.getByRole('textbox', { name: 'Search web or enter address' }).press('Enter');
  await expect(pane.getByRole('region', { name: 'You are offline' })).toBeVisible();
  await page.evaluate(() => { document.documentElement.dataset.theme = 'dark'; });
  const offAxe = await new AxeBuilder({ page }).include('.browser-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(offAxe.violations).toEqual([]);
  const offShot = writeShot(qaDir, 'browser-error-offline-1440-dark.png');
  if (offShot) await pane.screenshot({ path: offShot });
});

test('PR 4B-UI QA: Themed Connection Refused Error page with countdown (Light, WCAG AA)', async ({ page, openApp }) => {
  const qaDir = process.env.NOYCE_BROWSER_QA_DIR;
  if (qaDir) fs.mkdirSync(qaDir, { recursive: true });

  await page.setViewportSize({ width: 1440, height: 900 });
  await seedQaData(page, { errorMode: 'refused' });
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Browser', exact: true }).click();
  const pane = page.getByRole('region', { name: 'Browser preview' });
  await pane.getByRole('textbox', { name: 'Search web or enter address' }).fill('http://localhost:4321/');
  await pane.getByRole('textbox', { name: 'Search web or enter address' }).press('Enter');
  await expect(pane.getByRole('region', { name: 'Local server is not running' })).toBeVisible();
  await page.evaluate(() => { document.documentElement.dataset.theme = 'light'; });
  const refAxe = await new AxeBuilder({ page }).include('.browser-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(refAxe.violations).toEqual([]);
  const refShot = writeShot(qaDir, 'browser-error-refused-1440-light.png');
  if (refShot) await pane.screenshot({ path: refShot });
});

test('PR 4B-UI QA: Compact 960px chat Browser pane (Dark & Light, WCAG AA)', async ({ page, openApp }) => {
  const qaDir = process.env.NOYCE_BROWSER_QA_DIR;
  if (qaDir) fs.mkdirSync(qaDir, { recursive: true });

  await page.setViewportSize({ width: 960, height: 844 });
  await seedQaData(page);
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('button', { name: 'Show overview', exact: true }).click();
  await page.getByRole('complementary', { name: 'Overview' }).getByRole('button', { name: /^Browser\b/ }).click();
  const pane = page.getByRole('region', { name: 'Browser preview' });
  await expect(pane).toBeVisible();
  await page.evaluate(() => { document.documentElement.dataset.theme = 'dark'; });
  const compactAxe = await new AxeBuilder({ page }).include('.browser-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(compactAxe.violations).toEqual([]);
  const compactShot = writeShot(qaDir, 'browser-compact-960-dark.png');
  if (compactShot) await pane.screenshot({ path: compactShot });
  await page.evaluate(() => { document.documentElement.dataset.theme = 'light'; });
  const lightAxe = await new AxeBuilder({ page }).include('.browser-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(lightAxe.violations).toEqual([]);
  const lightShot = writeShot(qaDir, 'browser-compact-960-light.png');
  if (lightShot) await pane.screenshot({ path: lightShot });
});

test('PR 4B-UI QA: 390px Phone Browser viewport (Dark & Light, WCAG AA)', async ({ page, openApp }) => {
  const qaDir = process.env.NOYCE_BROWSER_QA_DIR;
  if (qaDir) fs.mkdirSync(qaDir, { recursive: true });

  await page.setViewportSize({ width: 390, height: 844 });
  await seedQaData(page);
  await openApp();
  await page.getByRole('button', { name: 'Chats', exact: true }).click();
  await page.locator('.chat-row').first().click();
  await page.getByRole('button', { name: 'Show overview', exact: true }).click();
  await page.getByRole('complementary', { name: 'Overview' }).getByRole('button', { name: /^Browser\b/ }).click();
  const pane = page.getByRole('region', { name: 'Browser preview' });
  await expect(pane).toBeVisible();

  await page.evaluate(() => { document.documentElement.dataset.theme = 'dark'; });
  const phoneDarkAxe = await new AxeBuilder({ page }).include('.browser-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(phoneDarkAxe.violations).toEqual([]);
  const phoneDark = writeShot(qaDir, 'browser-phone-390-dark.png');
  if (phoneDark) await page.screenshot({ path: phoneDark });

  await page.evaluate(() => { document.documentElement.dataset.theme = 'light'; });
  const phoneLightAxe = await new AxeBuilder({ page }).include('.browser-pane').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
  expect(phoneLightAxe.violations).toEqual([]);
  const phoneLight = writeShot(qaDir, 'browser-phone-390-light.png');
  if (phoneLight) await page.screenshot({ path: phoneLight });
});
