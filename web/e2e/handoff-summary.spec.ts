import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { test, expect, setTheme } from './fixtures';

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

/** The composer's chat, made switchable, with both agents on offer. */
async function chatWith(page: Page, prep: Record<string, unknown>) {
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const session of body.sessions ?? []) Object.assign(session, { managed: true, agent: 'claude-code' });
    await route.fulfill({ response, json: body });
  });
  await page.route(/\/api\/v1\/model-catalog$/, (route) => route.fulfill({ json: { providers: [
    { agent: 'claude-code', models: [{ model: 'claude-opus-5', display_name: 'Claude Opus 5' }] },
    { agent: 'codex', models: [{ model: 'gpt-5.4', display_name: 'GPT-5.4' }] },
  ] } }));
  await page.route('**/handoff/prepare', (route) => route.fulfill({ json: {
    needs_question: true, trimmed: true, mode: 'ask', outgoing_agent: 'claude-code', outgoing_agent_name: 'Claude Code',
    ai_available: true, ai_in_chat: true, ai_unavailable_reason: null,
    brief: BRIEF, approx_tokens: 4900, shortened_messages: 12, noyce_summary: '', ...prep,
  } }));
  const sent: Record<string, unknown>[] = [];
  await page.route(/\/api\/v1\/sessions\/[^/]+\/switch$/, (route) => {
    sent.push(route.request().postDataJSON() as Record<string, unknown>);
    return route.fulfill({ json: { ok: true, agent: 'codex', model: 'gpt-5.4' } });
  });
  return sent;
}

const BRIEF = '## Asked for and not reported done\n- At the end, update the README.';

async function pickCodex(page: Page) {
  await page.locator('.chat-row').first().click();
  await page.locator('.model-btn').first().click();
  await page.getByRole('menu', { name: 'Agent' }).locator('> button.menu-item[aria-checked="false"]').first().click();
  return page.getByRole('dialog', { name: /^Hand this chat to / });
}

test('Settings keep how long chats are handed over and how large a brief is', async ({ page, openApp }) => {
  await openApp('#/');
  const openSettings = () => page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
  await openSettings();
  const long = page.getByRole('radiogroup', { name: 'Long chats' });
  const size = page.getByRole('radiogroup', { name: 'Brief size' });
  await expect(long.getByRole('radio', { name: 'Show the brief first' })).toHaveAttribute('aria-checked', 'true');
  await expect(size.getByRole('radio', { name: 'Standard' })).toHaveAttribute('aria-checked', 'true');
  await long.getByRole('radio', { name: 'Switch right away' }).click();
  await size.getByRole('radio', { name: 'Large' }).click();
  await expect(size.getByRole('radio', { name: 'Large' })).toHaveAttribute('aria-checked', 'true');
  // Read back from the daemon, not from the page.
  await page.reload();
  await openSettings();
  await expect(long.getByRole('radio', { name: 'Switch right away' })).toHaveAttribute('aria-checked', 'true');
  await expect(size.getByRole('radio', { name: 'Large' })).toHaveAttribute('aria-checked', 'true');
  await size.getByRole('radio', { name: 'Standard' }).click();
  await expect(size.getByRole('radio', { name: 'Standard' })).toHaveAttribute('aria-checked', 'true');
  await long.getByRole('radio', { name: 'Show the brief first' }).click();
  await expect(long.getByRole('radio', { name: 'Show the brief first' })).toHaveAttribute('aria-checked', 'true');
});

