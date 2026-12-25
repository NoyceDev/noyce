import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { SELECTS } from '../app-ui/ui/send-to-agent';
import { AxeBuilder, test, expect } from './fixtures';

// A new chat has no message box on a computer without an agent, as the CI machines are.
test.use({ claudeInstalled: true });

// Select to agent: every kind of file Noyce shows can be selected from, and what is selected lands
// in the chat's message box with the file's path and its lines, page or area. The samples below
// must cover every kind in SELECTS, so a new viewer without this fails here.

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

/** A one-page PDF that says `words`. */
function pdf(words: string): string {
  const stream = `BT /F1 24 Tf 40 120 Td (${words}) Tj ET`;
  const parts = ['<< /Type /Catalog /Pages 2 0 R >>', '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
    '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>',
    `<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`, '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>'];
  let out = '%PDF-1.4\n';
  const at = parts.map((part, i) => { const start = out.length; out += `${i + 1} 0 obj\n${part}\nendobj\n`; return start; });
  const table = out.length;
  out += `xref\n0 6\n0000000000 65535 f \n${at.map((n) => `${String(n).padStart(10, '0')} 00000 n \n`).join('')}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n${table}\n%%EOF`;
  return `data:application/pdf;base64,${Buffer.from(out).toString('base64')}`;
}
const svg = (w: number, h: number) => `data:image/svg+xml;base64,${Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><rect width="${w}" height="${h}" fill="#246"/><circle cx="${w / 2}" cy="${h / 2}" r="${h / 4}" fill="#fc6"/></svg>`).toString('base64')}`;
const png = `data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAoAAAAKCAYAAACNMs+9AAAAFUlEQVR42mNkYPhfz0AEYBxVSF+FABJADveWkH6oAAAAAElFTkSuQmCC`;

interface Sample { file: string; /** The button that shows the words of a picture. */ words?: string; /** What to select in a page shown in a frame. */ framed?: string; content?: string; data_url?: string; language?: string; drag?: (file: Locator) => [Locator, Locator]; quote?: string; area?: RegExp }
const lines = (file: Locator): [Locator, Locator] => [file.locator('.cl code').nth(1), file.locator('.cl code').nth(2)];
const cells = (file: Locator): [Locator, Locator] => [file.locator('[data-cell="1:1"]'), file.locator('[data-cell="2:2"]')];
const text = { content: 'one\n  two\nthree\nfour\n', drag: lines };
const SAMPLES: Record<string, Sample> = {
  text: { file: 'docs/notes.txt', ...text, quote: '`docs/notes.txt`, lines 2 to 3:\n\n```\n  two\nthree\n```\n\n' },
  code: { file: 'src/a.ts', ...text, language: 'typescript', quote: '`src/a.ts`, lines 2 to 3:\n\n```typescript\n  two\nthree\n```\n\n' },
  json: { file: 'a.json', ...text, language: 'json', quote: '`a.json`, lines 2 to 3:\n\n```json\n  two\nthree\n```\n\n' },
  csv: { file: 'a.csv', content: 'Tea,3\nRye,4\n', drag: cells, quote: '`a.csv`, sheet Costs, cells A1 to B2:\n\n> Tea\t3\n> Rye\t4\n\n' },
  other: { file: 'a.weird', ...text, quote: '`a.weird`, lines 2 to 3:\n\n```\n  two\nthree\n```\n\n' },
  markdown: { file: 'README.md', content: '# Title\n\nFirst words\n\n- item a\n- item b\n', drag: (file) => [file.locator('.file-md p'), file.locator('.file-md li').last()], quote: '`README.md`, lines 3 to 6:\n\n> First words\n>\n> item a\n> item b\n\n' },
  html: { file: 'page.html', content: '<style>body{margin:20px;font:20px sans-serif}</style><p>Hello from a page</p><script>document.body.textContent="ran"</script>', framed: 'p', quote: '`page.html`:\n\n> Hello from a page\n\n' },
  image: { file: 'shots/login.png', data_url: png, words: 'Text', drag: cells, quote: '`shots/login.png`, sheet Costs, cells A1 to B2:\n\n> Tea\t3\n> Rye\t4\n\n', area: /^Part of `shots\/login\.png` \(from \d+, \d+ to \d+, \d+ of 10 x 10 pixels\), attached as `login-area-\w+\.png`:$/ },
  svg: { file: 'art/logo.svg', data_url: svg(400, 200), words: 'Text', drag: cells, quote: '`art/logo.svg`, sheet Costs, cells A1 to B2:\n\n> Tea\t3\n> Rye\t4\n\n', area: /^Part of `art\/logo\.svg` \(from \d+, \d+ to \d+, \d+ of 400 x 200 pixels\), attached as `logo-area-\w+\.png`:$/ },
  document: { file: 'plans/budget.xlsx', drag: cells, quote: '`plans/budget.xlsx`, sheet Costs, cells A1 to B2:\n\n> Tea\t3\n> Rye\t4\n\n' },
  binary: { file: 'blob.bin', drag: cells, quote: '`blob.bin`, sheet Costs, cells A1 to B2:\n\n> Tea\t3\n> Rye\t4\n\n' },
  video: { file: 'shots/clip.mp4', drag: (file) => [file.getByText('Press the button'), file.getByText('Press the button')], quote: '`shots/clip.mp4`, at 0:01.25:\n\n> Press the button\n\n', area: /^Part of the frame at 0:00\.00 of `shots\/clip\.mp4` \(from \d+, \d+ to \d+, \d+ of 10 x 10 pixels\), attached as `clip-area-\w+\.png`:$/ },
  audio: { file: 'memo.mp3', drag: (file) => [file.getByText('Press the button'), file.getByText('Press the button')], quote: '`memo.mp3`, at 0:01.25:\n\n> Press the button\n\n' },
  pdf: { file: 'spec.pdf', data_url: pdf('Total is 42'), drag: (file) => [file.locator('.pdf-text span').first(), file.locator('.pdf-text span').first()], quote: '`spec.pdf`, page 1:\n\n> Total is 42\n\n', area: /^Part of page 1 of `spec\.pdf`, attached as `spec-area-\w+\.png`:$/ },
};

/** What the desktop read in the document sample. */
const SHEET = { notes: [], facts: [], parts: [{ kind: 'sheet', name: 'Costs', from: 0, total: 2, blocks: [], grid: [['Tea', '3'], ['Rye', '4']].map((row, i) => ({ number: i + 1, cells: row.map((it, c) => ({ column: c + 1, text: [it] })) })) }] };

/** What the desktop read in the video and the recording. */
const media = (video: boolean) => ({
  type: 'media', reading: null, failed: null, changes: [], words: 'From the subtitles in this file.', sheets: 0, size: 9, plays: true,
  media: { info: { duration: 2000, picture: video ? { width: 10, height: 10, rate: 10 } : null, sound: 'aac' }, plan: null, cues: [{ from: 1250, to: 2000, text: 'Press the button' }], notes: [], missing: [] },
});

/** Opens a chat Noyce started (it has a message box) whose reply links to every file given. */
async function openChat(page: Page, openApp: () => Promise<void>, kinds: string[], { managed = true } = {}) {
  await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch();
    const json = await response.json();
    for (const row of json.sessions ?? json) row.managed = managed;
    return route.fulfill({ response, json });
  });
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat(\?.*)?$/, (route) => route.fulfill({ json: [
    { event_id: 'a-1', role: 'assistant', content: kinds.map((kind) => `[${kind} file](${SAMPLES[kind].file})`).join('\n\n'), tool_name: null, created_at: new Date().toISOString() },
  ] }));
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'read_document') return route.fulfill({ json: { type: 'document', document: SHEET } });
    if (body.type === 'read_media') return route.fulfill({ json: 'frame' in body ? { type: 'media', picture: png, at: body.frame } : media(body.path.endsWith('.mp4')) });
    if (body.type !== 'repo_file') return route.continue();
    const kind = kinds.find((it) => SAMPLES[it].file === body.path)!;
    const { file, content, data_url, language = '' } = SAMPLES[kind];
    return route.fulfill({ json: { type: 'repo_file', path: file, name: file.split('/').pop(), kind, language, content, data_url, truncated: false, revision: 'r1' } });
  });
  await openApp();
  await page.locator('.chat-row').first().click();
}

async function openFile(page: Page, kind: string) {
  await page.locator('.reply').getByRole('link', { name: `${kind} file`, exact: true }).click();
  const name = SAMPLES[kind].file.split('/').pop()!;
  const file = page.locator(`[aria-label="File ${name}"], [role="dialog"][aria-label="${name}"]`).first();
  await expect(file).toBeVisible();
  return file;
}

/** A drag from the start of one element to the end of another, as a person selects. */
async function dragOver(page: Page, [from, to]: [Locator, Locator]) {
  await expect(from).toBeVisible();
  await to.scrollIntoViewIfNeeded();
  // A pane or popup that is still opening would move away from under the mouse.
  let last = '', still = false;
  await expect.poll(async () => { const now = JSON.stringify([await from.boundingBox(), await to.boundingBox()]); still = now === last; last = now; return still; }, { intervals: [150] }).toBe(true);
  const [a, b] = [(await from.boundingBox())!, (await to.boundingBox())!];
  await page.mouse.move(a.x + 0.5, a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 5 });
  await page.mouse.move(b.x + b.width - 0.5, b.y + b.height / 2, { steps: 5 });
  await page.mouse.up();
}

/** Playwright can neither measure nor drag in a frame whose scripts are off: a triple click selects the paragraph. */
async function selectInFrame(page: Page, frame: Locator, inside: string) {
  const at = () => frame.evaluate((el, selector) => {
    const [outer, r] = [el.getBoundingClientRect(), (el as HTMLIFrameElement).contentDocument?.querySelector(selector)?.getBoundingClientRect()];
    return r && r.height ? { x: Math.round(outer.left + r.left + 30), y: Math.round(outer.top + r.top + r.height / 2) } : null;
  }, inside);
  let last = await at();
  await expect.poll(async () => { const now = await at(); const still = now && last && now.x === last.x && now.y === last.y; last = now; return still; }, { intervals: [150] }).toBe(true);
  // Right after the page is drawn a click may not reach the frame yet. Once text is selected, the bar has to come.
  await expect(async () => {
    await page.mouse.click(last!.x, last!.y, { clickCount: 3 });
    expect(await frame.evaluate((el) => String((el as HTMLIFrameElement).contentDocument?.getSelection()))).not.toBe('');
  }).toPass({ intervals: [300] });
}

const box = (page: Page) => page.locator('.chat-composer textarea, .composer textarea').first();

test('there is a sample here for every kind of file Noyce shows', () => {
  const shown = Object.keys(SELECTS).sort();
  expect(Object.keys(SAMPLES).sort()).toEqual(shown);
  for (const [kind, how] of Object.entries(SELECTS)) {
    expect(SAMPLES[kind].quote, kind).toBeTruthy();
    if (how === 'both') expect(SAMPLES[kind].area, kind).toBeTruthy();
  }
});

for (const [kind, sample] of Object.entries(SAMPLES)) {
  if (sample.quote) test(`text selected in a ${kind} file is quoted with its place`, async ({ page, openApp }) => {
    await openChat(page, openApp, [kind]);
    const file = await openFile(page, kind);
    // A picture opens over the workspace first.
    if (kind === 'image') await page.getByRole('button', { name: 'Open in pane' }).click();
    if (sample.words) await file.getByRole('button', { name: sample.words, exact: true }).click();
    if (sample.framed) await selectInFrame(page, file.locator('iframe'), sample.framed);
    else await dragOver(page, sample.drag!(file));
    const bar = page.getByRole('toolbar', { name: 'Selected text' });
    await expect(bar).toBeVisible();
    await expect(bar.getByRole('button', { name: 'Ask in side chat' })).toBeVisible();
    await bar.getByRole('button', { name: 'Quote' }).click();
    await expect(box(page)).toHaveValue(sample.quote!);
    await expect(box(page)).toBeFocused();
    await expect(bar).toBeHidden();
  });

  if (sample.area) test(`an area of a ${kind} file is attached and named`, async ({ page, openApp }) => {
    await openChat(page, openApp, [kind]);
    const file = await openFile(page, kind);
    await file.getByRole('button', { name: 'Select area' }).click();
    const cover = file.getByRole('group', { name: /^Select an area of/ });
    const at = (await cover.boundingBox())!;
    await page.mouse.move(at.x + at.width * 0.25, at.y + at.height * 0.25);
    await page.mouse.down();
    await page.mouse.move(at.x + at.width * 0.75, at.y + at.height * 0.75, { steps: 6 });
    await page.mouse.up();
    const bar = page.getByRole('toolbar', { name: 'Selected area' });
    await expect(bar).toBeVisible();
    await bar.getByRole('button', { name: 'Add to message' }).click();
    await expect.poll(async () => (await box(page).inputValue()).trim()).toMatch(sample.area!);
    const attached = page.locator('.attachments').getByText(/-area-\w+\.png/);
    await expect(attached).toHaveCount(1);
    await expect(box(page)).toBeFocused();
  });
}

test('with the keyboard: Enter places an area, arrows move it, Enter adds it, Escape goes back', async ({ page, openApp }) => {
  await openChat(page, openApp, ['svg']);
  const file = await openFile(page, 'svg');
  const select = file.getByRole('button', { name: 'Select area' });
  await select.press('Enter');
  await expect(file.getByRole('group', { name: /^Select an area of/ })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(select).toHaveAttribute('aria-pressed', 'false');
  await expect(file, 'Escape leaves the area first, not the file').toBeVisible();
  await select.press('Enter');
  await page.keyboard.press('Enter');
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Shift+ArrowDown');
  await expect(file.getByText('Selected 200 by 108 pixels.')).toBeAttached();
  await page.keyboard.press('Enter');
  await expect.poll(() => box(page).inputValue()).toContain('(from 108, 50 to 308, 158 of 400 x 200 pixels)');
});

test('a file with edits not saved yet is selected in the editor, and the quote says so', async ({ page, openApp }) => {
  await openChat(page, openApp, ['code']);
  const file = await openFile(page, 'code');
  await file.getByRole('button', { name: 'Edit' }).click();
  await file.locator('.monaco-editor .view-line').first().click();
  await page.keyboard.press('Control+Home');
  await page.keyboard.type('zero ');
  await page.keyboard.press('Home');
  await page.keyboard.press('Shift+ArrowDown');
  await page.keyboard.press('Shift+End');
  await expect(page.getByRole('toolbar', { name: 'Selected text' })).toBeVisible();
  await page.keyboard.press('Control+l');
  await expect(box(page)).toHaveValue('`src/a.ts`, lines 1 to 2 (with edits not saved yet):\n\n```typescript\nzero one\n  two\n```\n\n');
});

test('a chat Noyce only watches offers a side chat, and not its message box', async ({ page, openApp }) => {
  await openChat(page, openApp, ['code', 'svg'], { managed: false });
  const file = await openFile(page, 'code');
  await dragOver(page, lines(file));
  const bar = page.getByRole('toolbar', { name: 'Selected text' });
  await expect(bar.getByRole('button', { name: 'Ask in side chat' })).toBeVisible();
  await expect(bar.getByRole('button', { name: 'Quote' })).toHaveCount(0);
});

test('on a phone the area tool and its bar fit, and the message box comes forward', async ({ page, openApp }) => {
  await openChat(page, openApp, ['pdf']);
  await page.getByRole('button', { name: 'Hide overview' }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  const file = await openFile(page, 'pdf');
  await expect.poll(async () => { const at = (await file.boundingBox())!; return at.y + at.height; }, 'the end of a file is on the screen').toBeLessThanOrEqual(844);
  await file.getByRole('button', { name: 'Select area' }).click();
  const cover = file.getByRole('group', { name: /^Select an area of/ });
  const at = (await cover.boundingBox())!;
  await page.mouse.move(at.x + 20, at.y + 20);
  await page.mouse.down();
  await page.mouse.move(at.x + at.width - 20, at.y + at.height - 20, { steps: 6 });
  await page.mouse.up();
  const bar = page.getByRole('toolbar', { name: 'Selected area' });
  await expect(bar).toBeVisible();
  const where = (await bar.boundingBox())!;
  expect(where.x).toBeGreaterThanOrEqual(0);
  expect(where.x + where.width).toBeLessThanOrEqual(390);
  expect((await new AxeBuilder({ page }).include('.pdf-viewer').include('.side-toolbar').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
  await bar.getByRole('button', { name: 'Add to message' }).click();
  await expect(box(page)).toBeInViewport();
  await expect(page.locator('.attachments').getByText(/-area-\w+\.png/)).toBeInViewport();
});

/** Drags over the middle of a picture or page. */
async function dragArea(page: Page, within: Locator) {
  await within.getByRole('button', { name: 'Select area' }).click();
  const cover = within.getByRole('group', { name: /^Select an area of/ });
  await expect(cover).toBeVisible();
  const at = (await cover.boundingBox())!;
  await page.mouse.move(at.x + at.width * 0.25, at.y + at.height * 0.25);
  await page.mouse.down();
  await page.mouse.move(at.x + at.width * 0.75, at.y + at.height * 0.75, { steps: 6 });
  await page.mouse.up();
}

test('a part of a picture goes to a side chat with the question', async ({ page, openApp }) => {
  const seen: Record<string, unknown>[] = [];
  await openChat(page, openApp, ['svg']);
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'side_chat_plan') return route.fulfill({ json: { type: 'side_chat_plan', main_id: body.main_id, provider: 'claude-code', project: null, context: null, prompt: 'Look at this', title: 'Side chat: Fixture' } });
    if (String(body.type).startsWith('side_chat')) return route.fulfill({ json: { type: 'side_chat_linked', session_id: body.session_id, title: 'Side chat: Fixture', main_id: body.main_id } });
    return route.fallback();
  });
  await page.route('**/api/v1/sessions/launch', (route) => { seen.push(route.request().postDataJSON()); return route.fulfill({ json: { session_id: 'claude-code-side-1' } }); });
  const file = await openFile(page, 'svg');
  await dragArea(page, file);
  await page.getByRole('toolbar', { name: 'Selected area' }).getByRole('button', { name: 'Ask in side chat' }).click();
  await expect.poll(() => seen.length).toBe(1);
  const side = page.getByRole('region', { name: /Side chat: Fixture/ });
  await expect(side.locator('textarea')).toHaveValue(/^Part of `art\/logo\.svg` /);
  await expect(side.locator('.attachments').getByText(/logo-area-\w+\.png/)).toBeVisible();
  await expect(box(page), 'the main chat keeps its own words').toHaveValue('');
});

const CHANGED = 'src/app.ts';
const DIFF = `diff --git a/${CHANGED} b/${CHANGED}\n--- a/${CHANGED}\n+++ b/${CHANGED}\n@@ -1,3 +1,4 @@\n one\n-two\n+TWO\n+extra\n three\n`;
const HUNKS = { path: CHANGED, untracked: false, staged: null, unstaged: { path: CHANGED, kind: 'modified', revision: 'abc', whole_file_only: null, hunks: [{ header: '@@ -1,3 +1,4 @@', old_start: 1, old_lines: 3, new_start: 1, new_lines: 4, lines: [
  { kind: 'ctx', text: 'one', old: 1, new: 1 }, { kind: 'del', text: 'two', old: 2, new: null }, { kind: 'add', text: 'TWO', old: null, new: 2 }, { kind: 'add', text: 'extra', old: null, new: 3 }, { kind: 'ctx', text: 'three', old: 3, new: 4 }] }] } };

for (const where of ['diff', 'git'] as const) test(`changed lines in the ${where} pane are quoted with their numbers`, async ({ page, openApp }) => {
  await openChat(page, openApp, ['code']);
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') return route.fulfill({ json: { type: 'session_changes', branch: null, git_branch: { name: 'x', ahead: 0, behind: 0, dirty: true }, has_origin: true, diff: DIFF, files: [{ path: CHANGED, state: 'modified', staged: false, unstaged: true, added: 2, removed: 1 }] } });
    if (body.type === 'git_file_diff') return route.fulfill({ json: { type: 'git_file_diff', diff: HUNKS } });
    if (body.type === 'git_repo_state') return route.fulfill({ json: { type: 'git_repo_state', state: { operation: null, conflicted: [], repo: '/code/app', branch: 'x' } } });
    return route.fallback();
  });
  await page.reload();
  const pane = page.locator(`[data-pane="${where}"]`);
  if (where === 'diff') await page.getByRole('complementary', { name: 'Overview' }).getByRole('button', { name: /app\.ts/ }).click();
  else {
    await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
    // No repository behind this chat: the notice about it comes late and moves the lines down.
    await expect(pane.getByText(/^Could not load branches/)).toBeVisible();
    await pane.getByRole('button', { name: `Choose lines of ${CHANGED}` }).click();
  }
  await dragOver(page, [pane.locator('[data-line="new:2"]').getByText('TWO'), pane.locator('[data-line="new:3"]').getByText('extra')]);
  await page.getByRole('toolbar', { name: 'Selected text' }).getByRole('button', { name: 'Quote' }).click();
  await expect(box(page)).toHaveValue(/^`src\/app\.ts`, lines 2 to 3:\n\n```diff\n\+TWO\n\+extra\n```\n\n$/);
});

test('a file attached to a new chat can be selected from before it is sent', async ({ page, openApp }) => {
  await openApp();
  await page.getByRole('button', { name: 'New chat', exact: true }).first().click();
  await page.locator('.composer input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('one\n  two\nthree\nfour\n') });
  await page.locator('.attachments').getByRole('button', { name: /notes\.txt/ }).first().click();
  const file = page.getByRole('dialog', { name: 'notes.txt' });
  await dragOver(page, lines(file));
  await page.getByRole('toolbar', { name: 'Selected text' }).getByRole('button', { name: 'Quote' }).click();
  await expect(file).toHaveCount(0);
  await expect(page.locator('.composer textarea')).toHaveValue('`notes.txt`, lines 2 to 3:\n\n```\n  two\nthree\n```\n\n');
});
