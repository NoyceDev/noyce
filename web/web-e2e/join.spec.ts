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
