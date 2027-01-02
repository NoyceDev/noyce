import path from 'node:path';
import { copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import type { Locator, Page } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { AxeBuilder, setTheme, test as base, expect } from './fixtures';

// Notebooks, data files, pictures and long logs with a real daemon: attached, read by it, sent with
// what the agent needs beside them, and shown. The files are made by fixtures/files/make.py.

const fixtures = path.resolve(__dirname, '../../fixtures');
const NAMES = ['bakery.ipynb', 'shop.db', 'visits.parquet', 'prices.csv', 'logo.svg', 'photo.tiff', 'photo.heic', 'page.html', 'goods.zip', 'letter.eml',
  'plan.odt', 'pitch.odp', 'costs.xls', 'note.rtf', 'bread.epub', 'sign.psd', 'goods.sketch', 'bakery.drawio', 'day.mmd', 'lease-scan.pdf', 'sign.png'];

const test = base.extend<object, { daemon: Daemon }>({
  daemon: [async ({}, use) => {
    // A project of its own. Chats in the temp folder are hidden, so it is not there.
    const results = path.resolve(__dirname, '../test-results');
    await mkdir(results, { recursive: true });
    const project = await mkdtemp(path.join(results, 'shop-'));
    const daemon = await startDaemon({ seedWith: async (home) => {
      for (const name of NAMES) await copyFile(path.join(fixtures, 'files', name), path.join(project, name));
      const line = (i: number) => (i === 43210 ? 'ERROR the oven is too hot' : `step ${i} went well, nothing to say about it`);
      await writeFile(path.join(project, 'bakery.log'), Array.from({ length: 60000 }, (_, i) => line(i + 1)).join('\n') + '\n');
      const logs = path.join(home, 'claude', 'projects', '-shop');
      await mkdir(logs, { recursive: true });
      const sample = await readFile(path.join(fixtures, 'claude-code/v2.1/session_sample.jsonl'), 'utf8');
      await writeFile(path.join(logs, '11111111-1111-4111-8111-111111111111.jsonl'), sample.replaceAll('"/workspace/sample-project"', JSON.stringify(project)));
    } });
    await use(daemon);
    await daemon.stop();
    await rm(project, { recursive: true, force: true });
  }, { scope: 'worker' }],
});

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

/** As a chat Noyce runs, which takes messages. */
async function managed(page: Page) {
  await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch();
    const json = await response.json();
    for (const row of json.sessions ?? json) row.managed = true;
    return route.fulfill({ response, json });
  });
}

