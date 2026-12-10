import { test, expect } from './fixtures';

// B1: wheel-scrolling a Settings page must never change a dropdown (it used to save a model by accident).
test('wheel over every dropdown in General settings changes and saves nothing', async ({ page, openApp }) => {
  await openApp('#settings');
  const dialog = page.getByRole('dialog');
  const boxes = dialog.getByRole('combobox');
  const count = await boxes.count();
  const before: string[] = [];
  for (let i = 0; i < count; i++) before.push((await boxes.nth(i).innerText()).trim());
  const saves: string[] = [];
  page.on('request', (r) => { if (r.method() === 'POST' && r.url().includes('routing/policy')) saves.push(r.url()); });
  for (let i = 0; i < count; i++) {
    await boxes.nth(i).scrollIntoViewIfNeeded();
    await boxes.nth(i).hover();
    await page.mouse.wheel(0, 240);
    await page.mouse.wheel(0, -240);
  }
  for (let i = 0; i < count; i++) expect((await boxes.nth(i).innerText()).trim()).toBe(before[i]);
  expect(saves).toEqual([]);
  await expect(dialog.getByText('Saved', { exact: true })).toHaveCount(0);
});
