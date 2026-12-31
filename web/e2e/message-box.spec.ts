// The message box: Up arrow brings back what was sent before and Down returns to what was
// half-written; a paste of 32 KB or more becomes a text attachment that can be put back. With
// suggested messages, the "/" menu and Find in chat, which use keys there too.
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { test as componentTest, type Page } from '@playwright/test';
import { componentFixture } from './component-fixture';
import { startDaemon, type Daemon } from './daemon';
import { AxeBuilder, expect, setTheme, test } from './fixtures';

const ID = '88888888-8888-4888-8888-888888888888';
const SHOT = '/n/attachments/chat/0123456789ab-shot.png';
const DOT = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
const SUGGESTED = 'Now add cherries at the end.';
const BIG = 'log line\n'.repeat(4000);

const box = (page: Page) => page.locator('#composer-input');
const chips = (page: Page) => page.getByRole('list', { name: 'Attached files' }).getByRole('listitem');
const putBack = (page: Page) => page.getByRole('button', { name: /^Put it in the message/ });
/** A paste of these words; false when the box took it over itself. */
const paste = (page: Page, words: string) => box(page).evaluate((el, text) => {
  const data = new DataTransfer();
  data.setData('text/plain', text);
  return el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
}, words);

test.describe('in a chat', () => {
  let daemon: Daemon;
  test.beforeAll(async () => {
    daemon = await startDaemon({ seedWith: async (home: string) => {
      const dir = path.join(home, 'claude', 'projects', '-work-box-demo');
      await mkdir(dir, { recursive: true });
      const shared = { cwd: '/work/box-demo', sessionId: ID, version: '2.1.358', entrypoint: 'cli', isSidechain: false };
      const rows = ['First message', `Second message\n\nAttached files:\n- ${SHOT}`, '/compare the two', 'Fourth message'].flatMap((content, n) => {
        const at = (s: number) => new Date(Date.now() - (600 - n * 60 - s) * 1000).toISOString();
        return [
          { ...shared, parentUuid: n ? `a${n - 1}` : null, type: 'user', uuid: `u${n}`, timestamp: at(0), message: { role: 'user', content } },
          { ...shared, parentUuid: `u${n}`, type: 'assistant', uuid: `a${n}`, requestId: `r${n}`, timestamp: at(2), message: { model: 'claude-opus-5', id: `m${n}`, type: 'message', role: 'assistant', stop_reason: 'end_turn', content: [{ type: 'text', text: `Answer ${n + 1}.` }] } },
        ];
      });
      await writeFile(path.join(dir, `${ID}.jsonl`), rows.map((row) => JSON.stringify(row)).join('\n') + '\n');
    } });
  });
  test.afterAll(async () => { await daemon?.stop(); });

  /** Opens the chat as one Noyce holds. Returns what was sent to it. */
  async function open(page: Page, suggestion: string | null = null) {
    const sent: { prompts: string[]; uploads: { filename: string; data_base64: string }[] } = { prompts: [], uploads: [] };
    await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
      const response = await route.fetch();
      const body = await response.json();
      for (const it of (Array.isArray(body) ? body : body.sessions) || []) Object.assign(it, { managed: true });
      await route.fulfill({ response, json: body });
    });
    await page.route('**/api/v1/sessions/*/prompt', (route) => {
      sent.prompts.push(route.request().postDataJSON().text);
      return route.fulfill({ json: {} });
    });
    await page.route('**/api/v1/command', (route) => {
      const request = route.request().postDataJSON();
      if (request.type === 'setup') return route.fulfill({ json: { type: 'setup', blocker: null, busy: null, hosted: true, agent: 'Claude Code', capabilities: { suggestions: true }, suggestion } });
      if (request.type === 'repo_file') return route.fulfill({ json: { type: 'repo_file', attachment: true, path: request.path, name: 'shot.png', kind: 'image', data_url: DOT } });
      if (request.type === 'upload_attachment') {
        sent.uploads.push(request);
        return route.fulfill({ json: { type: 'attachment_ack', workspace_path: '/n/attachments/chat/0123456789ab-Pasted_text.txt' } });
      }
      return route.fallback();
    });
    await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(`claude-code:${ID}`)}`);
    await expect(page.getByText('Answer 4.')).toBeVisible({ timeout: 30_000 });
    await box(page).click();
    return sent;
  }

  test('a file attached to an unsent message is still there after another page, until it is removed', async ({ page }) => {
    await open(page);
    const chat = new URL(page.url()).hash;
    const away = async () => {
      await page.evaluate(() => { location.hash = '#/automations'; });
      await expect(page.getByRole('heading', { level: 1, name: 'Automations' })).toBeVisible();
      await page.evaluate((hash) => { location.hash = hash; }, chat);
      await expect(box(page)).toBeVisible();
    };
    const attached = page.getByRole('list', { name: 'Attached files' });
    await page.locator('input.control-file').first().setInputFiles({ name: 'chat.png', mimeType: 'image/png', buffer: Buffer.from(DOT.split(',')[1], 'base64') });
    await expect(attached).toContainText('chat.png');
    await away();
    await expect(attached.getByRole('listitem')).toHaveCount(1);
    await expect(attached).toContainText('chat.png');
    await page.getByRole('button', { name: 'Remove chat.png' }).click();
    await away();
    await expect(attached).toHaveCount(0);
  });

  test('Up walks back newest first with its picture, and Down returns what was half-written', async ({ page }) => {
    await open(page);
    await page.locator('input.control-file').first().setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('pears') });
    await page.keyboard.type('half written');
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('Fourth message');
    await expect(chips(page)).toHaveCount(0);
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('/compare the two');
    // A recalled command opens no menu, so the arrows keep walking.
    await expect(page.getByRole('listbox', { name: 'Quick actions, skills and commands' })).toHaveCount(0);
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('Second message');
    await expect(chips(page)).toHaveText(['shot.png']);
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('First message');
    // Nothing older: it stays.
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('First message');
    for (const words of ['Second message', '/compare the two', 'Fourth message', 'half written']) {
      await page.keyboard.press('ArrowDown');
      await expect(box(page)).toHaveValue(words);
    }
    await expect(chips(page)).toHaveText(['notes.txt']);
    await expect(page.getByRole('status').filter({ hasText: 'Back to what you were writing.' })).toHaveCount(1);
  });

  test('only from the first or last line, wrapped ones too, with nothing selected', async ({ page }) => {
    await open(page);
    await page.keyboard.type('top');
    await page.keyboard.press('Shift+Enter');
    await page.keyboard.type('bottom');
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('top\nbottom');
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('Fourth message');
    await page.keyboard.press('ArrowDown');
    await expect(box(page)).toHaveValue('top\nbottom');
    const long = 'word '.repeat(80).trim();
    await box(page).fill(long);
    await page.keyboard.press('Control+End');
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue(long);
    await box(page).fill('pick me');
    await page.keyboard.press('Shift+ArrowLeft');
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('pick me');
  });

  test('a recalled message is sent as shown, and what was half-written comes back', async ({ page }) => {
    const sent = await open(page);
    await page.keyboard.type('not yet');
    await page.keyboard.press('ArrowUp');
    await page.keyboard.type(' once more');
    await page.keyboard.press('Enter');
    await expect(box(page)).toHaveValue('not yet');
    await expect.poll(() => sent.prompts).toEqual(['Fourth message once more']);
    // It is now the newest one sent.
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('Fourth message once more');
  });

  test('the suggestion, the "/" menu and Find in chat keep their keys', async ({ page }) => {
    await open(page, SUGGESTED);
    await expect(box(page)).toHaveAttribute('placeholder', SUGGESTED);
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('Fourth message');
    await page.keyboard.press('ArrowDown');
    await expect(box(page)).toHaveValue('');
    await expect(box(page)).toHaveAttribute('placeholder', SUGGESTED);
    await page.keyboard.press('Tab');
    await expect(box(page)).toHaveValue(SUGGESTED);
    await box(page).fill('/');
    await expect(page.getByRole('listbox', { name: 'Quick actions, skills and commands' }).getByRole('option').first()).toBeVisible();
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('/');
    await page.keyboard.press('Escape');
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('Fourth message');
    await page.keyboard.press('Control+f');
    const find = page.getByRole('textbox', { name: 'Find in this chat' });
    await expect(find).toBeFocused();
    await find.press('ArrowUp');
    await expect(box(page)).toHaveValue('Fourth message');
    await find.press('Escape');
    await box(page).click();
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('/compare the two');
  });

  test('a large paste is attached, can be put back, and is uploaded whole when sent', async ({ page }) => {
    const sent = await open(page);
    await page.keyboard.type('Read this: ');
    expect(await paste(page, 'short')).toBe(true);
    await expect(chips(page)).toHaveCount(0);
    expect(await paste(page, BIG)).toBe(false);
    await expect(chips(page)).toContainText(['Pasted text.txt']);
    await expect(box(page)).toHaveValue('Read this: ');
    await putBack(page).click();
    await expect(chips(page)).toHaveCount(0);
    await expect(box(page)).toHaveValue(`Read this: ${BIG}`);
    await expect(box(page)).toBeFocused();
    await box(page).fill('');
    await paste(page, BIG);
    await page.keyboard.press('Enter');
    await expect.poll(() => sent.prompts.length).toBe(1);
    expect(Buffer.from(sent.uploads[0].data_base64, 'base64').toString()).toBe(BIG);
    expect(sent.prompts[0]).toContain('Attached files:\n- /n/attachments/chat/0123456789ab-Pasted_text.txt');
  });
});

componentTest.describe('in the new-chat box, and on a phone', () => {
  let fixture: Awaited<ReturnType<typeof componentFixture>>;
  componentTest.beforeAll(async () => { fixture = await componentFixture('fixtures/composer.tsx'); });
  componentTest.afterAll(async () => { await fixture?.dispose(); });
  componentTest.beforeEach(async ({ page }) => {
    await page.route('http://composer.test/**', (route) => {
      const pathname = new URL(route.request().url()).pathname;
      if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
      if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
      return route.fulfill({ contentType: 'text/html', body: '<!doctype html><html lang="en"><title>Message box</title><meta name="viewport" content="width=device-width, initial-scale=1"><link rel="stylesheet" href="/app.css"><main><h1 class="sr-only">Message box</h1><div id="fixture" style="position:fixed;bottom:8px;left:8px;right:8px;max-width:700px;margin:auto"></div></main><script src="/fixture.js"></script></html>' });
    });
  });

  componentTest('brings back what was sent from it, with its picture after a reload', async ({ page }) => {
    await page.goto('http://composer.test/?started=1');
    await box(page).fill('Start the work');
    await page.keyboard.press('Enter');
    await expect(box(page)).toHaveValue('');
    await page.reload();
    await box(page).fill('next idea');
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('Start the work');
    await expect(chips(page)).toHaveText(['shot.png']);
    await page.keyboard.press('ArrowDown');
    await expect(box(page)).toHaveValue('next idea');
    await expect(chips(page)).toHaveCount(0);
  });

  componentTest('a recalled message that was not sent is back, with what was half-written still behind it', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('noyce-sent:', JSON.stringify([{ text: 'old one', at: 1 }])));
    await page.goto('http://composer.test/?failSend=1');
    await box(page).fill('half');
    await page.keyboard.press('ArrowUp');
    await expect(box(page)).toHaveValue('old one');
    await page.keyboard.press('Enter');
    // The half-written words come back at once, and give way again when the send fails.
    await expect(box(page)).toHaveValue('old one');
    await expect.poll(() => page.evaluate(() => (window as unknown as { fixtureSends: unknown[] }).fixtureSends.length)).toBe(1);
    await page.waitForTimeout(300);
    await expect(box(page)).toHaveValue('old one');
    await page.keyboard.press('ArrowDown');
    await expect(box(page)).toHaveValue('half');
  });

  componentTest('locks launch controls until the request finishes and restores a failed draft', async ({ page }) => {
    await page.goto('http://composer.test/?holdSend=1');
    const message = page.getByRole('textbox', { name: 'Message' });
    await message.fill('Start once');
    await message.press('Enter');
    await expect(message).toBeDisabled();
    await expect(page.getByRole('status').filter({ hasText: 'Starting the agent...' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Attach files' })).toBeDisabled();
    await page.keyboard.press('Enter');
    const output = await page.evaluate(() => {
      const fixture = window as unknown as { fixtureSends: unknown[]; fixtureFinishSend: () => void };
      fixture.fixtureFinishSend();
      return fixture.fixtureSends.length;
    });
    expect(output).toBe(1);
    await expect(message).toBeEnabled();
    await expect(page.getByText('Starting the agent...')).toHaveCount(0);
    await expect(message).toBeFocused();
    await expect(message).toHaveValue('Start once');
    await expect(page.getByRole('button', { name: 'Attach files' })).toBeVisible();
  });

  for (const width of [320, 390]) {
    componentTest.describe(`${width}px phone`, () => {
      componentTest.use({ viewport: { width, height: 700 }, hasTouch: true, isMobile: true });
      componentTest('the pasted file fits, its buttons are a finger wide, and axe passes in both themes', async ({ page }) => {
        await page.goto('http://composer.test/?phone=1');
        await box(page).click();
        await paste(page, BIG);
        for (const button of [putBack(page), page.getByRole('button', { name: 'Remove Pasted text.txt' })]) {
          const at = (await button.boundingBox())!;
          expect(Math.min(at.width, at.height)).toBeGreaterThanOrEqual(44);
          expect(at.x + at.width).toBeLessThanOrEqual(width);
        }
        for (const theme of ['light', 'dark']) {
          await setTheme(page, theme);
          const { violations } = await new AxeBuilder({ page }).include('.composer').analyze();
          expect(violations.flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.html}`)), theme).toEqual([]);
        }
        await putBack(page).tap();
        await expect(box(page)).toHaveValue(BIG);
      });
    });
  }
});
