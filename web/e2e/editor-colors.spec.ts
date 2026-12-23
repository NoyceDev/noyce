import path from 'node:path';
import { test, expect } from './fixtures';

// A file keeps its code colors while it is edited: the same ones the read view shows, in every look.

const CODE = "// why\nexport const LIMIT_MAX = 3;\n/* two\n   lines */\nfunction greet(name: string) { return 'hi'; }\n";
const WORDS = ['export', '3', 'lines', 'greet', "'hi'", 'LIMIT_MAX', 'name'];

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript; charset=utf-8' }));
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat(\?.*)?$/, (route) => route.fulfill({ json: [
    { event_id: 'a-1', role: 'assistant', content: '[a.ts](src/a.ts)', tool_name: null, created_at: new Date().toISOString() },
  ] }));
  await page.route('**/api/v1/command', (route) => (route.request().postDataJSON().type !== 'repo_file' ? route.continue()
    : route.fulfill({ json: { type: 'repo_file', path: 'src/a.ts', name: 'a.ts', kind: 'code', language: 'typescript', content: CODE, truncated: false, revision: 'r1' } })));
});

for (const theme of ['dark', 'light']) {
  test(`code being edited has the colors of the read view, ${theme}`, async ({ page, openApp }) => {
    await page.addInitScript((it) => localStorage.setItem('noyce-theme', it), theme);
    await openApp();
    await page.locator('.chat-row').first().click();
    await page.getByRole('link', { name: 'a.ts' }).click();
    const file = page.getByRole('region', { name: 'File a.ts' });
    /** The color each word is drawn in, inside `root`. */
    const colors = (root: string) => file.locator(root).first().evaluate((el, words) => Object.fromEntries(words.map((word) => {
      const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      while (walk.nextNode()) if (new RegExp(`(^|[^\\w'])${word}($|[^\\w'])`).test((walk.currentNode.textContent ?? '').replace(/\u00a0/g, ' '))) return [word, getComputedStyle(walk.currentNode.parentElement!).color];
      return [word, 'not there'];
    })), WORDS);
    await expect(file.locator('.code-view')).toBeVisible();
    const read = await colors('.code-view');
    expect(new Set(Object.values(read)).size, 'the read view colors them').toBeGreaterThan(5);
    await file.getByRole('button', { name: 'Edit', exact: true }).click();
    await expect(file.locator('.monaco-editor .view-line').first()).toBeVisible();
    await expect.poll(async () => { const now = await colors('.monaco-editor .view-lines'); return { ...now, name: '' }; }).toEqual({ ...read, name: '' });
    await page.screenshot({ path: test.info().outputPath(`edit-${theme}.png`) });
  });
}
