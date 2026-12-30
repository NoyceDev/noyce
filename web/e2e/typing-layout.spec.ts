// Typing in a message box moves nothing on the page while the number of lines stays the same: no
// box changes place or size, not even for an instant inside one key press, nothing scrolls, and
// nothing under a still pointer changes. The browser looks at what is under the pointer again
// after each layout change, which can bring back a pointer the system hides while typing.
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { startDaemon, type Daemon } from './daemon';
import { expect, reportInstalled, test } from './fixtures';

const ID = '55555555-5555-4555-8555-555555555555';

/** A chat long enough to scroll. */
async function seedChat(home: string) {
  const dir = path.join(home, 'claude', 'projects', '-work-typing-demo');
  await mkdir(dir, { recursive: true });
  const rows: string[] = [];
  const at = (i: number) => new Date(Date.now() - (3_600 - i * 60) * 1000).toISOString();
  for (let i = 0; i < 12; i++) {
    const shared = { cwd: '/work/typing-demo', sessionId: ID, version: '2.1.358', entrypoint: 'cli', isSidechain: false };
    rows.push(JSON.stringify({ ...shared, parentUuid: i ? `a${i - 1}` : null, type: 'user', uuid: `u${i}`, timestamp: at(i * 2), message: { role: 'user', content: `Question number ${i + 1}` } }));
    rows.push(JSON.stringify({ ...shared, parentUuid: `u${i}`, type: 'assistant', uuid: `a${i}`, requestId: `r${i}`, timestamp: at(i * 2 + 1), message: { model: 'claude-opus-5', id: `m${i}`, type: 'message', role: 'assistant', stop_reason: 'end_turn', content: [{ type: 'text', text: `Answer ${i + 1}. ${'A sentence that takes some room on the page. '.repeat(8)}` }] } }));
  }
  await writeFile(path.join(dir, `${ID}.jsonl`), `${rows.join('\n')}\n`);
}

