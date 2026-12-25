import path from 'node:path';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { AxeBuilder, setTheme, test as base, expect } from './fixtures';

// PDF, Word, PowerPoint and Excel files with a real daemon: attached, read by it, sent with a text
// for the agent, and shown. The files are made by fixtures/documents/make.py.

const folder = path.resolve(__dirname, '../../fixtures/documents');
const NAMES = ['brief.docx', 'talk.pptx', 'budget.xlsx', 'lease.pdf'];

/** Files can only be attached to a chat whose folder is there, and chats in the temp folder are hidden. */
const test = base.extend<object, { daemon: Daemon }>({
  daemon: [async ({}, use) => {
    const daemon = await startDaemon({ seedWith: async (home) => {
      const logs = path.join(home, 'claude', 'projects', '-shop');
      await mkdir(logs, { recursive: true });
      const sample = await readFile(path.resolve(__dirname, '../../fixtures/claude-code/v2.1/session_sample.jsonl'), 'utf8');
      await writeFile(path.join(logs, '11111111-1111-4111-8111-111111111111.jsonl'), sample.replaceAll('"/workspace/sample-project"', JSON.stringify(folder)));
    } });
    await use(daemon);
    await daemon.stop();
  }, { scope: 'worker' }],
});

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

/** Attaches the four files to a chat and sends them; the agent's side is the only thing not real. */
async function attached(page: Page, openApp: () => Promise<void>): Promise<string> {
  await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch();
    const json = await response.json();
    for (const row of json.sessions ?? json) row.managed = true;
    return route.fulfill({ response, json });
  });
  let sent = '';
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat(\?.*)?$/, (route) => route.fulfill({ json: sent
    ? [{ event_id: 'u-1', role: 'user', content: sent, tool_name: null, created_at: new Date().toISOString() }] : [] }));
  await page.route(/\/api\/v1\/sessions\/[^/]+\/prompt$/, (route) => {
    sent = route.request().postDataJSON().text;
    return route.fulfill({ json: { type: 'message_ack', sent: true } });
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  // The message box is drawn again once the chat is there.
  await expect(page.getByText('No messages yet')).toBeVisible();
  await page.locator('.composer input[type=file]').setInputFiles(NAMES.map((name) => path.join(folder, name)));
  await expect(page.getByRole('list', { name: 'Attached files' }).getByRole('listitem')).toHaveCount(4);
  await page.locator('.composer textarea').fill('Read these');
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  await expect.poll(() => sent).toContain('Attached files:');
  return sent;
}

async function open(page: Page, name: string) {
  await page.locator('.attach-chip', { hasText: name }).last().click();
  const file = page.getByRole('region', { name: new RegExp(`^File .*${name}$`) });
  await expect(file).toBeVisible();
  return file;
}

test('each document is attached with its text for the agent and shown with all that is in it', async ({ page, openApp, daemon }) => {
  const sent = await attached(page, openApp);
  // Every document has its text beside it, which any agent can read.
  const paths = sent.split('Attached files:\n')[1].split('\n').map((line) => line.slice(2));
  expect(paths.map((it) => it.replace(/^.*[\\/][0-9a-f]+-/, ''))).toEqual(NAMES.flatMap((name) => [name, `${name}.noyce.md`]));
  const texts = await Promise.all(paths.filter((it) => it.endsWith('.md')).map((it) => readFile(it, 'utf8')));
  expect(paths[0].startsWith(daemon.home)).toBe(true);
  expect(texts[0]).toContain('[inserted by Ana: 10 March]');
  expect(texts[1]).toContain('Speaker notes: Bring samples of the rye bread.');
  expect(texts[2]).toContain('50 (=B2*C2)');
  expect(texts[3]).toContain('Form field "tenant": Ana Mill');
  // People see the documents, not those texts.
  await expect(page.locator('.attach-chip')).toHaveCount(4);

  const word = await open(page, 'brief.docx');
  await expect(word.getByRole('heading', { name: 'Opening' })).toBeVisible();
  await expect(word.locator('ins')).toHaveText('10 March');
  await expect(word.locator('del')).toHaveText('3 March');
  await expect(word.locator('.doc-beside').filter({ hasText: 'Comment by Ben' })).toContainText('Is the lease signed?');
  await expect(word.getByText('Number 12, next to the bakery.')).toBeVisible();
  await expect(word.getByRole('cell', { name: 'Ana', exact: true })).toHaveAttribute('rowspan', '2');
  const picture = word.getByRole('img', { name: 'The shop front' });
  await picture.scrollIntoViewIfNeeded();
  await expect.poll(() => picture.evaluate((it: HTMLImageElement) => it.naturalWidth)).toBe(24);
  // A picture opens in the viewer that can send an area of it.
  await picture.click();
  await expect(word.getByRole('button', { name: 'Select area' })).toBeVisible();
  await word.getByRole('button', { name: 'Back to' }).click();
  await word.getByRole('button', { name: 'Close file' }).click();

  const slides = await open(page, 'talk.pptx');
  await expect(slides.getByRole('heading', { name: 'Why a shop' })).toBeVisible();
  await expect(slides.locator('[data-kind="notes"]')).toContainText('Bring samples of the rye bread.');
  await slides.getByRole('button', { name: 'Next slide' }).click();
  await expect(slides.getByText('Chart: Loaves sold')).toBeVisible();
  await expect(slides.getByRole('cell', { name: '1200' })).toBeVisible();
  await slides.getByRole('button', { name: 'Next slide' }).click();
  await expect(slides.getByText('This slide is hidden in the file.')).toBeVisible();
  await expect(slides.getByRole('button', { name: 'Next slide' })).toBeDisabled();
  await slides.getByRole('button', { name: 'Close file' }).click();

  const sheets = await open(page, 'budget.xlsx');
  await expect(sheets.locator('[data-cell="4:2"]')).toHaveText('50 =B2*C2');
  await expect(sheets.locator('[data-cell="4:4"]')).toHaveText('Not worked out yet =SUM(Totals)');
  await expect(sheets.locator('[data-cell="5:2"]')).toHaveText('2026-12-25');
  await expect(sheets.locator('[data-cell="1:6"]')).toHaveAttribute('colspan', '5');
  await expect(sheets.getByText('Cheaper at the mill?')).toBeVisible();
  await sheets.getByRole('button', { name: 'Next sheet' }).click();
  await expect(sheets.getByText('Showing 200 of 450 rows')).toBeVisible();
  await sheets.getByRole('button', { name: 'Show more' }).click();
  await expect(sheets.getByText('Showing 400 of 450 rows')).toBeVisible();
  await sheets.getByRole('button', { name: 'Show more' }).click();
  await expect(sheets.locator('[data-cell="2:450"]')).toHaveText('visit 450');
  await expect(sheets.getByRole('button', { name: 'Show more' })).toHaveCount(0);
  await sheets.getByRole('button', { name: 'Close file' }).click();

  const pdf = await open(page, 'lease.pdf');
  await expect(pdf.locator('.pdf-page canvas').first()).toBeVisible();
  await pdf.getByRole('button', { name: 'Text', exact: true }).click();
  await expect(pdf.getByText('due on the first.')).toBeVisible();
  await expect(pdf.getByText('Ask for 850.')).toBeVisible();
  await pdf.getByText('Bookmarks').click();
  await pdf.getByRole('button', { name: 'Rent by year' }).click();
  await expect(pdf.getByText('10,800')).toBeVisible();
  await pdf.getByRole('button', { name: 'Text', exact: true }).click();
  await expect(pdf.locator('.pdf-page canvas').first()).toBeVisible();
});

test('a selection in a slide or a sheet says where it is from', async ({ page, openApp }) => {
  await attached(page, openApp);
  const box = page.locator('.composer textarea');
  const quote = async (from: string, to: string) => {
    // A selection made with the keyboard or by touch, without a drag.
    await page.evaluate(([a, b]) => {
      const [start, end] = [document.querySelector(a)!, document.querySelector(b)!];
      const range = document.createRange();
      range.setStart(start, 0);
      range.setEnd(end, end.childNodes.length);
      window.getSelection()!.removeAllRanges();
      window.getSelection()!.addRange(range);
    }, [from, to]);
    await page.getByRole('toolbar', { name: 'Selected text' }).getByRole('button', { name: 'Quote' }).click();
  };
  const sheets = await open(page, 'budget.xlsx');
  await expect(sheets.locator('[data-cell="2:3"]')).toBeVisible();
  await quote('[data-cell="1:2"]', '[data-cell="2:3"]');
  await expect(box).toHaveValue(/budget\.xlsx`, sheet Costs, cells A2 to E3:\n\n> Flour[\s\S]*Yeast\s+0\.3/);
  await box.fill('');
  await sheets.getByRole('button', { name: 'Close file' }).click();
  await expect((await open(page, 'talk.pptx')).getByText('Fresh bread')).toBeVisible();
  await quote('.doc-item', '.doc-item');
  await expect(box).toHaveValue(/talk\.pptx`, slide 1:\n\n> Fresh bread/);
});

test('documents fit a phone and pass WCAG AA in both themes', async ({ page, openApp }) => {
  await attached(page, openApp);
  for (const size of [{ width: 1440, height: 900 }, { width: 390, height: 844 }]) {
    await page.setViewportSize(size);
    // A phone shows one thing at a time, here the overview.
    if (size.width < 720) await page.getByRole('button', { name: 'Back to chat' }).click();
    for (const name of ['brief.docx', 'budget.xlsx', 'talk.pptx']) {
      const file = await open(page, name);
      await expect(file.locator('.doc-block, .doc-table').first()).toBeVisible();
      const over = await file.locator('.doc-page').evaluate((el) => el.scrollWidth - el.clientWidth);
      expect(over, `${name} scrolls sideways only in its tables`).toBeLessThanOrEqual(0);
      for (const theme of ['dark', 'light']) {
        await setTheme(page, theme);
        const result = await new AxeBuilder({ page }).include('.doc-view').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
        expect(result.violations, `${name} ${theme} ${size.width}`).toEqual([]);
        if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${name}-${theme}-${size.width}.png` });
      }
      await file.getByRole('button', { name: 'Close file' }).click();
    }
  }
});
