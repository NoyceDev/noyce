import path from 'node:path';
import { componentFixture } from './component-fixture';
import { AxeBuilder, expect, test } from './fixtures';
import { test as plain, type Locator, type Page } from '@playwright/test';

// Diff pane review tools against mocked commands: Change n of N with n/p and F7, j/k between files,
// keys that work as soon as a diff opens, folds that load the whole file, the View menu (Ignore
// whitespace, Wrap lines) remembered per viewer, and review comments under their lines that resolve,
// re-anchor after an edit, go to a chosen chat, start a new chat from a watched chat, and survive a reload.
// The header keeps the View menu and Close on its first row at every pane width.

const header = (file: string) => `diff --git a/${file} b/${file}\n--- a/${file}\n+++ b/${file}\n`;
const lines = (from: number, to: number, text = (n: number) => `l${n}`) => Array.from({ length: to - from + 1 }, (_, i) => ` ${text(from + i)}`);

/** A 40-line file: a real change at line 10, a re-indent at line 20, a change and an added line at 30. */
const REVIEW_SHORT = [
  '@@ -7,7 +7,7 @@ function a() {', ...lines(7, 9), '-l10', '+L10', ...lines(11, 13),
  '@@ -17,7 +17,7 @@ function b() {', ...lines(17, 19), '-l20', '+    l20', ...lines(21, 23),
  '@@ -27,7 +27,8 @@ function c() {', ...lines(27, 29), '-l30', '+L30', '+L30b', ...lines(31, 33),
].join('\n') + '\n';
/** The same file with --unified=1000000. */
const REVIEW_FULL = [
  '@@ -1,40 +1,41 @@', ...lines(1, 9), '-l10', '+L10', ...lines(11, 19), '-l20', '+    l20', ...lines(21, 29), '-l30', '+L30', '+L30b', ...lines(31, 40),
].join('\n') + '\n';
const OTHER = '@@ -1,2 +1,2 @@\n-old\n+new\n same\n';

async function useBuiltApp(page: Page) {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
}

/** Every listed chat is one Noyce manages, all in one project, so any of them can take a review. */
/** Turns a View menu option on or off; returns whether it is on now. */
async function viewOption(page: Page, name: string) {
  const pane = page.locator('[data-pane="diff"]');
  await pane.getByRole('button', { name: 'View', exact: true }).click();
  const item = page.getByRole('menu', { name: 'View options' }).getByRole(/^(Inline|Side by side)$/.test(name) ? 'menuitemradio' : 'menuitemcheckbox', { name, exact: true });
  await item.click();
  const checked = await item.getAttribute('aria-checked');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu', { name: 'View options' })).toBeHidden();
  return checked === 'true';
}

/** What the View menu shows as on, without changing anything. */
async function viewState(page: Page) {
  const pane = page.locator('[data-pane="diff"]');
  await pane.getByRole('button', { name: 'View', exact: true }).click();
  const menu = page.getByRole('menu', { name: 'View options' });
  const state: Record<string, string | null> = {};
  for (const item of await menu.locator('[role^="menuitem"]').all()) state[(await item.innerText()).trim()] = await item.getAttribute('aria-checked');
  await page.keyboard.press('Escape');
  return state;
}

/** Makes the diff pane `width` px wide, whatever the window and the other panes leave it. */
async function paneWidth(pane: Locator, width: number) {
  await pane.locator('.diff-pane').evaluate((el, px) => {
    (el as HTMLElement).style.setProperty('width', `${px}px`, 'important');
    (el as HTMLElement).style.setProperty('flex', 'none', 'important');
  }, width);
}

