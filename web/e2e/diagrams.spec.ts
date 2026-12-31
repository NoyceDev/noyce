import { readFile } from 'node:fs/promises';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { componentFixture } from './component-fixture';
import { AxeBuilder, setTheme, test, expect } from './fixtures';

// Diagrams and formulas in replies and Markdown files: drawn from this computer only and only
// when there is one, safe with whatever an agent writes, and they can be quoted and selected from.

test.use({ claudeInstalled: true });

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

test('a drawing that would load or run anything loses that before it reaches the page', async ({ page }) => {
  test.setTimeout(90_000);
  const fixture = await componentFixture('fixtures/safe-svg.ts');
  await page.setContent('<!doctype html><title>check</title>');
  await page.addScriptTag({ content: await readFile(fixture.script, 'utf8') });
  await fixture.dispose();
  const loads = [
    'fill: url(https://elsewhere.example/a)', 'background: image-set("https://elsewhere.example/b.png" 1x)',
    'background: -webkit-image-set("https://elsewhere.example/c.png" 1x)', 'background: u\\72l(https://elsewhere.example/d)',
    'background: src("https://elsewhere.example/e")', 'background: cross-fade("https://elsewhere.example/f", red)',
  ];
  const drawing = `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" onload="alert(1)">
    <style>@import "https://elsewhere.example/g.css";</style><script>alert(1)</script><image href="https://elsewhere.example/h.png"/>
    <a xlink:href="javascript:alert(1)"><text>stays</text></a>
    ${loads.map((style) => `<rect style='${style}' width="1" height="1"/>`).join('')}
    <path marker-end="url(#arrow)" style="stroke: red" d="M0 0L1 1"/></svg>`;
  const out = await page.evaluate((text) => (window as unknown as { safeSvg: (svg: string) => string }).safeSvg(text), drawing);
  expect(out).not.toMatch(/elsewhere|javascript:|onload|<script|<style|<image/);
  expect(out).toContain('stays');
  expect(out).toContain('marker-end="url(#arrow)"');
  expect(out).toContain('style="stroke: red"');
});

const fence = (lines: string[]) => ['```mermaid', ...lines, '```'].join('\n');
const FLOW = fence(['flowchart LR', '  A[Read the issue] --> B{Small?}', '  B -->|yes| C[Fix it]', '  B -->|no| D[Plan first]']);
const HOSTILE = fence([
  '%%{init: {"securityLevel": "loose", "themeCSS": "svg{background:url(https://elsewhere.example/a.png)}", "themeVariables": {"primaryColor": "url(https://elsewhere.example/b)"}}}%%',
  'flowchart LR',
  '  A["<img src=https://elsewhere.example/c.png onerror=alert(1)>"] --> B@{ img: "https://elsewhere.example/d.png", label: "x" }',
  '  click A href "javascript:alert(1)"',
  '  click B href "https://elsewhere.example/go"',
]);
const BROKEN = fence(['flowchart LR', '  A --> ']);
const REPLY = [
  'It costs $5 and $10, and $HOME stays.', '', 'Euler says $e^{i\\pi}+1=0$ here.', '', '$$', '\\sum_{k=1}^{n} k = \\frac{n(n+1)}{2}', '$$', '', 'Not one: \\(\\notacommand{\\)', '',
  FLOW, '', HOSTILE, '', BROKEN,
].join('\n');

async function openChat(page: Page, openApp: () => Promise<void>, reply: string) {
  await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch();
    const json = await response.json();
    for (const row of json.sessions ?? json) row.managed = true;
    return route.fulfill({ response, json });
  });
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat(\?.*)?$/, (route) => route.fulfill({ json: [
    { event_id: 'a-1', role: 'assistant', content: reply, tool_name: null, created_at: new Date().toISOString() },
  ] }));
  await openApp();
  await page.locator('.chat-row').first().click();
}

/** Every request the page and its worker make; none may leave the computer. */
function requests(page: Page): string[] {
  const seen: string[] = [];
  page.context().on('request', (request) => seen.push(request.url()));
  return seen;
}

const reply = (page: Page) => page.locator('.reply .md').first();

test('a reply without one loads neither library', async ({ page, openApp }) => {
  const seen = requests(page);
  await openChat(page, openApp, 'Just words, $5 and $10.\n\n```js\nconst a = 1;\n```');
  await expect(reply(page)).toContainText('Just words');
  await page.waitForTimeout(500);
  expect(seen.filter((url) => /\/vendor\/(katex|mermaid)/.test(url))).toEqual([]);
});

