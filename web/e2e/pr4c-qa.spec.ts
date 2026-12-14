import AxeBuilder from '@axe-core/playwright';
import fs from 'node:fs';
import path from 'node:path';
import { test, expect } from './fixtures';

for (const width of [1440, 960, 390]) {
  for (const stress of [false, true]) {
    const scenario = stress ? 'stress' : 'normal';
    test(`Antigravity question card at ${width}px (${scenario}, dark and light)`, async ({ page, openApp }) => {
      await page.setViewportSize({ width, height: width === 1440 ? 900 : 844 });
      await page.route('**/app/app.js', (route) => route.fulfill({
        path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript',
      }));
      await page.route('**/app/app.css', (route) => route.fulfill({
        path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css',
      }));
      await openApp();
      if (width === 390) await page.getByRole('button', { name: 'Chats', exact: true }).click();
      await page.locator('.chat-row').first().click();
      const chatId = decodeURIComponent(new URL(page.url()).hash.split('/').at(-1)!);
      const questions = [{
        id: 'scope', header: 'Review scope', text: 'Which changes should I review?',
        options: [{ label: 'Current branch' }, { label: 'Uncommitted changes' }], free_text: true,
      }];
      if (stress) questions.push({
        id: 'tests', header: 'Verification', text: 'Which checks should follow the review of the profile migration and offline attachment handling?',
        options: [{ label: 'Desktop and phone browser checks' }, { label: 'Rust tests, lint and offline regression tests' }], free_text: true,
      });
      await page.route('**/api/v1/approvals', (route) => route.fulfill({ json: { items: [{
        id: 'antigravity-question-qa', session_id: chatId, agent: 'antigravity', tool: 'Question', summary: '', questions,
      }] } }));
      await page.reload();
      const card = page.getByRole('group', { name: 'The agent is asking' });
      await expect(card).toBeVisible();
      if (width === 390) {
        await expect.poll(() => card.locator('.question-option').evaluateAll((labels) =>
          labels.every((label) => (label as HTMLElement).offsetHeight >= 44))).toBe(true);
      }
      if (stress) {
        await card.getByRole('radio', { name: 'Current branch' }).check();
        await expect(card.getByRole('button', { name: 'Send answer' })).toBeDisabled();
      }
      const output = process.env.NOYCE_FOLLOWUP_QA_DIR;
      if (output) fs.mkdirSync(output, { recursive: true });
      for (const theme of ['dark', 'light']) {
        await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
        const audit = await new AxeBuilder({ page }).include('.question-card').withTags(['wcag2a', 'wcag2aa', 'wcag21aa']).analyze();
        expect(audit.violations).toEqual([]);
        if (output) await card.screenshot({ path: path.join(output, `question-${scenario}-${width}-${theme}.png`) });
      }
    });
  }
}
