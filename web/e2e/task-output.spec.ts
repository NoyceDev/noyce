// What a background task prints, read while it runs: a pane beside its chat, a window on Running.
import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

const origin = 'http://127.0.0.1:43210';
const assets = path.resolve(__dirname, '../../crates/daemon/src');

/** A task that prints a line for every question, and a progress line that is written over. */
async function serve(page: Page, { ends = Infinity, readable = true } = {}) {
  const seen = { asked: [] as Record<string, unknown>[], other: new Set<string>(), open: 0, most: 0, lines: 0 };
  const task = (state: string) => ({ id: 'job-1', label: 'Run all checks', state, elapsed_seconds: 60 + seen.lines, trust: 'estimated', output: readable });
  await page.route(`${origin}/**`, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === '/') return route.fulfill({ path: path.join(assets, 'app-ui.html') });
    if (url.pathname === '/app/app.js') return route.fulfill({ path: path.join(assets, 'app-ui.js') });
    if (url.pathname === '/app/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css') });
    if (url.pathname === '/api/v1/sessions') return route.fulfill({ json: { sessions: [{ id: 'codex:one', title: 'Check the build', agent: 'codex', repo_path: '/workspace/test', managed: true, last_event_at: new Date().toISOString() }] } });
    if (url.pathname !== '/api/v1/command') return route.fulfill({ status: 404 });
    const request = route.request().postDataJSON() as Record<string, unknown>;
    if (request.type === 'running') {
      return route.fulfill({ json: { type: 'running', observed_at: new Date().toISOString(), chats: [{ session_id: 'codex:one', agent: 'codex', title: 'Check the build', busy: true, place: 'computer', place_name: '', processes: [], ports: [], process_notice: null, tasks_notice: null, tasks: [task('running')] }] } });
    }
    if (request.type !== 'task_output') { seen.other.add(String(request.type)); return route.fulfill({ json: { type: request.type } }); }
    seen.asked.push(request);
    seen.open += 1;
    seen.most = Math.max(seen.most, seen.open);
    await new Promise((done) => { setTimeout(done, request.after === undefined ? 0 : 120); });
    seen.open -= 1;
    const from = request.after === undefined ? 0 : Number(request.after);
    const first = from === 0;
    if (first) seen.lines = Math.max(seen.lines, 60);
    else if (seen.lines < ends) seen.lines += 1;
    const text = Array.from({ length: seen.lines - from }, (_, i) => `check ${from + i + 1} passed\n`).join('');
    await route.fulfill({ json: { type: 'task_output', task: task(seen.lines >= ends ? 'completed' : 'running'), notice: null, text, line: seen.lines >= ends ? '' : `at ${seen.lines}%`, next: seen.lines, seen: seen.lines, fresh: first, cut: false } }).catch(() => undefined);
  });
  return seen;
}

const fromEnd = (page: Page) => page.locator('.task-output-scroll').evaluate((el) => Math.round(el.scrollHeight - el.scrollTop - el.clientHeight));

async function openPane(page: Page) {
  await page.goto(`${origin}/#/chat/codex:one`);
  await page.locator('.live-activity-pill').click();
  await page.getByRole('dialog', { name: 'Running activity' }).getByRole('button', { name: /Run all checks/ }).click();
  const pane = page.getByRole('region', { name: 'Background task: Run all checks' });
  await expect(pane).toBeVisible();
  await expect(page.getByRole('dialog', { name: 'Running activity' })).toHaveCount(0);
  return pane;
}