test('formulas and diagrams are drawn, hostile ones can do nothing, broken ones show their text', async ({ page, openApp, daemon }) => {
  const seen = requests(page);
  let alerted = false;
  page.on('dialog', (dialog) => { alerted = true; void dialog.dismiss(); });
  await openChat(page, openApp, REPLY);
  const words = reply(page);
  await expect(words.locator('.math.drawn')).toHaveCount(2, { timeout: 20_000 });
  await expect(words.locator('.math-display .katex-display')).toHaveCount(1);
  await expect(words).toContainText('It costs $5 and $10, and $HOME stays.');
  await expect(words.locator('.math.broken .rich-src')).toContainText('\\notacommand');

  await expect(words.locator('.diagram.drawn')).toHaveCount(2, { timeout: 30_000 });
  const flow = words.locator('.diagram').first();
  await expect(flow.locator('.diagram-view svg')).toBeVisible();
  await expect(flow.locator('.diagram-view')).toContainText('Read the issue');
  const broken = words.locator('.diagram').nth(2);
  await expect(broken.locator('.diagram-note')).toContainText('could not be drawn');
  await expect(broken.locator('.rich-src')).toContainText('A -->');

  // Nothing that could run, load or lead away is in the page, and nothing was asked for elsewhere.
  const hostile = words.locator('.diagram').nth(1).locator('.diagram-view');
  await expect(hostile.locator('script, image, foreignObject, style, a[href], [onerror], [onclick]')).toHaveCount(0);
  expect(await hostile.innerHTML()).not.toMatch(/javascript:|url\(https?:/);
  await hostile.click({ position: { x: 5, y: 5 } });
  expect(alerted).toBe(false);
  expect(seen.filter((url) => !url.startsWith(daemon.base) && !url.startsWith('data:'))).toEqual([]);
  expect(seen.some((url) => url.endsWith('/vendor/mermaid-worker.js'))).toBe(true);

  // Both themes, and nothing for a screen reader to trip on.
  for (const theme of ['light', 'dark']) {
    await setTheme(page, theme);
    await expect(flow.locator('.diagram-view svg')).toBeVisible();
    expect((await new AxeBuilder({ page }).include('.reply').withTags(['wcag2a', 'wcag2aa']).analyze()).violations).toEqual([]);
  }

  // The source on request.
  await flow.getByRole('button', { name: 'Source' }).click();
  await expect(flow.locator('.rich-src')).toBeVisible();
  await flow.getByRole('button', { name: 'Source' }).click();
  await expect(flow.locator('.diagram-view')).toBeVisible();
});

test('a formula is quoted as it was written, a diagram by its words or as a picture', async ({ page, openApp }) => {
  await openChat(page, openApp, REPLY);
  const words = reply(page);
  await expect(words.locator('.math.drawn')).toHaveCount(2, { timeout: 20_000 });
  await expect(words.locator('.diagram.drawn')).toHaveCount(2, { timeout: 30_000 });
  const box = page.locator('.chat-composer textarea, .composer textarea').first();
  const select = (selector: string, hasText?: string) => words.locator(selector, { hasText }).first().evaluate((el) => {
    // The toolbar only comes for words that can be seen.
    el.scrollIntoView({ block: 'center' });
    const range = document.createRange();
    range.selectNodeContents(el);
    getSelection()!.removeAllRanges();
    getSelection()!.addRange(range);
  });
  await select('p:has(.math)');
  await page.getByRole('toolbar', { name: 'Selected text' }).getByRole('button', { name: 'Quote' }).click();
  await expect(box).toHaveValue('> Euler says $e^{i\\pi}+1=0$ here.\n\n');

  await box.fill('');
  await select('.diagram .diagram-view svg text', 'Read the issue');
  await page.getByRole('toolbar', { name: 'Selected text' }).getByRole('button', { name: 'Quote' }).click();
  await expect(box).toHaveValue('> Read the issue\n\n');

  await box.fill('');
  await words.locator('.diagram').first().getByRole('button', { name: 'Expand' }).click();
  const viewer = page.getByRole('dialog', { name: 'Diagram' });
  await expect(viewer.locator('img')).toBeVisible();
  // The diagram itself, not the icon of a button beside it.
  await expect(viewer.locator('img')).toHaveAttribute('src', /mermaid-flowchart/);
  await viewer.getByRole('button', { name: 'Select area' }).click();
  await viewer.getByRole('group', { name: /^Select an area of/ }).focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('Enter');
  await expect(box).toHaveValue(/^Part of `diagram\.svg` /);
});

test('a diagram fits a phone, and a Markdown file draws it too', async ({ page, openApp }) => {
  await openApp();
  await page.getByRole('button', { name: 'New chat', exact: true }).first().click();
  await page.locator('.composer input[type=file]').setInputFiles({ name: 'plan.md', mimeType: 'text/markdown', buffer: Buffer.from(`# Plan\n\n${FLOW}\n\n$$a^2+b^2=c^2$$\n`) });
  await page.locator('.attachments').getByRole('button', { name: /plan\.md/ }).first().click();
  const file = page.getByRole('dialog', { name: 'plan.md' });
  await page.setViewportSize({ width: 320, height: 700 });
  await expect(file.locator('.diagram.drawn .diagram-view svg')).toBeVisible({ timeout: 30_000 });
  await expect(file.locator('.math.drawn .katex')).toHaveCount(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
  const button = await file.getByRole('button', { name: 'Source' }).boundingBox();
  expect(button!.height).toBeGreaterThanOrEqual(32);
});