let daemon: Daemon;
test.beforeAll(async () => {
  daemon = await startDaemon({ seedWith: seedChat });
  await fetch(`${daemon.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake', op: 'meet', on: false }) });
});
test.afterAll(async () => { await daemon?.stop(); });
test.beforeEach(async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
});

interface Watch { stop(): string[] }

/** Notes what changes on the page from now on, apart from the text inside the box itself. */
async function watch(page: Page, box: string) {
  await page.evaluate((selector) => {
    const area = document.querySelector<HTMLTextAreaElement>(selector)!;
    const seen: string[] = [];
    const name = (el: Element) => `${el.tagName.toLowerCase()}${el.id ? `#${el.id}` : ''}${typeof el.className === 'string' && el.className ? `.${el.className.trim().split(/\s+/).join('.')}` : ''}`;
    // Not what is drawn inside an icon, nor Stop's own icon, which becomes Send's in the same button.
    const places = () => new Map([...document.body.querySelectorAll('*:not(svg *, .send *)')].map((el) => {
      const r = el.getBoundingClientRect();
      return [el, [r.x, r.y, r.width, r.height].map((n) => Math.round(n * 100) / 100).join(' ')];
    }));
    let before = places();
    const compare = (when: string) => {
      const now = places();
      for (const [el, was] of before) {
        const is = now.get(el);
        if (is !== was) seen.push(`${when}: ${name(el)} ${was} -> ${is ?? 'gone'}`);
      }
      for (const el of now.keys()) if (!before.has(el)) seen.push(`${when}: ${name(el)} came`);
      before = now;
    };
    // A height set and put back within one key press never reaches a frame. Reading the size the
    // text needs is the moment in between.
    const own = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollHeight')!;
    let looking = false;
    Object.defineProperty(area, 'scrollHeight', { configurable: true, get(this: Element) {
      if (!looking) { looking = true; compare('within a key'); looking = false; }
      return own.get!.call(this);
    } });
    const event = (e: Event) => { if (e.target !== area) seen.push(`${e.type}: ${e.target instanceof Element ? name(e.target) : 'page'}`); };
    for (const type of ['scroll', 'mouseover', 'mouseout', 'pointerover', 'pointerout']) document.addEventListener(type, event, true);
    (window as unknown as { typing: Watch }).typing = { stop: () => { compare('after'); return seen.splice(0); } };
  }, box);
}
const changesSettled = (page: Page) => page.evaluate(() => new Promise((done) => { requestAnimationFrame(() => requestAnimationFrame(done)); }));
const changes = async (page: Page) => {
  await changesSettled(page);
  return page.evaluate(() => (window as unknown as { typing: Watch }).typing.stop());
};

async function openChat(page: Page, working = false): Promise<Locator> {
  let id = '';
  await expect.poll(async () => {
    const body = await (await fetch(`${daemon.base}/api/v1/sessions`, { headers: { Authorization: `Bearer ${daemon.token}` } })).json() as { sessions?: { id: string }[] } | { id: string }[];
    id = (Array.isArray(body) ? body : body.sessions ?? []).find((row) => row.id.includes(ID))?.id ?? '';
    return id;
  }, { timeout: 30_000 }).not.toBe('');
  // Noyce holds this chat, so its message box is open for a reply.
  await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const row of (Array.isArray(body) ? body : body.sessions) || []) Object.assign(row, { managed: true, ...(working ? { live: { state: 'working' } } : {}) });
    await route.fulfill({ response, json: body });
  });
  if (working) await page.route('**/api/v1/command', (route) => (route.request().postDataJSON().type === 'setup' ? route.fulfill({ json: { type: 'setup', busy: true, blocker: null } }) : route.fallback()));
  await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(id)}`);
  await expect(page.getByText('Answer 12.')).toBeVisible({ timeout: 30_000 });
  if (working) {
    await expect(page.getByRole('button', { name: 'Stop the agent' })).toBeVisible();
    // The line that says it works comes a moment later and moves the conversation.
    await expect(page.locator('.working-label')).toBeVisible({ timeout: 20_000 });
  }
  return page.locator('#composer-input');
}

const BOXES = [
  { name: 'a chat', selector: '#composer-input', open: openChat },
  { name: 'a chat whose agent works', selector: '#composer-input', open: (page: Page) => openChat(page, true) },
  { name: 'a new chat', selector: '#composer-input', open: async (page: Page) => {
    await reportInstalled(page, daemon.base, ['claude']);
    await page.goto(`${daemon.consoleUrl}#/`);
    return page.locator('#composer-input');
  } },
  { name: 'Jake', selector: '#jake-text', open: async (page: Page) => {
    await page.goto(`${daemon.consoleUrl}#jake`);
    return page.locator('#jake-text');
  } },
];

for (const { name, selector, open } of BOXES) {
  test(`box of ${name}: a key that adds no line moves nothing`, async ({ page }) => {
    const box = await open(page);
    await expect(box).toBeVisible({ timeout: 30_000 });
    await box.click();
    // The pointer rests over the page above the box, as it does after a click elsewhere.
    const place = (await box.boundingBox())!;
    await page.mouse.move(place.x + place.width / 2, place.y - 120);
    await page.waitForTimeout(1_000);
    if (name === 'a chat whose agent works') {
      // The first letter brings in Send now, which moves the buttons beside it and nothing else.
      const conversation = await page.locator('.chat-scroll').boundingBox();
      await page.keyboard.type('o');
      await expect(page.getByRole('button', { name: 'Send now' })).toBeVisible();
      await page.waitForTimeout(500);
      expect(await box.boundingBox()).toEqual(place);
      expect(await page.locator('.chat-scroll').boundingBox()).toEqual(conversation);
    }
    for (const lines of [1, 3]) {
      if (lines === 3) { await page.keyboard.press('Shift+Enter'); await page.keyboard.type('second'); await page.keyboard.press('Shift+Enter'); await page.keyboard.type('third'); }
      await page.waitForTimeout(300);
      await watch(page, selector);
      const found: string[] = [];
      for (const key of 'hello there') {
        await page.keyboard.press(key === ' ' ? 'Space' : key);
        found.push(...(await changes(page)).map((it) => `"${key}" ${it}`));
      }
      expect.soft(found, `${name} with ${lines} line(s)`).toEqual([]);
    }
  });
}

test('the end of the conversation stays in view when the box takes more lines', async ({ page }) => {
  const box = await openChat(page);
  const hidden = () => page.locator('.chat-scroll').evaluate((el) => Math.round(el.scrollHeight - el.scrollTop - el.clientHeight));
  await expect.poll(hidden).toBeLessThanOrEqual(1);
  // Nothing new from the agent: only the box changes.
  await page.route('**/api/v1/sessions/*/messages**', () => new Promise(() => undefined));
  await box.click();
  for (const word of ['one', 'two', 'three', 'four']) { await page.keyboard.type(word); await page.keyboard.press('Shift+Enter'); }
  await changesSettled(page);
  expect(await hidden()).toBeLessThanOrEqual(1);
});

for (const width of [1440, 390]) {
  test(`the box grows with its lines, stops at its limit and shrinks again at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const box = await openChat(page);
    const height = () => box.evaluate((el) => Math.round(el.getBoundingClientRect().height));
    await box.click();
    const one = await height();
    expect(one).toBeGreaterThanOrEqual(44);
    await page.keyboard.type('one line');
    expect(await height()).toBe(one);
    await page.keyboard.press('Shift+Enter');
    await page.keyboard.type('two');
    const two = await height();
    expect(two).toBeGreaterThan(one);
    // A long word run wraps, which adds lines without Enter.
    await page.keyboard.insertText(` ${'words that wrap '.repeat(30)}`);
    expect(await height()).toBeGreaterThan(two);
    await box.fill('');
    expect(await height()).toBe(one);
    // Pasted text: 40 lines stop at the limit and scroll inside the box.
    const limit = await box.evaluate((el) => parseFloat(getComputedStyle(el).maxHeight));
    await box.evaluate((el: HTMLTextAreaElement) => { el.focus(); document.execCommand('insertText', false, Array.from({ length: 40 }, (_, i) => `line ${i}`).join('\n')); });
    expect(await height()).toBe(limit);
    expect(await box.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Backspace');
    expect(await height()).toBe(one);
    // Text an input method is still composing counts as text.
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Input.imeSetComposition', { text: 'nihon', selectionStart: 5, selectionEnd: 5 });
    expect(await height()).toBe(one);
    await cdp.send('Input.insertText', { text: '\u65e5\u672c\n\u8a9e' });
    expect(await height()).toBeGreaterThan(one);
    // Larger text makes the same lines taller at once.
    const before = await height();
    await page.evaluate(() => document.documentElement.style.setProperty('--text-scale', '1.5'));
    expect(await height()).toBeGreaterThan(before);
  });
}
