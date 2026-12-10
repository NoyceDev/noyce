import { test, expect, type Page } from '@playwright/test';
import path from 'node:path';
import { componentFixture } from './component-fixture';

// The shared Select: no wheel-to-change, full keyboard use, ARIA, and a popup that stays in the window.
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/select.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

test.beforeEach(async ({ page }) => {
  await page.route('http://select.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<link rel="stylesheet" href="/app.css"><div id="fixture"></div><script src="/fixture.js"></script>' });
  });
});

const log = (page: Page) => page.locator('#log').innerText();

test('the wheel over a closed select never changes it or its value', async ({ page }) => {
  await page.goto('http://select.test');
  const fruit = page.getByRole('combobox', { name: 'Fruit', exact: true });
  await fruit.focus();
  await fruit.hover();
  await page.mouse.wheel(0, 300);
  await page.mouse.wheel(0, -300);
  await expect(fruit).toContainText('Apple');
  expect(await log(page)).toBe('');
  const many = page.getByRole('combobox', { name: 'Many', exact: true });
  await many.hover();
  await page.mouse.wheel(0, 500);
  await expect(many).toContainText('Option 01');
  expect(await log(page)).toBe('');
});

test('the wheel over an open list scrolls the list and changes nothing', async ({ page }) => {
  await page.goto('http://select.test');
  await page.getByRole('combobox', { name: 'Many', exact: true }).click();
  const list = page.getByRole('listbox', { name: 'Many', exact: true });
  await expect(list).toBeVisible();
  await list.hover();
  await page.mouse.wheel(0, 400);
  await expect.poll(() => list.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  await expect(list).toBeVisible();
  expect(await log(page)).toBe('');
});

test('keyboard: arrows, Home, End, Enter, Escape and typeahead, skipping disabled options', async ({ page }) => {
  await page.goto('http://select.test');
  const fruit = page.getByRole('combobox', { name: 'Fruit', exact: true });
  await fruit.focus();
  await expect(fruit).toHaveAttribute('aria-expanded', 'false');
  await page.keyboard.press('ArrowDown');
  await expect(fruit).toHaveAttribute('aria-expanded', 'true');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('option', { name: 'Cherry' })).toHaveAttribute('data-active', '');
  await page.keyboard.press('Home');
  await expect(page.getByRole('option', { name: 'Apple' })).toHaveAttribute('data-active', '');
  await page.keyboard.press('End');
  await page.keyboard.press('Enter');
  await expect(fruit).toContainText('Cherry');
  await expect(fruit).toHaveAttribute('aria-expanded', 'false');
  await page.keyboard.press('Enter');
  await page.keyboard.press('Escape');
  await expect(fruit).toHaveAttribute('aria-expanded', 'false');
  await expect(fruit).toContainText('Cherry');
  await page.keyboard.press('b');
  await page.keyboard.press('Enter');
  await expect(fruit).toContainText('Banana');
  expect(await log(page)).toBe('fruit:cherry,fruit:banana');
});

test('ARIA: combobox controls a listbox of options and a disabled option cannot be chosen', async ({ page }) => {
  await page.goto('http://select.test');
  const fruit = page.getByRole('combobox', { name: 'Fruit', exact: true });
  await fruit.click();
  const controls = await fruit.getAttribute('aria-controls');
  expect(await page.locator(`#${controls}`).getAttribute('role')).toBe('listbox');
  await expect(page.getByRole('option')).toHaveCount(4);
  await expect(page.getByRole('option', { name: 'Apple' })).toHaveAttribute('aria-selected', 'true');
  await page.getByRole('option', { name: 'Blueberry' }).click({ force: true });
  await expect(fruit).toContainText('Apple');
  await expect(fruit).toHaveAttribute('aria-expanded', 'true');
});

test('closes on outside click and on page scroll', async ({ page }) => {
  await page.goto('http://select.test');
  const fruit = page.getByRole('combobox', { name: 'Fruit', exact: true });
  await fruit.click();
  await page.mouse.click(5, 5);
  await expect(fruit).toHaveAttribute('aria-expanded', 'false');
  await fruit.click();
  await page.evaluate(() => window.scrollBy(0, 200));
  await expect(fruit).toHaveAttribute('aria-expanded', 'false');
  expect(await log(page)).toBe('');
});

test('disabled and empty selects do not open', async ({ page }) => {
  await page.goto('http://select.test');
  const locked = page.getByRole('combobox', { name: 'Disabled', exact: true });
  await expect(locked).toBeDisabled();
  const empty = page.getByRole('combobox', { name: 'Empty', exact: true });
  await expect(empty).toBeDisabled();
  await locked.hover();
  await page.mouse.wheel(0, 200);
  expect(await log(page)).toBe('');
});

for (const width of [1280, 320]) {
  test(`popup stays inside the window with long labels and many options at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 600 });
    await page.goto('http://select.test');
    for (const name of ['Long', 'Many']) {
      const trigger = page.getByRole('combobox', { name, exact: true });
      await trigger.scrollIntoViewIfNeeded();
      await trigger.click();
      const list = page.getByRole('listbox', { name, exact: true });
      const box = (await list.boundingBox())!;
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.y).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width).toBeLessThanOrEqual(width);
      expect(box.y + box.height).toBeLessThanOrEqual(600);
      const t = (await trigger.boundingBox())!;
      expect(t.x + t.width).toBeLessThanOrEqual(width);
      await page.keyboard.press('Escape');
    }
  });
}

test('opens upward when there is no room below', async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 500 });
  await page.goto('http://select.test');
  const many = page.getByRole('combobox', { name: 'Many', exact: true });
  await many.evaluate((el) => { el.scrollIntoView({ block: 'end' }); });
  await many.click();
  const list = page.getByRole('listbox', { name: 'Many', exact: true });
  const [l, t] = [(await list.boundingBox())!, (await many.boundingBox())!];
  expect(l.y + l.height).toBeLessThanOrEqual(500);
  expect(l.y).toBeGreaterThanOrEqual(0);
  expect(t.y).toBeGreaterThanOrEqual(0);
});

test('opening near the edge of a scrollable container with a long list stays open', async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 420 });
  await page.goto('http://select.test');
  const scroller = page.getByTestId('scroller');
  await scroller.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  const edge = page.getByRole('combobox', { name: 'Edge', exact: true });
  await edge.scrollIntoViewIfNeeded();
  await edge.click();
  const list = page.getByRole('listbox', { name: 'Edge', exact: true });
  await expect(list).toBeVisible();
  // The active option (Option 55, far down the list) is scrolled into view on open; give any
  // scroll event it causes time to arrive and prove it did not close the popup.
  await page.waitForTimeout(400);
  await expect(list).toBeVisible();
  for (let i = 0; i < 4; i += 1) await edge.press('ArrowUp');
  await page.waitForTimeout(200);
  await expect(list).toBeVisible();
  await expect(edge).toHaveAttribute('aria-expanded', 'true');
});