/** Where the controls of the diff pane's header are at the pane's width now. "On the first row" is the row of the file name. */
function headRow(pane: Locator) {
  return pane.locator('.diff-pane > .diff-head').evaluate((head) => {
    const box = (el: Element) => el.getBoundingClientRect();
    const edge = box(head);
    const title = box(head.querySelector('.diff-title')!);
    const close = head.querySelector('[aria-label="Close diff"]')!;
    const onFirstRow = (el: Element) => box(el).top < title.bottom - 1 && box(el).bottom > title.top + 1;
    const covers = (a: DOMRect, b: DOMRect) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
    return {
      width: Math.round(edge.width),
      name: Math.round(title.width),
      close: onFirstRow(close),
      view: onFirstRow(head.querySelector('.diff-view-menu')!),
      navigation: onFirstRow(head.querySelector('.diff-navs')!),
      // From the right edge of Close to the right edge of the header.
      closeFromEnd: Math.round(edge.right - box(close).right),
      sideways: head.scrollWidth - head.clientWidth,
      underClose: [...head.children].filter((el) => el !== close && box(el).width > 0 && covers(box(el), box(close))).map((el) => el.className),
    };
  });
}

/** The header at one pane width: Close ends the first row, View is on it, nothing is cut off or overlaps. */
async function expectHeadFits(pane: Locator, label: string) {
  const row = await headRow(pane);
  const at = `${label}, header ${row.width} px`;
  expect(row.close, `${at}: Close is on the first row`).toBe(true);
  expect(row.closeFromEnd, `${at}: Close is at the end of the row`).toBeGreaterThanOrEqual(0);
  expect(row.closeFromEnd, `${at}: Close is at the end of the row`).toBeLessThanOrEqual(20);
  expect(row.view, `${at}: the View menu is on the first row`).toBe(true);
  expect(row.underClose, `${at}: nothing is under Close`).toEqual([]);
  expect(row.sideways, `${at}: the header does not scroll sideways`).toBeLessThanOrEqual(1);
  expect(row.name, `${at}: the file name keeps some room`).toBeGreaterThanOrEqual(40);
  return row;
}

async function managedChatsInOneProject(page: Page) {
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const s of body.sessions || []) {
      s.managed = true;
      s.project_name = 'review-project';
    }
    return route.fulfill({ response, json: body });
  });
}

