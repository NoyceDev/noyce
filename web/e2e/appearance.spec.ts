import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';

// Settings > Appearance: true black by default, and colours of their own for Light and Dark.
const openAppearance = async (page: Page) => {
  await page.locator('.settings').getByRole('button', { name: 'Appearance', exact: true }).click();
};
const token = (page: Page, name: string) => page.evaluate((n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim().toLowerCase(), name);

test('the app opens in true black with nothing saved, and a choice of System is kept', async ({ page, openApp }) => {
  await page.emulateMedia({ colorScheme: 'light' });
  await openApp('#settings');
  expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe('rgb(0, 0, 0)');
  await openAppearance(page);
  const theme = page.getByRole('radiogroup', { name: 'Theme' });
  await expect(theme.getByRole('radio', { name: 'Dark' })).toBeChecked();
  await theme.getByRole('radio', { name: 'System' }).click();
  expect(await token(page, '--canvas')).toBe('#f5eee5');
  await page.reload();
  await openApp('#settings');
  await openAppearance(page);
  await expect(page.getByRole('radio', { name: 'System' })).toBeChecked();
  expect(await token(page, '--canvas')).toBe('#f5eee5');
});

test('Light and Dark take their own colours, which survive a restart and can be reset', async ({ page, openApp }) => {
  await openApp('#settings');
  await openAppearance(page);
  const background = page.getByLabel('Dark theme background, hex value');
  await expect(background).toHaveValue('000000');
  await background.fill('#101014');
  expect(await token(page, '--canvas')).toBe('#101014');
  await page.getByLabel('Dark theme accent, hex value').fill('FF0000');
  await page.getByRole('radio', { name: 'Light' }).click();
  expect(await token(page, '--canvas')).toBe('#f5eee5');
  await page.getByRole('radio', { name: 'Dark' }).click();
  await page.reload();
  await openApp('#settings');
  await openAppearance(page);
  await expect(background).toHaveValue('101014');
  expect(await token(page, '--canvas')).toBe('#101014');
  await page.getByRole('button', { name: 'Reset the Dark theme colors' }).click();
  await expect(background).toHaveValue('000000');
  expect(await token(page, '--canvas')).toBe('#000000');
  await expect(page.getByRole('button', { name: 'Reset the Dark theme colors' })).toHaveCount(0);
});

test('half a colour changes nothing, and the font size reaches the page', async ({ page, openApp }) => {
  await openApp('#settings');
  await openAppearance(page);
  const accent = page.getByLabel('Dark theme accent, hex value');
  await accent.fill('ff');
  await accent.blur();
  await expect(accent).toHaveValue('8FB7BE');
  const size = () => page.evaluate(() => parseFloat(getComputedStyle(document.body).fontSize));
  const before = await size();
  await page.getByRole('combobox', { name: 'Font size' }).click();
  await page.getByRole('option', { name: 'Extra large' }).click();
  expect(await size()).toBeCloseTo(before * 1.2, 1);
  await page.reload();
  await openApp('#settings');
  await openAppearance(page);
  expect(await size()).toBeCloseTo(before * 1.2, 1);
});

for (const width of [1280, 390]) for (const mode of ['dark', 'light']) {
  test(`Appearance is readable and fits at ${width}px in ${mode}, with custom colours too`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height: 860 });
    await page.addInitScript((m) => localStorage.setItem('noyce-theme', m), mode);
    await openApp('#settings');
    await openAppearance(page);
    for (const summary of await page.getByText('Code preview').all()) await summary.click();
    for (const accent of [null, 'FF0000', '103C46']) {
      if (accent) await page.getByLabel(`${mode === 'dark' ? 'Dark' : 'Light'} theme accent, hex value`).fill(accent);
      // The page header stays on top while scrolling; a field under it is not a small target.
      await page.locator('.set-body').evaluate((el) => { el.scrollTop = 0; });
      const axe = await new AxeBuilder({ page }).include('.settings').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
      expect(axe.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual([]);
    }
    expect(await page.evaluate(() => { const b = document.querySelector('.set-body')!; return b.scrollWidth - b.clientWidth; })).toBeLessThanOrEqual(0);
  });
}
