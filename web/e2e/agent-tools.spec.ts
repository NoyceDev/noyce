import path from 'node:path';
import type { Page } from '@playwright/test';
import { test, expect } from './fixtures';

// Settings > each integration > Agent tools, against the real daemon: the choice is saved per
// provider in the active profile. And an agent's write to an integration shows its full text in
// the chat before anyone can allow it.
test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) =>
    route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }),
  );
  await page.route('**/app/app.css', (route) =>
    route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }),
  );
});

async function openSection(page: Page, openApp: (hash?: string) => Promise<void>, name: string) {
  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name, exact: true }).click();
  await expect(page.getByRole('heading', { name, exact: true })).toBeVisible();
}

test('the Agent tools choice is saved per integration and survives a reload', async ({ page, openApp }) => {
  await openSection(page, openApp, 'GitHub');
  const github = page.getByRole('radiogroup', { name: 'Agent tools: what agents may write to GitHub' });
  await expect(github.getByRole('radio', { name: 'Ask first' })).toHaveAttribute('aria-checked', 'true');
  await expect(page.getByText('ask before they comment, post or change anything in GitHub')).toBeVisible();

  await github.getByRole('radio', { name: 'Off' }).click();
  await expect(github.getByRole('radio', { name: 'Off' })).toHaveAttribute('aria-checked', 'true');
  await expect(page.getByText('Agents can read GitHub but cannot write to it.')).toBeVisible();
  // The choice shows at once; the radios come back once the daemon saved it. A reload before then drops the save.
  await expect(github.getByRole('radio', { name: 'Off' })).toBeEnabled();

  await page.reload();
  await expect(page.locator('.app')).toBeVisible();
  await openSection(page, openApp, 'GitHub');
  await expect(page.getByRole('radiogroup', { name: 'Agent tools: what agents may write to GitHub' }).getByRole('radio', { name: 'Off' }))
    .toHaveAttribute('aria-checked', 'true');

  // Each provider has its own choice; Slack only posts.
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Slack', exact: true }).click();
  const slack = page.getByRole('radiogroup', { name: 'Agent tools: what agents may post to Slack' });
  await expect(slack.getByRole('radio', { name: 'Ask first' })).toHaveAttribute('aria-checked', 'true');
  await slack.getByRole('radio', { name: 'Allow' }).click();
  await expect(page.getByText("Agents in this profile's chats post to Slack without asking")).toBeVisible();

  // Put both back for the other tests on this daemon.
  await slack.getByRole('radio', { name: 'Ask first' }).click();
  await expect(slack.getByRole('radio', { name: 'Ask first' })).toHaveAttribute('aria-checked', 'true');
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'GitHub', exact: true }).click();
  await page.getByRole('radiogroup', { name: 'Agent tools: what agents may write to GitHub' }).getByRole('radio', { name: 'Ask first' }).click();
  await expect(page.getByRole('radiogroup', { name: 'Agent tools: what agents may write to GitHub' }).getByRole('radio', { name: 'Ask first' }))
    .toHaveAttribute('aria-checked', 'true');
});

test('on a phone the Agent tools choices are finger-sized', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Jira', exact: true }).click();
  const group = page.getByRole('radiogroup', { name: 'Agent tools: what agents may write to Jira' });
  await group.scrollIntoViewIfNeeded();
  for (const name of ['Ask first', 'Allow', 'Off']) {
    const box = await group.getByRole('radio', { name }).boundingBox();
    expect(box?.height ?? 0, name).toBeGreaterThanOrEqual(44);
  }
});

test('a write to an integration shows its full text in the chat and is never allowed blind from the bar', async ({ page, openApp }) => {
  await openApp();
  await page.locator('.chat-row').first().click();
  const chatId = decodeURIComponent(new URL(page.url()).hash.split('/').at(-1)!);
  const detail = 'Provider: GitHub\nAction: comment\nAccount: octo\nTarget: acme/app#7\n\nReproduced on main.\nThe fix is in #8.';
  const decisions: Record<string, unknown>[] = [];
  await page.route('**/api/v1/approvals', (route) => route.fulfill({ json: { items: decisions.length ? [] : [
    { id: 'write-1', session_id: chatId, agent: 'codex', tool: 'noyce_github', summary: 'GitHub comment on acme/app#7 as octo', detail },
  ] } }));
  await page.route('**/api/v1/approvals/write-1/decision', (route) => {
    decisions.push(route.request().postDataJSON());
    return route.fulfill({ json: { ok: true } });
  });
  await page.reload();
  const card = page.getByRole('group', { name: 'The agent is asking' });
  await expect(card).toContainText('GitHub comment on acme/app#7 as octo');
  const full = card.getByLabel('Exactly what will be sent');
  await expect(full).toContainText('Account: octo');
  await expect(full).toContainText('Reproduced on main.\nThe fix is in #8.');
  await expect(card.getByRole('button', { name: 'Always in this chat' })).toHaveCount(0);
  await card.getByRole('button', { name: 'Allow', exact: true }).click();
  await expect.poll(() => decisions).toEqual([{ decision: 'allow', scope: 'once' }]);

  // From another page, the bar only opens the chat.
  decisions.length = 0;
  await openApp('#/');
  const bar = page.getByRole('region', { name: 'Waiting for you' });
  await expect(bar).toContainText('GitHub comment on acme/app#7 as octo');
  await expect(bar.getByRole('button', { name: 'Open' })).toBeVisible();
  await expect(bar.getByRole('button', { name: 'Allow once' })).toHaveCount(0);
});