test('diff navigation: change counter, n/p and F7, j/k, folds that load the whole file, whitespace and wrap, remembered', async ({ page, openApp }) => {
  await useBuiltApp(page);
  await page.setViewportSize({ width: 1280, height: 900 });
  await managedChatsInOneProject(page);
  const wholeFileRequests: Record<string, unknown>[] = [];
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') {
      if (body.path === 'src/review.ts' && body.context) {
        wholeFileRequests.push(body);
        return route.fulfill({ json: { type: 'session_changes', diff: header('src/review.ts') + REVIEW_FULL } });
      }
      return route.fulfill({
        json: {
          type: 'session_changes',
          diff: header('src/review.ts') + REVIEW_SHORT + header('src/other.ts') + OTHER,
          files: [
            { path: 'src/review.ts', state: 'modified', added: 4, removed: 3 },
            { path: 'src/other.ts', state: 'modified', added: 1, removed: 1 },
          ],
        },
      });
    }
    if (body.type === 'review_drafts') return route.fulfill({ json: { type: 'review_drafts', comments: [] } });
    return route.continue();
  });

  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await overview.getByRole('button', { name: /review\.ts/ }).click();
  const pane = page.locator('[data-pane="diff"]');
  const counter = pane.locator('.diff-change-count');
  await expect(counter).toHaveText('3 changes');
  // Opening a diff from the Overview moves focus into its lines, so the keys work at once.
  const diffLines = pane.getByRole('region', { name: /^Diff lines of review\.ts/ });
  await expect(diffLines).toBeFocused();
  await expect(pane.locator('.diff-file-count')).toHaveText('File 1 of 2');
  await expect(pane.getByRole('button', { name: 'Next file' })).toHaveAttribute('title', 'Next file (j)');
  await expect(pane.getByRole('button', { name: 'Next change', exact: true })).toHaveAttribute('title', 'Next change (n)');

  // Gaps between hunks are folds; nothing is loaded until one opens.
  await expect(pane.getByRole('button', { name: 'Show 6 unchanged lines' })).toBeVisible();
  await expect(pane.getByRole('button', { name: 'Show 3 unchanged lines' })).toHaveCount(2);
  await expect(pane.getByRole('button', { name: 'Show the rest of the file' })).toBeVisible();
  expect(wholeFileRequests).toHaveLength(0);

  // Keyboard: n/p and F7/Shift+F7 walk the changes and move focus to the change's first line.
  await page.keyboard.press('n');
  await expect(counter).toHaveText('Change 1 of 3');
  await expect(pane.getByRole('button', { name: 'Comment on old line 10' })).toBeFocused();
  await page.keyboard.press('F7');
  await expect(counter).toHaveText('Change 2 of 3');
  await page.keyboard.press('n');
  await expect(counter).toHaveText('Change 3 of 3');
  await expect(pane.getByRole('button', { name: 'Next change', exact: true })).toBeDisabled();
  await page.keyboard.press('n');
  await expect(counter).toHaveText('Change 3 of 3');
  await page.keyboard.press('Shift+F7');
  await expect(counter).toHaveText('Change 2 of 3');
  await pane.getByRole('button', { name: 'Previous change', exact: true }).click();
  await expect(counter).toHaveText('Change 1 of 3');
  await expect(pane.getByRole('button', { name: 'Previous change', exact: true })).toBeDisabled();
  // The keys still work after a click on the pane's header text leaves focus on the page itself.
  await pane.locator('.diff-title b').click();
  await expect(page.locator('body')).toBeFocused();
  await page.keyboard.press('n');
  await expect(counter).toHaveText('Change 2 of 3');
  await page.keyboard.press('p');
  await expect(counter).toHaveText('Change 1 of 3');

  // Opening a fold loads the whole file once; the other folds stay closed under the same keys.
  await pane.getByRole('button', { name: 'Show 6 unchanged lines' }).click();
  await expect(pane.locator('[data-line="new:1"]')).toBeVisible();
  expect(wholeFileRequests).toHaveLength(1);
  expect(wholeFileRequests[0].context).toBeGreaterThan(100000);
  await expect(pane.getByRole('button', { name: 'Show 3 unchanged lines' })).toHaveCount(2);
  await expect(pane.getByRole('button', { name: 'Show 7 unchanged lines' })).toBeVisible();
  // Lines opened from a fold show numbers but take no comments: comments sit on the diff.
  await expect(pane.locator('[data-line="new:1"] button')).toHaveCount(0);

  // Hide unchanged off (in the View menu) shows every line, and the choice is remembered.
  expect(await viewOption(page, 'Hide unchanged lines')).toBe(false);
  await expect(pane.getByRole('button', { name: 'View', exact: true })).toBeFocused();
  await expect(pane.locator('.diff-fold')).toHaveCount(0);
  await expect(pane.locator('[data-line="new:41"]')).toBeVisible();

  // Ignore whitespace drops the re-indent from the count.
  // (The counter says "2 changes", or "Change k of 2" when a change is at the top of the view.)
  expect(await viewOption(page, 'Ignore whitespace')).toBe(true);
  await expect(counter).toHaveText(/^(2 changes|Change [12] of 2)$/);
  expect(await viewOption(page, 'Ignore whitespace')).toBe(false);
  await expect(counter).toHaveText(/^(3 changes|Change [123] of 3)$/);

  // Wrap lines in Side by side; the counter works there too.
  await viewOption(page, 'Side by side');
  expect(await viewOption(page, 'Wrap lines')).toBe(true);
  await expect(pane.locator('.diff-pane')).toHaveClass(/is-wrapped/);
  expect(await pane.locator('.diff-sbs .diff-code').first().evaluate((el) => getComputedStyle(el).whiteSpace)).toBe('pre-wrap');
  // Switching layout can scroll, which moves the counter; walk back to change 1 first.
  const previous = pane.getByRole('button', { name: 'Previous change', exact: true });
  await diffLines.focus();
  if ((await counter.innerText()) === '3 changes') await page.keyboard.press('n');
  while (await previous.isEnabled()) await previous.click();
  await expect(counter).toHaveText('Change 1 of 3');
  await diffLines.focus();
  await page.keyboard.press('n');
  await expect(counter).toHaveText('Change 2 of 3');

  // j and k move between changed files and keep the keys working.
  await page.keyboard.press('j');
  await expect(pane.locator('.diff-head b').first()).toHaveText('other.ts');
  await expect(pane.locator('.diff-file-count')).toHaveText('File 2 of 2');
  await expect(counter).toHaveText('1 change');
  await page.keyboard.press('n');
  await expect(counter).toHaveText('Change 1 of 1');
  await page.keyboard.press('k');
  await expect(pane.locator('.diff-head b').first()).toHaveText('review.ts');

  // Colour transitions (disabled to enabled) must finish before axe samples contrast.
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const axe = await new AxeBuilder({ page }).include('[data-pane="diff"]').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(axe.violations).toEqual([]);

  // The options are per viewer and survive a reload.
  await page.reload();
  await page.locator('.chat-row').first().click();
  const showOverview = page.getByRole('button', { name: 'Show overview' });
  if (await showOverview.isVisible()) await showOverview.click();
  await overview.getByRole('button', { name: /review\.ts/ }).click();
  expect(await viewState(page)).toEqual({ 'Inline': 'false', 'Side by side': 'true', 'Hide unchanged lines': 'false', 'Ignore whitespace': 'false', 'Wrap lines': 'true' });
});