for (const width of [1440, 390]) {
  test(`a background task opens in a pane and shows its output as it is printed at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 840 });
    const seen = await serve(page);
    const pane = await openPane(page);
    const text = pane.locator('pre');
    await expect(text).toContainText('check 61 passed');
    const box = (await pane.boundingBox())!;
    expect(box.width).toBeGreaterThan(250);
    expect(box.x + box.width).toBeLessThanOrEqual(width + 1);
    // New lines come by themselves and stay in view; the progress line is written over, not repeated.
    await expect(text).toContainText('check 66 passed');
    await expect.poll(() => fromEnd(page)).toBeLessThanOrEqual(1);
    expect((await text.innerText()).match(/at \d+%/g)).toHaveLength(1);
    expect((await text.innerText()).match(/check 60 passed/g)).toHaveLength(1);
    // One question at a time.
    expect(seen.most).toBe(1);
    // Only to read: nothing in the pane takes text.
    await expect(pane.locator('input, textarea, [contenteditable="true"]')).toHaveCount(0);
    // Scrolling up stops the following, also when a new line comes before the browser says that
    // it scrolled; the button brings the end back.
    await pane.locator('.task-output-scroll').evaluate((el) => {
      const late = (event: Event) => event.stopImmediatePropagation();
      document.addEventListener('scroll', late, true);
      setTimeout(() => document.removeEventListener('scroll', late, true), 1_500);
      el.scrollTop = 0;
    });
    const count = seen.lines;
    await expect.poll(() => seen.lines).toBeGreaterThan(count + 3);
    expect(await pane.locator('.task-output-scroll').evaluate((el) => el.scrollTop)).toBe(0);
    await pane.getByRole('button', { name: 'Go to the newest output' }).click();
    await expect.poll(() => fromEnd(page)).toBeLessThanOrEqual(1);
    const axe = await new AxeBuilder({ page }).include('.task-output').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
    expect(axe.violations).toEqual([]);
    await page.screenshot({ path: `test-results/task-output-${width}.png` });
    // Closed, it asks no more.
    await pane.getByRole('button', { name: 'Close Run all checks' }).click();
    await expect(pane).toHaveCount(0);
    await page.waitForTimeout(400);
    const asked = seen.asked.length;
    await page.waitForTimeout(700);
    expect(seen.asked.length).toBe(asked);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}

test('an ended task says so, keeps its output and is asked about no more; the pane comes back after a reload', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 840 });
  const seen = await serve(page, { ends: 64 });
  const pane = await openPane(page);
  await expect(pane.getByRole('status')).toHaveText('Finished');
  await expect(pane.locator('pre')).toContainText('check 64 passed');
  await page.waitForTimeout(1500);
  const asked = seen.asked.length;
  await page.waitForTimeout(1500);
  expect(seen.asked.length).toBe(asked);
  await page.reload();
  await expect(page.getByRole('region', { name: 'Background task: Run all checks' }).locator('pre')).toContainText('check 64 passed');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('text of the output can be selected while it grows, and goes into the message', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 840 });
  const seen = await serve(page);
  const pane = await openPane(page);
  await expect(pane.locator('pre')).toContainText('check 61 passed');
  const place = (await pane.locator('.task-output-scroll').boundingBox())!;
  await page.mouse.move(place.x + 20, place.y + 30);
  await page.mouse.down();
  await page.mouse.move(place.x + 160, place.y + 70, { steps: 5 });
  await page.mouse.up();
  const picked = await page.evaluate(() => getSelection()!.toString());
  expect(picked).toMatch(/check \d+/);
  // A new line does not take the selection away.
  await page.waitForTimeout(900);
  expect(await page.evaluate(() => getSelection()!.toString())).toBe(picked);
  await expect(pane.getByRole('status')).toHaveText('Paused while text is selected');
  await page.getByRole('toolbar', { name: 'Selected text' }).getByRole('button', { name: 'Quote' }).click();
  await expect(page.locator('#composer-input')).toHaveValue(/check \d+/);
  // Then the output goes on.
  await page.evaluate(() => getSelection()!.removeAllRanges());
  const count = seen.lines;
  await expect.poll(() => seen.lines).toBeGreaterThan(count);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('a task whose output cannot be read is a plain line', async ({ page }) => {
  await serve(page, { readable: false });
  await page.goto(`${origin}/#/chat/codex:one`);
  await page.locator('.live-activity-pill').click();
  const dialog = page.getByRole('dialog', { name: 'Running activity' });
  await expect(dialog.getByText('Run all checks')).toBeVisible();
  await expect(dialog.getByRole('button', { name: /Run all checks/ })).toHaveCount(0);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('the Running page shows the output in a window', async ({ page }) => {
  const seen = await serve(page);
  await page.goto(`${origin}/#/running`);
  const main = page.getByRole('main', { name: 'Running' });
  await main.getByRole('button', { name: /^Check the build/ }).click();
  await main.getByRole('button', { name: 'Show the output of Run all checks' }).click();
  const shown = page.getByRole('dialog', { name: 'Background task: Run all checks' });
  await expect(shown.locator('pre')).toContainText('check 62 passed');
  await page.screenshot({ path: 'test-results/task-output-window.png' });
  await page.keyboard.press('Escape');
  await expect(shown).toHaveCount(0);
  await page.waitForTimeout(400);
  const asked = seen.asked.length;
  await page.waitForTimeout(600);
  expect(seen.asked.length).toBe(asked);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});
