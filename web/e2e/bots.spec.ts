import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { test, expect } from './fixtures';

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

test('bots: named bots share a source, say how they connect, and the form explains what is missing', async ({ page, openApp, daemon }) => {
  const command = (body: object) => page.request.post(`${daemon.base}/api/v1/command`, { headers: { Authorization: `Bearer ${daemon.token}` }, data: body });
  await openApp('#/automations');
  await page.getByRole('tab', { name: 'Bots' }).click();
  await expect(page.getByText('Let people ask an agent for work from Slack, Discord, GitHub or Linear. Only people you list can ask, and you choose whether each request waits for your approval.')).toBeVisible();

  const saved = await (await command({ type: 'bot_connector_save', kind: 'slack', enabled: true, intake: true, name: 'Reviewer', alias: 'reviewer', repo: daemon.home, agent: 'claude-code', fallbacks: [{ agent: 'codex' }], allowed_users: ['U012AB3CD'], budget_usd: 2 })).json();
  expect(saved.type).toBe('bot_connector_saved');
  const card = page.getByRole('article', { name: 'Reviewer' });
  await expect(card).toBeVisible();
  await expect(card.getByText('Claude Code, then Codex', { exact: false })).toBeVisible();
  // Listed people run right away by default; pull requests open only when a request asks.
  await expect(card.getByText('Runs right away for listed people · opens a draft pull request when asked')).toBeVisible();
  // No app-level token in a fresh home: the card says so and how to fix it, never "Connected".
  await expect(card.getByText(/Can't connect: No app-level token is saved/)).toBeVisible();
  await expect(card.getByText(/To fix: Create an app-level token/)).toBeVisible();

  await page.getByRole('button', { name: 'Add a bot' }).click();
  const form = page.getByRole('form', { name: 'Add a bot' });
  for (const part of ['Name', 'Connect', 'Where', 'Who can ask', 'Pull requests', 'Instructions']) await expect(form.getByRole('group', { name: part })).toBeVisible();
  // Ask me first is off for listed people, and on by default once a whole channel may ask.
  const askFirst = form.getByRole('switch', { name: 'Ask me first' });
  await expect(askFirst).toHaveAttribute('aria-checked', 'false');
  await form.getByLabel('Channels where anyone can ask (optional)').fill('C012AB3CD');
  await expect(askFirst).toHaveAttribute('aria-checked', 'true');
  await expect(form.getByText('This is on because anyone in an open channel can ask, including people you have not listed.')).toBeVisible();
  await askFirst.click();
  await expect(askFirst).toHaveAttribute('aria-checked', 'false');
  await expect(form.getByText('Requests from people allowed here start right away. You can stop any run from Activity.')).toBeVisible();
  await expect(form.getByRole('combobox', { name: 'Open pull requests' })).toContainText('When asked');
  await expect(form.getByRole('combobox', { name: 'Requests made while Noyce was off' })).toContainText('Run if under 12 hours old');
  await expect(form.getByText('This bot shares the Slack connection with Reviewer.')).toBeVisible();
  await form.getByLabel('Word that picks it').fill('reviewer');
  await form.getByRole('button', { name: 'Save and turn on' }).click();
  await expect(form.getByText('Give the bot a name, like Reviewer.')).toBeVisible();
  await expect(form.getByText('Reviewer already uses this word.')).toBeVisible();
  await expect(form.getByText('Choose the project folder the agent works in.')).toBeVisible();
  expect((await new AxeBuilder({ page }).include('.bots-form').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
  await form.getByRole('button', { name: 'Cancel', exact: true }).click();

  await card.getByRole('button', { name: 'Edit' }).click();
  await expect(page.getByText('Changes apply to the next request. Requests already running keep the settings they started with.')).toBeVisible();
  await expect(page.getByLabel('Memory', { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Export memory' })).toBeVisible();
  await page.getByRole('button', { name: 'Clear memory' }).click();
  await expect(page.getByText('Clear all notes?')).toBeVisible();
  await page.getByRole('button', { name: 'Keep' }).click();
  await page.getByRole('button', { name: 'Remove bot' }).click();
  await page.getByRole('group', { name: 'Confirm removing the bot' }).getByRole('button', { name: 'Remove' }).click();
  await expect(page.getByText('Let people ask an agent for work from Slack, Discord, GitHub or Linear. Only people you list can ask, and you choose whether each request waits for your approval.')).toBeVisible();
});

test('bots: a default for all bots is saved by the daemon, shown in each bot, and works by keyboard', async ({ page, openApp, daemon }) => {
  const command = (body: object) => page.request.post(`${daemon.base}/api/v1/command`, { headers: { Authorization: `Bearer ${daemon.token}` }, data: body });
  await openApp('#/automations');
  await page.getByRole('tab', { name: 'Bots' }).click();
  // With no bot yet the default is not offered; it appears once a bot exists.
  await expect(page.getByRole('region', { name: 'Default for all bots' })).toHaveCount(0);
  await command({ type: 'bot_connector_save', kind: 'slack', enabled: true, intake: true, name: 'Reviewer', alias: 'reviewer', repo: daemon.home, agent: 'claude-code', allowed_users: ['U012AB3CD'] });
  await page.reload();
  await page.getByRole('tab', { name: 'Bots' }).click();
  const section = page.getByRole('region', { name: 'Default for all bots' });
  await expect(section).toBeVisible();
  const agent = section.getByRole('combobox', { name: 'Default agent for all bots' });
  await expect(agent).toContainText('No preference');
  // Effort is only offered for what the chosen agent's model supports.
  await expect(section.getByRole('combobox', { name: 'Default effort for all bots' })).toBeDisabled();
  await agent.focus();
  await page.keyboard.press('Enter');
  await page.getByRole('option', { name: 'Codex' }).click();
  const save = section.getByRole('button', { name: 'Save default' });
  await expect(save).toBeEnabled();
  await save.focus();
  await page.keyboard.press('Enter');
  await expect(section.getByRole('status')).toContainText('Saved.');
  const stored = await (await command({ type: 'bot_defaults_get' })).json();
  expect(stored.defaults).toEqual({ agent: 'codex', model: '', effort: '' });
  // An effort the agent cannot use is refused with what happened and how to fix it.
  const refused = await (await command({ type: 'bot_defaults_save', agent: 'antigravity', effort: 'high' })).json();
  expect(refused.message).toBe('Antigravity cannot use high thinking effort. Pick another effort in Automations, Bots, or leave it on Default.');
  expect((await new AxeBuilder({ page }).include('.bots-defaults').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
  // A new bot starts on the all-bots agent, and its Default options say what they resolve to.
  await page.getByRole('button', { name: 'Add a bot' }).click();
  const form = page.getByRole('form', { name: 'Add a bot' });
  await expect(form.getByRole('combobox', { name: 'Agent', exact: true })).toContainText('Codex');
  await expect(form.getByRole('combobox', { name: 'Agent model' })).toContainText('Default');
});
