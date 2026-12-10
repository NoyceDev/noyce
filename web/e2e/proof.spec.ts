import { expect, test } from './fixtures';

test('desktop: attach proof output, inspect text, and transition review state', async ({ page, openApp }) => {
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();

  const proofSection = page.getByRole('region', { name: 'Proof attachments' });
  await expect(proofSection).toBeVisible();

  // Open composer and attach a test output proof item
  await proofSection.getByRole('button', { name: 'Add proof' }).click();
  await proofSection.getByRole('button', { name: 'Test', exact: true }).click();
  await proofSection.getByPlaceholder('Title (optional, e.g. Mobile 390px layout)').fill('Unit test run');
  await proofSection.getByPlaceholder('Paste test output, log lines, or trace...').fill('test result: ok. 14 passed; 0 failed');
  await proofSection.getByRole('button', { name: 'Attach proof' }).click();

  await expect(proofSection.locator('.proof-card-title', { hasText: 'Unit test run' })).toBeVisible();
  await expect(proofSection.getByText('1 item, unreviewed')).toBeVisible();

  const disclosure = proofSection.getByRole('button', { name: /^Proof / });
  await expect(disclosure).toHaveAttribute('aria-expanded', 'true');
  await disclosure.press('Enter');
  await expect(disclosure).toHaveAttribute('aria-expanded', 'false');
  await expect(proofSection.locator('.proof-card')).toHaveCount(0);
  await disclosure.press('Enter');
  await expect(proofSection.locator('.proof-card-title', { hasText: 'Unit test run' })).toBeVisible();


  // Transition to Needs work with a note
  await proofSection.getByRole('button', { name: 'Needs work' }).click();
  await expect(proofSection.getByText('1 item, 1 needs work')).toBeVisible();
  const noteInput = proofSection.getByLabel('Review note for Unit test run');
  await noteInput.fill('Add edge case for empty input');
  await proofSection.getByRole('button', { name: 'Save note' }).click();
  await expect(proofSection.getByText('Add edge case for empty input')).toBeVisible();

  // Inspect text output viewer and Copy button
  await expect(proofSection.getByText('test result: ok. 14 passed; 0 failed')).toBeVisible();
  await expect(proofSection.getByRole('button', { name: 'Copy' })).toBeVisible();

  // Transition to Looks good
  await proofSection.getByRole('button', { name: 'Looks good' }).click();
  await expect(proofSection.getByText('1 item, all looks good')).toBeVisible();
});

test('phone (390px): proof section renders inside viewport without horizontal overflow', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();

  // Open Overview sheet on phone
  const overviewBtn = page.getByRole('button', { name: /Overview/i }).first();
  await overviewBtn.click();

  const proofSection = page.getByRole('region', { name: 'Proof attachments' });
  await expect(proofSection).toBeVisible();

  const overflow = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
  expect(overflow).toBe(false);
});

// 1x1 PNG; enough for the browser to decode and report a natural size.
const PNG_1PX = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
  'base64',
);

async function attachScreenshotProof(page: import('@playwright/test').Page, title: string) {
  const proofSection = page.getByRole('region', { name: 'Proof attachments' });
  await expect(proofSection).toBeVisible();
  await proofSection.getByRole('button', { name: 'Add proof' }).click();
  await proofSection.getByRole('button', { name: 'Screenshot', exact: true }).click();
  await proofSection.getByPlaceholder('Title (optional, e.g. Mobile 390px layout)').fill(title);
  await proofSection.locator('input[type=file]').setInputFiles({ name: 'shot.png', mimeType: 'image/png', buffer: PNG_1PX });
  await proofSection.getByRole('button', { name: 'Attach proof' }).click();
  await expect(proofSection.locator('.proof-card-title', { hasText: title })).toBeVisible();
  const img = proofSection.locator('.proof-image-stage img');
  await expect.poll(() => img.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBeGreaterThan(0);
  await expect(proofSection.getByText('Could not load this image')).toHaveCount(0);
  // Issue: the picture decoded but its stage collapsed to 0px, so the preview showed an empty box.
  await expect.poll(() => proofSection.locator('.proof-image-stage .img-stage').evaluate((el) => el.clientHeight)).toBeGreaterThan(100);
  return proofSection;
}

test('desktop: screenshot proof renders under the daemon CSP and controls are styled', async ({ page, openApp }) => {
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  const proofSection = await attachScreenshotProof(page, 'Desktop shot');
  const border = await proofSection.locator('.proof-state-btn').first().evaluate((el) => getComputedStyle(el).borderTopWidth);
  expect(border).not.toBe('0px');
});

test('phone (390px): screenshot proof renders and review buttons are tappable', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  await page.getByRole('button', { name: /Overview/i }).first().click();
  const proofSection = await attachScreenshotProof(page, 'Phone shot');
  const h = await proofSection.locator('.proof-state-btn').first().evaluate((el) => el.getBoundingClientRect().height);
  expect(h).toBeGreaterThanOrEqual(44);
});

test('long proof titles and notes wrap inside a narrow Overview pane', async ({ page, openApp }) => {
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  const title = 'diagnostic-'.repeat(20);
  const proof = await attachScreenshotProof(page, title);
  await proof.evaluate((el) => { el.style.width = '210px'; });
  const note = 'diagnostic-'.repeat(12);
  await proof.getByLabel(`Review note for ${title}`).fill(note);
  await proof.getByRole('button', { name: 'Save note' }).click();
  await expect(proof.locator('.proof-card.is-selected .proof-card-note')).toHaveText(note);
  expect(await proof.evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(210);
});