test('diff comments: resolve and reopen, choose the chat, outdated after the agent edits, kept across reloads', async ({ page, openApp }) => {
  await useBuiltApp(page);
  await page.setViewportSize({ width: 1280, height: 1000 });
  await managedChatsInOneProject(page);
  let edited = false;
  let drafts: Record<string, unknown>[] = [];
  const prompts: { url: string; text: string }[] = [];
  await page.route('**/api/v1/sessions/*/prompt', async (route) => {
    prompts.push({ url: route.request().url(), text: String(route.request().postDataJSON().text || '') });
    return route.fulfill({ json: { ok: true, status: 'sent' } });
  });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') {
      // After the edit, two lines were added above `const y = 3;` and the export line was rewritten.
      const patch = edited
        ? '@@ -1,3 +1,5 @@\n+// header\n+// more\n const x = 1;\n-const y = 2;\n+const y = 3;\n-export { x, y };\n+export { x, y, z };\n'
        : '@@ -1,3 +1,3 @@\n const x = 1;\n-const y = 2;\n+const y = 3;\n export { x, y };\n';
      return route.fulfill({ json: { type: 'session_changes', diff: header('src/a.ts') + patch, files: [{ path: 'src/a.ts', state: 'modified', added: 1, removed: 1 }] } });
    }
    if (body.type === 'review_drafts') {
      if (body.comments) {
        if (JSON.stringify(body.expected) !== JSON.stringify(drafts)) return route.fulfill({ json: { type: 'error', message: 'Review drafts changed in another view. Reopen the diff to load the latest drafts.' } });
        drafts = body.comments;
      }
      return route.fulfill({ json: { type: 'review_drafts', comments: drafts } });
    }
    return route.continue();
  });

  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await overview.getByRole('button', { name: /a\.ts/ }).click();
  const pane = page.locator('[data-pane="diff"]');
  const editor = page.getByRole('dialog', { name: 'Add review comment' });
  for (const [line, text] of [[2, 'Use a clearer constant'], [3, 'Export z as well']] as const) {
    await pane.getByRole('button', { name: `Comment on new line ${line}`, exact: true }).click();
    await editor.getByLabel('Review comment').fill(text);
    await editor.getByRole('button', { name: 'Save comment' }).click();
    await expect(editor).toBeHidden();
  }
  expect(drafts).toHaveLength(2);
  expect(drafts[0]).toMatchObject({ quote: 'const y = 3;', before: ['const x = 1;'], after: ['export { x, y };'] });

  // Comments sit under their lines, in the diff itself.
  const card = (text: string) => pane.getByRole('article').filter({ hasText: text });
  await expect(card('Use a clearer constant')).toHaveAccessibleName('Comment on new line 2');
  expect(await card('Use a clearer constant').evaluate((el) => el.parentElement?.previousElementSibling?.getAttribute('data-line'))).toBe('new:2');

  // Resolve one: it leaves the diff and the batch, and "1 resolved" brings it back with Reopen.
  const bar = pane.getByRole('group', { name: 'Review' });
  await card('Export z as well').getByRole('button', { name: 'Resolve' }).click();
  await expect(bar).toContainText('1 open');
  await expect(card('Export z as well')).toBeHidden();
  const send = page.getByRole('dialog', { name: /^Send review to / });
  await bar.getByRole('button', { name: 'Send', exact: true }).click();
  await expect(send.getByLabel('Feedback preview')).toContainText('Use a clearer constant');
  await expect(send.getByLabel('Feedback preview')).not.toContainText('Export z as well');
  await send.getByRole('button', { name: 'Cancel' }).click();
  await expect(send).toBeHidden();
  await bar.getByRole('button', { name: '1 resolved' }).click();
  await expect(card('Export z as well').getByRole('button', { name: 'Reopen' })).toBeVisible();

  // Send to another chat in the project: the message names the chat the changes came from.
  const picker = pane.getByRole('combobox', { name: 'Send review to' });
  await picker.click();
  const options = page.getByRole('option');
  await expect(options.first()).toContainText('(this chat)');
  await options.nth(1).click();
  await bar.getByRole('button', { name: 'Send', exact: true }).click();
  await send.getByRole('button', { name: 'Send 1 comment' }).click();
  await expect(send).toBeHidden();
  await expect(pane.getByText(/^Sent 1 comment to /)).toBeVisible();
  expect(prompts).toHaveLength(1);
  expect(prompts[0].text).toContain('These comments are about the changes in the chat');
  expect(prompts[0].text).toContain('Use a clearer constant');
  expect(prompts[0].text).not.toContain('Export z as well');
  const sent = drafts.find((d) => d.body === 'Use a clearer constant')!;
  expect(typeof sent.sentAt).toBe('string');
  expect(drafts.find((d) => d.body === 'Export z as well')).toMatchObject({ resolved: true });
  await expect(card('Use a clearer constant')).toContainText('Sent');

  // Reopen the resolved one, then the agent edits the file and the page reloads.
  await card('Export z as well').getByRole('button', { name: 'Reopen' }).click();
  edited = true;
  await page.reload();
  await page.locator('.chat-row').first().click();
  const showOverview = page.getByRole('button', { name: 'Show overview' });
  if (await showOverview.isVisible()) await showOverview.click();
  await overview.getByRole('button', { name: /a\.ts/ }).click();

  // The comment whose text survived follows it to line 4; the rewritten line's comment is Outdated
  // with its original code, in the collapsed strip at the top of the diff.
  await expect(card('Use a clearer constant')).toHaveAccessibleName('Comment on new line 4');
  expect(await card('Use a clearer constant').evaluate((el) => el.parentElement?.previousElementSibling?.getAttribute('data-line'))).toBe('new:4');
  const strip = pane.locator('.diff-elsewhere');
  await expect(strip.locator('summary')).toHaveText('1 outdated comment');
  await expect(card('Export z as well')).toBeHidden();
  await strip.locator('summary').click();
  const outdated = card('Export z as well');
  await expect(outdated.getByText('Outdated', { exact: true })).toBeVisible();
  await expect(outdated.locator('.diff-comment-quote')).toHaveText('export { x, y };');
  await expect(outdated.getByRole('button', { name: 'Open file' })).toHaveCount(0);
  await expect(bar).toContainText('2 open · 1 outdated');
  await expect(pane.locator('[data-line="new:4"]')).toHaveClass(/has-comment/);

  // Back to this chat: both go, with where they are now.
  await pane.getByRole('combobox', { name: 'Send review to' }).click();
  await page.getByRole('option').first().click();
  await bar.getByRole('button', { name: 'Send', exact: true }).click();
  await page.getByRole('dialog', { name: 'Send review to the agent' }).getByRole('button', { name: 'Send 2 comments' }).click();
  await expect.poll(() => prompts.length).toBe(2);
  expect(prompts[1].url).not.toBe(prompts[0].url);
  expect(prompts[1].text).not.toContain('These comments are about the changes in the chat');
  expect(prompts[1].text).toContain('`src/a.ts` (new:4) [sent before, still open]: Use a clearer constant');
  expect(prompts[1].text).toMatch(/`src\/a\.ts` \(new:3\) \[outdated[^\]]*\]: Export z as well\n {2}> export \{ x, y \};/);

  // Colour transitions (disabled to enabled) must finish before axe samples contrast.
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const axe = await new AxeBuilder({ page }).include('[data-pane="diff"]').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(axe.violations).toEqual([]);
});