async function attached(page: Page, openApp: () => Promise<void>): Promise<string> {
  await managed(page);
  let sent = '';
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat(\?.*)?$/, (route) => route.fulfill({ json: sent
    ? [{ event_id: 'u-1', role: 'user', content: sent, tool_name: null, created_at: new Date().toISOString() }] : [] }));
  await page.route(/\/api\/v1\/sessions\/[^/]+\/prompt$/, (route) => {
    sent = route.request().postDataJSON().text;
    return route.fulfill({ json: { type: 'message_ack', sent: true } });
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  await expect(page.getByText('No messages yet')).toBeVisible();
  await page.locator('.composer input[type=file]').setInputFiles(NAMES.map((name) => path.join(fixtures, 'files', name)));
  await expect(page.getByRole('list', { name: 'Attached files' }).getByRole('listitem')).toHaveCount(NAMES.length);
  await page.locator('.composer textarea').fill('Read these');
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  await expect.poll(() => sent, { timeout: 30000 }).toContain('Attached files:');
  return sent;
}

async function open(page: Page, name: string) {
  await page.locator('.attach-chip, .attach-thumb').and(page.locator(`[title$="${name}"]`)).last().click();
  const file = page.getByRole('region', { name: new RegExp(`^File .*${name}$`) });
  const pane = page.getByRole('button', { name: 'Open in pane' });
  await expect(file.or(pane).first()).toBeVisible();
  if (await pane.count()) await pane.click();
  await expect(file).toBeVisible();
  return file;
}
const close = (page: Page) => page.getByRole('button', { name: 'Close file' }).click();

/** Close ends the first row of the file's header, the row of the file's name, however many buttons wrap under it. */
async function expectCloseOnFirstRow(file: Locator, label: string) {
  const row = await file.locator(':scope > .diff-head').evaluate((head) => {
    const box = (el: Element) => el.getBoundingClientRect();
    const name = box(head.querySelector(':scope > .grow')!);
    const shut = box(head.querySelector('[aria-label="Close file"]')!);
    return { first: shut.top < name.bottom - 1 && shut.bottom > name.top + 1, fromEnd: Math.round(box(head).right - shut.right), sideways: head.scrollWidth - head.clientWidth };
  });
  expect(row.first, `${label}: Close file is on the first row`).toBe(true);
  expect(row.fromEnd, `${label}: Close file is at the end of the row`).toBeGreaterThanOrEqual(0);
  expect(row.fromEnd, `${label}: Close file is at the end of the row`).toBeLessThanOrEqual(20);
  expect(row.sideways, `${label}: the header does not scroll sideways`).toBeLessThanOrEqual(1);
}

/** Selects from the start of one element to the end of another and quotes it. */
async function quote(page: Page, from: string, to = from) {
  await page.evaluate(([a, b]) => {
    const range = document.createRange();
    const end = document.querySelector(b)!;
    range.setStart(document.querySelector(a)!, 0);
    range.setEnd(end, end.childNodes.length);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
  }, [from, to]);
  await page.getByRole('toolbar', { name: 'Selected text' }).getByRole('button', { name: 'Quote' }).click();
}

test('notebooks, data and pictures are attached with what the agent needs, and shown', async ({ page, openApp }) => {
  const sent = await attached(page, openApp);
  const paths = sent.split('Attached files:\n')[1].split('\n').map((line) => line.slice(2));
  const saved = paths.map((it) => it.replace(/^.*[\\/][0-9a-f]+-/, ''));
  for (const name of ['bakery.ipynb', 'shop.db', 'visits.parquet', 'prices.csv', 'logo.svg', 'page.html']) expect(saved).toContain(`${name}.noyce.md`);
  for (const name of ['logo.svg', 'photo.tiff']) expect(saved).toContain(`${name}.noyce.png`);
  // The system or a tool opens it; where neither can, the agent and the person read why.
  const opens = saved.includes('photo.heic.noyce.png') || saved.includes('photo.heic.noyce.jpg');
  if (!opens) expect(saved).toContain('photo.heic.noyce.md');
  await expect(page.locator('.attach-chip, .attach-thumb')).toHaveCount(NAMES.length);

  const book = await open(page, 'bakery.ipynb');
  await expect(book.getByRole('heading', { name: 'Bakery' })).toBeVisible();
  await expect(book.getByText('In [1]')).toBeVisible();
  await expect(book.getByRole('cell', { name: 'Tuesday' })).toBeVisible();
  await expect(book.getByText('4,800 lines are left out')).toBeAttached();
  const plot = book.getByRole('img', { name: 'Out [2]' });
  await plot.scrollIntoViewIfNeeded();
  await expect.poll(() => plot.evaluate((it: HTMLImageElement) => it.naturalWidth)).toBeGreaterThan(0);
  await close(page);

  const data = await open(page, 'shop.db');
  await data.getByRole('combobox', { name: 'Choose a table' }).click();
  await page.getByRole('option', { name: 'daily visits' }).click();
  await expect(data.getByRole('columnheader', { name: 'visitors' })).toContainText('INTEGER, default 0');
  await expect(data.getByText('Showing the first 200 of 1,200 rows.')).toBeVisible();
  await quote(page, '[data-cell="1:2"]', '[data-cell="3:4"]');
  await expect(page.locator('.composer textarea')).toHaveValue(/shop\.db`, table daily visits, rows 2 to 4:/);
  await page.locator('.composer textarea').fill('');
  await close(page);

  const rows = await open(page, 'visits.parquet');
  await expect(rows.getByRole('columnheader', { name: 'city' })).toBeVisible();
  await expect(rows.getByText('Showing the first 200 of 48,000 rows.')).toBeVisible();
  await close(page);

  const prices = await open(page, 'prices.csv');
  await expect(prices.getByRole('cell', { name: 'Meyer; Sohn' })).toBeVisible();
  await prices.getByRole('button', { name: 'Source' }).click();
  await expect(prices.locator('.code-view')).toContainText('München');
  await close(page);

  const logo = await open(page, 'logo.svg');
  await expect(logo.getByRole('button', { name: 'Select area' })).toBeVisible();
  await logo.getByRole('button', { name: 'Text', exact: true }).click();
  await expect(logo.getByText('Rye and more')).toBeVisible();
  await close(page);

  const photo = await open(page, 'photo.tiff');
  await expect(photo.getByRole('button', { name: 'Select area' })).toBeVisible();
  await close(page);

  const goods = await open(page, 'goods.zip');
  await expect(goods.getByText('6 files,')).toBeVisible();
  await goods.getByRole('button', { name: /docs\/brief\.docx/ }).click();
  await expect(goods.getByRole('heading', { name: 'Opening' })).toBeVisible();
  await quote(page, '.doc-page p');
  await expect(page.locator('.composer textarea')).toHaveValue(/goods\.zip`, docs\/brief\.docx:/);
  await page.locator('.composer textarea').fill('');
  await goods.getByRole('button', { name: /goods\.zip$/ }).click();
  await goods.getByRole('button', { name: /photo\.bmp/ }).click();
  const inside = goods.getByRole('img', { name: 'photo.bmp' });
  await expect.poll(() => inside.evaluate((it: HTMLImageElement) => it.naturalWidth)).toBeGreaterThan(0);
  await goods.getByRole('button', { name: /goods\.zip$/ }).click();
  await goods.getByRole('button', { name: /blob\.bin/ }).click();
  await expect(goods.getByRole('cell', { name: '1.0 KB (1,024 bytes)' })).toBeVisible();
  await close(page);

  const letter = await open(page, 'letter.eml');
  await expect(letter.getByText('From: Ana Mill <ana@example.com>')).toBeVisible();
  const front = letter.getByRole('img', { name: 'The shop' });
  await expect.poll(() => front.evaluate((it: HTMLImageElement) => it.naturalWidth)).toBeGreaterThan(0);
  await letter.getByRole('button', { name: /The first question/ }).click();
  await expect(letter.getByText('How much is the rye?')).toBeVisible();
  await close(page);

  for (const [name, words] of [['plan.odt', 'Plan for München'], ['pitch.odp', 'A bakery on the corner'], ['costs.xls', 'Flour'], ['note.rtf', 'Grüße aus München'], ['bread.epub', 'Start with rye.'], ['bakery.drawio', 'Shelf für Brot'], ['day.mmd', 'flowchart']]) {
    const file = await open(page, name);
    await expect(file.getByText(words, { exact: false }).first()).toBeVisible();
    await close(page);
  }

  for (const [name, alt] of [['sign.psd', 'All layers together'], ['goods.sketch', 'The preview in the file']]) {
    const file = await open(page, name);
    const front = file.getByRole('img', { name: alt });
    await expect.poll(() => front.evaluate((it: HTMLImageElement) => it.naturalWidth)).toBeGreaterThan(0);
    await close(page);
  }

  // Each system has its own text recognition; without any, what to install is said.
  const read = /Read from a scan, may contain mistakes|Nothing on this computer reads the words in pictures/;
  for (const [name, words] of [['lease-scan.pdf', /Rent for the oven/], ['sign.png', /Closed on Monday/]] as const) {
    const file = await open(page, name);
    await file.getByRole('button', { name: 'Text', exact: true }).click();
    await expect(file.getByText(read).first()).toBeVisible({ timeout: 60000 });
    if (await file.getByText(/may contain mistakes/).count()) await expect(file.getByText(words)).toBeVisible();
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${name}-text-1440.png` });
    await close(page);
  }

  const phone = await open(page, 'photo.heic');
  await expect(opens ? phone.getByRole('button', { name: 'Select area' }) : phone.getByText('Nothing on this computer opens HEIC')).toBeVisible();
});

async function openLog(page: Page, openApp: () => Promise<void>) {
  await managed(page);
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('button', { name: 'Files', exact: true }).click();
  await page.getByRole('button', { name: 'bakery.log' }).click();
  const log = page.getByRole('region', { name: /^File .*bakery\.log$/ });
  await expect(log.getByText('Lines 1 to 1,000 of 60,000')).toBeVisible();
  return log;
}

test('a long log is searched and read in pieces', async ({ page, openApp }) => {
  const log = await openLog(page, openApp);
  await log.getByRole('button', { name: 'Show more' }).click();
  await expect(log.getByText('Lines 1 to 2,000 of 60,000')).toBeVisible();
  await log.getByRole('searchbox').fill('error');
  await log.getByRole('button', { name: 'Search' }).click();
  await expect(log.getByText('1 line has "error"')).toBeVisible();
  await quote(page, '[data-line="43210"] code');
  await expect(page.locator('.composer textarea')).toHaveValue(/bakery\.log`, line 43210:[\s\S]*ERROR the oven is too hot/);
  await log.getByRole('button', { name: 'Show line 43210' }).click();
  await expect(log.getByText('Lines 43,190 to 44,189 of 60,000')).toBeVisible();
  await expect(log.locator('[data-line="43211"]')).toBeVisible();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/bakery.log.png` });
});

test('the viewers fit a phone and pass WCAG AA in both themes', async ({ page, openApp }) => {
  test.setTimeout(240_000);
  await attached(page, openApp);
  const check = async (name: string, width: number) => {
    for (const theme of ['dark', 'light']) {
      await setTheme(page, theme);
      const result = await new AxeBuilder({ page }).include('.file-body').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
      expect(result.violations, `${name} ${theme} ${width}`).toEqual([]);
      if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${name}-${theme}-${width}.png` });
    }
  };
  for (const size of [{ width: 1440, height: 900 }, { width: 390, height: 844 }]) {
    await page.setViewportSize(size);
    if (size.width < 720) await page.getByRole('button', { name: 'Back to chat' }).click();
    for (const name of ['bakery.ipynb', 'shop.db', 'visits.parquet', 'prices.csv', 'photo.tiff', 'goods.zip', 'letter.eml', 'plan.odt', 'bread.epub', 'costs.xls', 'sign.psd', 'bakery.drawio']) {
      const file = await open(page, name);
      await expect(file.locator('.doc-block, .doc-table, .img-stage img, img').first()).toBeVisible();
      const over = await file.evaluate((el) => { const it = el.querySelector('.doc-page') ?? el; return it.scrollWidth - it.clientWidth; });
      expect(over, `${name} scrolls sideways only in its tables`).toBeLessThanOrEqual(0);
      await expectCloseOnFirstRow(file, `${name} ${size.width}`);
      await check(name, size.width);
      await close(page);
    }
  }
});
