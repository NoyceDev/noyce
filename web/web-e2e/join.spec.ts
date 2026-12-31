import { expect, test } from '@playwright/test';

const LINK = `${'a'.repeat(32)}.${'b'.repeat(64)}.${'c'.repeat(64)}`;

test('an invitation opens on the site, is kept out of search and caches, and hides its secret at once', async ({ page }) => {
  // The secret stands behind the hash: no request may carry it, to this site or another one.
  const asked: string[] = [];
  page.on('request', (it) => asked.push(`${it.url()} ${it.headers().referer ?? ''} ${it.postData() ?? ''}`));
  const reply = await page.goto(`/join#${LINK}`);
  expect(reply!.headers()['x-robots-tag']).toContain('noindex');
  expect(reply!.headers()['cache-control']).toContain('no-store');
  expect(reply!.headers()['referrer-policy']).toBe('no-referrer');
  await expect(page.getByLabel('Your name, so they know who asks')).toBeVisible({ timeout: 40_000 });
  expect(new URL(page.url()).hash).toBe(`#${'a'.repeat(32)}`);
  await expect(page.getByRole('button', { name: 'Ask to come in' })).toBeDisabled();
  expect(asked.filter((it) => it.includes('cccc') || it.includes('bbbb'))).toEqual([]);
});

test('a link without its end says so', async ({ page }) => {
  await page.goto(`/join#${LINK.slice(0, 60)}`);
  await expect(page.getByRole('heading', { name: 'This link is not complete' })).toBeVisible({ timeout: 40_000 });
});

for (const size of [{ width: 1440, height: 900 }, { width: 390, height: 844 }]) {
  test(`it has the whole screen, without the site's menu and footer over the chat, ${size.width}`, async ({ page }) => {
    await page.setViewportSize(size);
    await page.goto(`/join#${LINK}`);
    await expect(page.getByLabel('Your name, so they know who asks')).toBeVisible({ timeout: 40_000 });
    await expect(page.getByRole('link', { name: 'Changelog' })).toHaveCount(0);
    await expect(page.getByRole('navigation')).toHaveCount(0);
    // Where the title of the chat stands, nothing else is on top.
    expect(await page.evaluate(() => Boolean(document.elementFromPoint(40, 20)?.closest('.join-page')))).toBe(true);
  });
}
