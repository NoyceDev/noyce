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