test('diff comments in a chat Noyce only watches: they go to another Noyce chat, or start a new chat with the review', async ({ page, openApp }) => {
  await useBuiltApp(page);
  await page.setViewportSize({ width: 1280, height: 1000 });
  // The first chat runs in another app. While `othersManaged` is true the other chats in its project are
  // Noyce chats that can take the review; after that, none can.
  let othersManaged = true;
  let watchedId = '';
  let watchedFolder = '';
  let otherId = '';
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    const sessions = body.sessions || [];
    sessions.forEach((s: Record<string, unknown>, index: number) => {
      s.project_name = 'review-project';
      s.managed = index === 0 ? false : othersManaged;
      if (index === 0) {
        s.surface_label = 'Claude desktop';
        s.repo_path = s.repo_path || '/home/dev/review-project';
        watchedId = String(s.id);
        watchedFolder = String(s.repo_path);
      } else if (index === 1) {
        otherId = String(s.id);
      }
    });
    return route.fulfill({ response, json: body });
  });
  // The agents Noyce can start, as the new-chat composer lists them.
  const card = (provider: string, name: string) => ({ provider, display_name: name, plan: null, windows: [], headline_window: null, enable_hint: null });
  await page.route('**/api/v1/providers/overview', (route) => route.fulfill({ json: [card('claude', 'Claude Code'), card('codex', 'Codex'), card('opencode', 'OpenCode')] }));
  let drafts: Record<string, unknown>[] = [];
  const prompts: { url: string; text: string; id: string }[] = [];
  const launches: Record<string, unknown>[] = [];
  await page.route('**/api/v1/sessions/launch', async (route) => {
    launches.push(route.request().postDataJSON());
    return route.fulfill({ json: { session_id: 'review-started-chat' } });
  });
  await page.route('**/api/v1/sessions/*/prompt', async (route) => {
    const body = route.request().postDataJSON();
    prompts.push({ url: route.request().url(), text: String(body.text || ''), id: String(body.id || '') });
    return route.fulfill({ json: { ok: true, status: 'sent' } });
  });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') {
      const patch = '@@ -1,3 +1,3 @@\n const x = 1;\n-const y = 2;\n+const y = 3;\n export { x, y };\n';
      return route.fulfill({ json: { type: 'session_changes', diff: header('src/a.ts') + patch, files: [{ path: 'src/a.ts', state: 'modified', added: 1, removed: 1 }] } });
    }
    if (body.type === 'review_drafts') {
      if (body.comments) drafts = body.comments;
      return route.fulfill({ json: { type: 'review_drafts', comments: drafts } });
    }
    return route.continue();
  });

  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await overview.getByRole('button', { name: /a\.ts/ }).click();
  const pane = page.locator('[data-pane="diff"]');
  const bar = pane.getByRole('group', { name: 'Review' });

  // Comments work here: one line says where they go, and the lines take comments.
  await expect(pane.getByRole('note')).toHaveText('This chat runs in Claude desktop, so Noyce sends your comments to another chat in this project.');
  const editor = page.getByRole('dialog', { name: 'Add review comment' });
  await pane.getByRole('button', { name: 'Comment on new line 2', exact: true }).click();
  await editor.getByLabel('Review comment').fill('Use a clearer constant');
  await editor.getByRole('button', { name: 'Save comment' }).click();
  await expect(editor).toBeHidden();
  expect(drafts).toHaveLength(1);

  // The watched chat itself is not a choice; the other Noyce chats in the project are.
  await pane.getByRole('combobox', { name: 'Send review to' }).click();
  const options = page.getByRole('option');
  expect(await options.count()).toBeGreaterThan(0);
  await expect(options.filter({ hasText: '(this chat)' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await bar.getByRole('button', { name: 'Send', exact: true }).click();
  const send = page.getByRole('dialog', { name: /^Send review to / });
  await send.getByRole('button', { name: 'Send 1 comment' }).click();
  await expect(send).toBeHidden();
  expect(prompts).toHaveLength(1);
  expect(prompts[0].url).toContain(`/sessions/${encodeURIComponent(otherId)}/prompt`);
  expect(prompts[0].url).not.toContain(encodeURIComponent(watchedId) + '/prompt');
  expect(prompts[0].text).toContain('These comments are about the changes in the chat');
  expect(prompts[0].text).toContain('Use a clearer constant');
  expect(typeof drafts[0].sentAt).toBe('string');

  // No other Noyce chat in the project: Start a new chat in the same folder, with the review as its first message.
  othersManaged = false;
  await page.reload();
  await page.locator('.chat-row').first().click();
  const showOverview = page.getByRole('button', { name: 'Show overview' });
  if (await showOverview.isVisible()) await showOverview.click();
  await overview.getByRole('button', { name: /a\.ts/ }).click();
  await expect(pane.getByRole('note')).toHaveText('This chat runs in Claude desktop, so your comments start a new Noyce chat in this project.');
  await expect(pane.getByRole('combobox', { name: 'Send review to' })).toHaveCount(0);
  await bar.getByRole('button', { name: 'Start a new chat' }).click();
  const start = page.getByRole('dialog', { name: 'Start a new chat with these comments' });
  await expect(start).toContainText('No other Noyce chat is open in this project.');
  await expect(start.getByLabel('Feedback preview')).toContainText('[sent before, still open]: Use a clearer constant');
  await start.getByRole('combobox', { name: 'Agent' }).click();
  expect((await page.getByRole('option').allInnerTexts()).map((t) => t.trim()).sort()).toEqual(['Claude Code', 'Codex', 'OpenCode']);
  await page.getByRole('option', { name: 'Codex', exact: true }).click();
  await start.getByRole('button', { name: 'Start chat' }).click();
  await expect.poll(() => launches.length).toBe(1);
  expect(launches[0]).toMatchObject({ agent: 'codex', repo_path: watchedFolder });
  await expect.poll(() => prompts.length).toBe(2);
  expect(prompts[1].url).toContain('/sessions/review-started-chat/prompt');
  expect(prompts[1].text).toContain('Use a clearer constant');
  expect(prompts[1].id).toMatch(/^review-[0-9a-f]{32}$/);
  // Once the comments are marked as sent, the new chat opens.
  await expect(page).toHaveURL(/#\/chat\/review-started-chat$/);
});

// Issue 1039: between the narrow layout and the width where everything fits, the header wrapped and
// Close dropped to a second row.
test('the diff header keeps View and Close on its first row at every pane width', async ({ page, openApp }) => {
  await useBuiltApp(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await managedChatsInOneProject(page);
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'session_changes') {
      return route.fulfill({
        json: {
          type: 'session_changes',
          diff: header('src/review.ts') + REVIEW_SHORT + header('src/other.ts') + OTHER,
          files: [
            { path: 'src/review.ts', state: 'modified', added: 4, removed: 3 },
            { path: 'src/other.ts', state: 'modified', added: 1, removed: 1 },
          ],
        },
      });
    }
    if (body.type === 'review_drafts') return route.fulfill({ json: { type: 'review_drafts', comments: [] } });
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('complementary', { name: 'Overview' }).getByRole('button', { name: /review\.ts/ }).click();
  const pane = page.locator('[data-pane="diff"]');
  await expect(pane.locator('.diff-file-count')).toHaveText('File 1 of 2');
  await expect(pane.getByRole('button', { name: 'Close diff' })).toBeVisible();

  // As the pane is when it opens, then from wide to narrow, through the widths where it used to wrap (561 to about 735 px).
  await expectHeadFits(pane, 'as opened');
  for (const width of [1000, 800, 760, 740, 720, 700, 680, 660, 640, 620, 600, 580, 560, 480, 400, 320]) {
    await paneWidth(pane, width);
    const row = await expectHeadFits(pane, `${width} px`);
    // One row while the pane is wide; in a narrow pane the two navigations have the second row to themselves.
    expect(row.navigation, `${width} px: the navigations are ${row.width > 640 ? 'on the first row' : 'under the first row'}`).toBe(row.width > 640);
  }
});

plain.describe('the diff header by itself', () => {
  let fixture: Awaited<ReturnType<typeof componentFixture>>;
  plain.beforeAll(async () => { plain.setTimeout(90_000); fixture = await componentFixture('fixtures/diff-head.tsx'); });
  plain.afterAll(async () => { await fixture?.dispose(); });

  async function openHead(page: Page, query = '') {
    await page.route('http://diff-head.test/**', (route) => {
      const { pathname } = new URL(route.request().url());
      if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
      if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
      return route.fulfill({ contentType: 'text/html', body: '<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"></head><body><div id="root"></div><script src="/fixture.js"></script></body></html>' });
    });
    await page.goto(`http://diff-head.test/${query}`);
    const pane = page.locator('[data-pane="diff"]');
    await expect(pane.getByRole('button', { name: 'Close diff' })).toBeVisible();
    return pane;
  }

  // Twelve files with a long path and four-figure counts, one file, a renamed file, and large text.
  for (const [name, query, scale] of [['many files', '', ''], ['one file', '?files=1', ''], ['a renamed file', '?renamed=1', ''], ['large text', '', '1.3']]) {
    plain(`View and Close stay on the first row from a wide pane to a narrow one: ${name}`, async ({ page }) => {
      await page.setViewportSize({ width: 1440, height: 900 });
      const pane = await openHead(page, query);
      if (scale) await page.evaluate((value) => document.documentElement.style.setProperty('--text-scale', value), scale);
      for (let width = 1100; width >= 320; width -= 10) {
        await paneWidth(pane, width);
        const row = await expectHeadFits(pane, `${width} px`);
        if (!scale) expect(row.navigation, `${width} px: the navigations are ${row.width > 640 ? 'on the first row' : 'under the first row'}`).toBe(row.width > 640);
      }
    });
  }

  for (const width of [1440, 760, 700, 641, 600, 390, 320]) {
    plain.describe(`touch, ${width} px wide`, () => {
      plain.use({ hasTouch: true, isMobile: true, viewport: { width, height: 800 } });
      plain('View and Close stay on the first row with buttons of touch size', async ({ page }) => {
        const pane = await openHead(page);
        // On a phone the pane is as wide as the screen; on a touch laptop it is a pane among others.
        for (const size of width > 760 ? [1100, 900, 760, 740, 700, 660, 640, 600, 480, 360] : [width]) {
          if (width > 760) await paneWidth(pane, size);
          await expectHeadFits(pane, `${size} px`);
        }
      });
    });
  }
});