test('a long chat shows its brief; the next step and edits go with the switch', async ({ page, openApp }, testInfo) => {
  const sent = await chatWith(page, { ai_available: false, ai_in_chat: false, ai_unavailable_reason: "Claude Code's usage limit is used up." });
  let policy: Record<string, unknown> | null = null;
  await page.route(/\/api\/v1\/routing\/policy/, (route) => {
    if (route.request().method() !== 'POST') return route.continue();
    policy = route.request().postDataJSON() as Record<string, unknown>;
    return route.fulfill({ json: { ok: true } });
  });
  await openApp();
  const modal = await pickCodex(page);
  await expect(modal).toContainText('12 older messages are shortened or left out.');
  // No summary is offered while the outgoing agent is out of quota.
  await expect(modal.getByRole('button', { name: 'Add a summary' })).toHaveCount(0);
  const goal = modal.getByRole('textbox', { name: /do next/ });
  await expect(goal).toBeFocused();
  await goal.fill('Fix the failing test');
  await modal.getByText('Read or edit the brief, about 4,900 tokens').click();
  const brief = modal.getByRole('textbox', { name: /^Brief for / });
  await expect(brief).toHaveValue(BRIEF);
  await brief.fill('Only the README is left.');
  for (const theme of ['light', 'dark']) {
    await setTheme(page, theme);
    expect((await new AxeBuilder({ page }).include('.handoff-modal').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
    await page.screenshot({ path: testInfo.outputPath(`brief-${theme}.png`) });
  }
  await page.setViewportSize({ width: 390, height: 844 });
  const box = (await modal.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(390);
  expect(box.y + box.height).toBeLessThanOrEqual(844);
  await page.screenshot({ path: testInfo.outputPath('brief-phone.png') });
  await modal.getByRole('checkbox', { name: 'Switch right away next time' }).check();
  await modal.getByRole('button', { name: /^Switch to / }).click();
  await expect(modal).toBeHidden();
  expect(sent[0]).toMatchObject({ handoff_goal: 'Fix the failing test', handoff_brief: 'Only the README is left.', handoff_summary: '' });
  expect(policy).toMatchObject({ handoff_summary: 'noyce' });
});

test('a brief nobody edited is left for Noyce to write when it goes out', async ({ page, openApp }) => {
  const sent = await chatWith(page, {});
  await openApp();
  const modal = await pickCodex(page);
  await modal.getByRole('button', { name: /^Switch to / }).click();
  await expect(modal).toBeHidden();
  expect(sent[0]).not.toHaveProperty('handoff_brief');
});

test('an emptied brief does not bring the original back', async ({ page, openApp }) => {
  const sent = await chatWith(page, {});
  await openApp();
  const modal = await pickCodex(page);
  await modal.getByText(/^Read or edit the brief/).click();
  await modal.getByRole('textbox', { name: /^Brief for / }).fill('');
  await modal.getByRole('button', { name: /^Switch to / }).click();
  await expect(modal).toBeHidden();
  expect(sent[0].handoff_brief).toBe('The person chose to send no brief of the chat so far.');
});

test('a desktop from before the brief still gets the next step', async ({ page, openApp }) => {
  const sent = await chatWith(page, { brief: undefined, approx_tokens: undefined, shortened_messages: undefined, ai_in_chat: undefined });
  await openApp();
  const modal = await pickCodex(page);
  await modal.getByRole('textbox', { name: /do next/ }).fill('Fix the failing test');
  await modal.getByRole('button', { name: /^Switch to / }).click();
  await expect(modal).toBeHidden();
  expect(sent[0].handoff_summary).toBe('Next: Fix the failing test');
});

test('a summary is written on request, can be asked for again after a failure, and is editable', async ({ page, openApp }, testInfo) => {
  const sent = await chatWith(page, {});
  const asked: boolean[] = [];
  let release!: () => void;
  const waiting = new Promise<void>((resolve) => { release = resolve; });
  await page.route('**/handoff/summarize', async (route) => {
    asked.push(route.request().postDataJSON().in_chat);
    await waiting;
    const failed = asked.length === 1;
    return route.fulfill({ json: { ok: true, summary: failed ? '' : 'Redis was tried and dropped.', fallback: failed, agent_name: 'Claude Code', note: failed ? 'No summary from Claude Code (it did not answer). The brief goes without one.' : null } });
  });
  await openApp();
  const modal = await pickCodex(page);
  await modal.getByRole('button', { name: 'Add a summary' }).click();
  await expect(modal.getByRole('progressbar', { name: 'Claude Code is writing a summary' })).toBeVisible();
  await expect(modal.getByText(/^up to \d+ s$/)).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath('writing.png') });
  release();
  await expect(modal.getByRole('status')).toContainText('The brief goes without one.');
  await modal.getByRole('button', { name: /^Ask in this chat/ }).click();
  const summary = modal.getByRole('textbox', { name: /^Summary by Claude Code/ });
  await expect(summary).toHaveValue('Redis was tried and dropped.');
  expect(asked).toEqual([false, true]);
  await summary.fill('Redis was dropped: too slow.');
  await modal.getByRole('button', { name: /^Switch to / }).click();
  await expect.poll(() => sent[0]?.handoff_summary).toBe('Redis was dropped: too slow.');
});

for (const action of ['Stop', 'Cancel'] as const) {
  test(`an automatic summary starts once and its late answer is ignored after ${action}`, async ({ page, openApp }) => {
    await chatWith(page, { mode: 'ai' });
    let release!: () => void;
    const waiting = new Promise<void>((resolve) => { release = resolve; });
    let summaries = 0;
    await page.route('**/handoff/summarize', async (route) => {
      summaries++;
      await waiting;
      await route.fulfill({ json: { ok: true, summary: 'Late answer', fallback: false, agent_name: 'Claude Code' } });
    });
    await openApp();
    const modal = await pickCodex(page);
    await expect(modal.getByRole('progressbar')).toBeVisible();
    await expect.poll(() => summaries).toBe(1);
    await modal.getByRole('button', { name: action, exact: true }).click();
    const answered = page.waitForResponse('**/handoff/summarize');
    release();
    await answered;
    if (action === 'Stop') {
      await expect(modal.getByRole('button', { name: 'Add a summary' })).toBeVisible();
      await expect(modal.getByText('Late answer')).toHaveCount(0);
    } else await expect(modal).toBeHidden();
    expect(summaries).toBe(1);
  });
}

test('a quota warning opens the brief without spending the outgoing agent\'s quota', async ({ page, openApp }) => {
  await chatWith(page, { mode: 'ai' });
  let summaries = 0;
  await page.route('**/api/v1/providers/overview', (route) => route.fulfill({ json: [
    { provider: 'claude-code', display_name: 'Claude Code', headline_window: 0, windows: [
      { remaining_pct: 12, basis: 'exact', stale: false, pace: { runs_out_at: new Date(Date.now() + 600_000).toISOString() } },
    ] },
    { provider: 'codex', display_name: 'Codex', headline_window: 0, windows: [{ remaining_pct: 60, basis: 'exact' }] },
  ] }));
  await page.route('**/api/v1/command', (route) => route.request().postDataJSON().type === 'switch_target'
    ? route.fulfill({ json: { type: 'switch_target', agent: 'codex', models: { codex: 'gpt-5.4' } } })
    : route.fallback());
  await page.route('**/handoff/summarize', (route) => { summaries++; return route.fulfill({ json: { summary: 'Unexpected' } }); });
  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('button', { name: 'Switch to Codex' }).click();
  const modal = page.getByRole('dialog', { name: 'Hand this chat to Codex' });
  await expect(modal.getByRole('button', { name: 'Add a summary' })).toBeVisible();
  expect(summaries).toBe(0);
});

for (const [provider, name, outgoing] of [
  ['codex', 'Codex', 'claude-code'],
  ['claude-code', 'Claude Code', 'codex'],
  ['antigravity', 'Antigravity', 'codex'],
]) {
  test(`quota switch uses the ${name} default without catalog models`, async ({ page, openApp }) => {
    await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
      const response = await route.fetch();
      const body = await response.json();
      for (const session of body.sessions ?? []) Object.assign(session, { managed: true, agent: outgoing });
      await route.fulfill({ response, json: body });
    });
    await page.route('**/api/v1/providers/overview', (route) => route.fulfill({ json: [
      { provider: outgoing, headline_window: 0, windows: [
        { remaining_pct: 12, basis: 'exact', stale: false, pace: { runs_out_at: new Date(Date.now() + 600_000).toISOString() } },
      ] },
      { provider, display_name: name, headline_window: 0, windows: [{ remaining_pct: 60, basis: 'exact' }] },
    ] }));
    await page.route('**/api/v1/model-catalog', (route) => route.fulfill({ json: { providers: [] } }));
    await page.route('**/api/v1/command', (route) => route.request().postDataJSON().type === 'switch_target'
      ? route.fulfill({ json: { type: 'switch_target', agent: provider, models: {} } })
      : route.fallback());
    await page.route('**/handoff/prepare', (route) => route.fulfill({ json: { needs_question: false } }));
    await page.route('**/switch', (route) => route.fulfill({ json: { ok: true } }));

    await openApp();
    await page.locator('.chat-row').first().click();
    const switchRequest = page.waitForRequest('**/switch');
    await page.getByRole('button', { name: `Switch to ${name}` }).click();
    expect((await switchRequest).postDataJSON()).toMatchObject({ agent: provider, target_model: '@default' });
  });
}
