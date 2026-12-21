import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { test, expect, setTheme } from './fixtures';

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

test('Settings > General persists Handoff summary mode defaulting to Ask each time', async ({ page, openApp }) => {
  await openApp('#/');
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByText('Handoff summary', { exact: true })).toBeVisible();

  const group = dialog.getByRole('radiogroup', { name: 'Handoff summary' });
  await expect(group.getByRole('radio', { name: 'Ask each time' })).toHaveAttribute('aria-checked', 'true');

  await group.getByRole('radio', { name: 'Noyce summary (no tokens)' }).click();
  await expect(group.getByRole('radio', { name: 'Noyce summary (no tokens)' })).toHaveAttribute('aria-checked', 'true');

  await group.getByRole('radio', { name: 'AI summary' }).click();
  await expect(group.getByRole('radio', { name: 'AI summary' })).toHaveAttribute('aria-checked', 'true');
});

test('long-chat handoff asks each time, disables AI when limit reached, remembers choice, and sends edited summary', async ({ page, openApp }, testInfo) => {
  let savedPolicy: Record<string, unknown> | null = null;
  let switchBody: Record<string, unknown> | null = null;

  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    const sessions = (body.sessions ?? []) as Record<string, unknown>[];
    for (const s of sessions) Object.assign(s, { managed: true });
    await route.fulfill({ response, json: body });
  });

  await page.route(/\/api\/v1\/routing\/policy/, async (route) => {
    if (route.request().method() === 'POST') {
      savedPolicy = route.request().postDataJSON() as Record<string, unknown>;
      return route.fulfill({ json: { ok: true, policy: savedPolicy.policy ?? 'ask_first' } });
    }
    return route.continue();
  });

  await page.route(/\/api\/v1\/model-catalog$/, (route) =>
    route.fulfill({
      json: {
        providers: [
          { agent: 'claude-code', models: [{ model: 'claude-opus-5', display_name: 'Claude Opus 5' }] },
          { agent: 'codex', models: [{ model: 'gpt-5.4', display_name: 'GPT-5.4' }] },
        ],
      },
    }),
  );

  await page.route(/\/api\/v1\/sessions\/[^/]+\/handoff\/prepare$/, (route) =>
    route.fulfill({
      json: {
        needs_question: true,
        trimmed: true,
        mode: 'ask',
        outgoing_agent: 'claude-code',
        outgoing_agent_name: 'Claude Code',
        ai_available: false,
        ai_unavailable_reason: "Claude Code's usage limit is used up.",
        noyce_summary: 'Decisions:\n- Use advisory locks in src/locks.rs',
        recent_messages: [
          { role: 'user', content: 'Keep the lock timeout under 250ms.' },
          { role: 'assistant', content: 'All 42 tests passed.' },
        ],
      },
    }),
  );

  await page.route(/\/api\/v1\/sessions\/[^/]+\/switch$/, (route) => {
    switchBody = route.request().postDataJSON() as Record<string, unknown>;
    return route.fulfill({ json: { ok: true, agent: 'codex', model: 'gpt-5.4' } });
  });

  await openApp('#/');
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();

  // Open the composer model/agent switcher and pick Codex.
  await page.locator('.model-btn').first().click();
  await page.getByRole('menu', { name: 'Agent' }).locator('> button.menu-item[aria-checked="false"]').first().click();

  const modal = page.getByRole('dialog', { name: 'Carry over long chat' });
  await expect(modal).toBeVisible();
  const aiButton = modal.getByRole('button', { name: /AI summary/ });
  await expect(aiButton).toBeDisabled();
  await expect(aiButton).toContainText("Claude Code's usage limit is used up.");

  await modal.getByRole('checkbox', { name: 'Remember my choice' }).check();
  await modal.getByRole('button', { name: /Noyce summary \(no tokens\)/ }).click();

  const editor = modal.getByRole('textbox', { name: /^Summary for / });
  await expect(editor).toHaveValue('Decisions:\n- Use advisory locks in src/locks.rs');
  await modal.getByText('Recent messages carried over (2)', { exact: true }).click();
  await expect(modal.getByText('Keep the lock timeout under 250ms.', { exact: true })).toBeVisible();
  await expect(modal.getByText('All 42 tests passed.', { exact: true })).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await setTheme(page, 'dark');
  expect((await new AxeBuilder({ page }).include('.handoff-modal').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
  await page.screenshot({ path: testInfo.outputPath('preview-phone.png') });
  await editor.fill('Decisions:\n- Use advisory locks in src/locks.rs\n- Keep timeout under 250ms');

  await modal.getByRole('button', { name: /^Switch to / }).click();
  await expect(modal).toBeHidden();

  await expect.poll(() => savedPolicy?.handoff_summary).toBe('noyce');
  await expect.poll(() => switchBody?.handoff_summary).toBe(
    'Decisions:\n- Use advisory locks in src/locks.rs\n- Keep timeout under 250ms',
  );
});

test('AI summary failure falls back to Noyce summary without blocking the switch', async ({ page, openApp }) => {
  let switchBody: Record<string, unknown> | null = null;
  let releasePrepare!: () => void;
  const preparing = new Promise<void>((resolve) => { releasePrepare = resolve; });
  let releaseSummary!: () => void;
  const generating = new Promise<void>((resolve) => { releaseSummary = resolve; });
  let summaries = 0;

  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    const sessions = (body.sessions ?? []) as Record<string, unknown>[];
    for (const s of sessions) Object.assign(s, { managed: true });
    await route.fulfill({ response, json: body });
  });

  await page.route(/\/api\/v1\/model-catalog$/, (route) =>
    route.fulfill({
      json: {
        providers: [
          { agent: 'claude-code', models: [{ model: 'claude-opus-5', display_name: 'Claude Opus 5' }] },
          { agent: 'codex', models: [{ model: 'gpt-5.4', display_name: 'GPT-5.4' }] },
        ],
      },
    }),
  );

  await page.route(/\/api\/v1\/sessions\/[^/]+\/handoff\/prepare$/, async (route) => {
    await preparing;
    return route.fulfill({
      json: {
        needs_question: true,
        trimmed: true,
        mode: 'ask',
        outgoing_agent: 'claude-code',
        outgoing_agent_name: 'Claude Code',
        ai_available: true,
        ai_unavailable_reason: null,
        noyce_summary: 'Latest plan:\n- [ ] Finish tests',
      },
    });
  });

  await page.route(/\/api\/v1\/sessions\/[^/]+\/handoff\/summarize$/, async (route) => {
    summaries++;
    await generating;
    return route.fulfill({
      json: {
        ok: true,
        summary: summaries === 1 ? 'Latest plan:\n- [ ] Finish tests' : 'AI handoff after retry',
        agent: 'claude-code',
        agent_name: 'Claude Code',
        fallback: summaries === 1,
        note: summaries === 1 ? 'Could not get an AI summary from Claude Code (it did not answer within 45 seconds). Using Noyce summary instead.' : null,
      },
    });
  });

  await page.route(/\/api\/v1\/sessions\/[^/]+\/switch$/, (route) => {
    switchBody = route.request().postDataJSON() as Record<string, unknown>;
    return route.fulfill({ json: { ok: true, agent: 'codex', model: 'gpt-5.4' } });
  });

  await openApp('#/');
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();

  await page.locator('.model-btn').first().click();
  await page.getByRole('menu', { name: 'Agent' }).locator('> button.menu-item[aria-checked="false"]').first().click();

  await expect(page.getByRole('status').filter({ hasText: 'Preparing handoff' })).toBeVisible();
  releasePrepare();
  const modal = page.getByRole('dialog', { name: 'Carry over long chat' });
  await expect(modal).toBeVisible();
  const aiButton = modal.getByRole('button', { name: /AI summary/ });
  await expect(aiButton).toBeEnabled();
  await expect(aiButton).toContainText('Uses tokens');
  await aiButton.click();
  await expect(modal.getByRole('status')).toContainText('Generating summary');
  await expect(modal.getByRole('progressbar', { name: 'Generating summary' })).toBeVisible();
  releaseSummary();

  await expect(modal.getByRole('status')).toContainText('Using Noyce summary instead.');
  await expect(modal.getByRole('button', { name: 'Retry AI summary' })).toBeVisible();
  await expect(modal.getByRole('textbox', { name: /^Summary for / })).toHaveValue('Latest plan:\n- [ ] Finish tests');
  expect(summaries).toBe(1);
  await modal.getByRole('button', { name: 'Retry AI summary' }).click();
  await expect(modal.getByRole('textbox', { name: /^Summary for / })).toHaveValue('AI handoff after retry');
  expect(summaries).toBe(2);
  await modal.getByRole('button', { name: /^Switch to / }).click();
  await expect(modal).toBeHidden();
  await expect.poll(() => switchBody?.handoff_summary).toBe('AI handoff after retry');
});

for (const action of ['edit', 'cancel'] as const) {
  test(`automatic AI handoff starts once and ignores a late response after ${action}`, async ({ page, openApp }, testInfo) => {
    await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
      const response = await route.fetch();
      const body = await response.json();
      for (const session of body.sessions ?? []) session.managed = true;
      await route.fulfill({ response, json: body });
    });
    await page.route('**/api/v1/model-catalog', (route) => route.fulfill({ json: { providers: [
      { agent: 'claude-code', models: [{ model: 'claude-opus-5', display_name: 'Claude Opus 5' }] },
      { agent: 'codex', models: [{ model: 'gpt-5.4', display_name: 'GPT-5.4' }] },
    ] } }));
    await page.route('**/handoff/prepare', (route) => route.fulfill({ json: {
      needs_question: true, mode: 'ai', ai_available: true,
      outgoing_agent_name: 'Claude Code', noyce_summary: 'Existing plan',
    } }));
    let release!: () => void;
    const waiting = new Promise<void>((resolve) => { release = resolve; });
    let summaries = 0;
    await page.route('**/handoff/summarize', async (route) => {
      summaries++;
      await waiting;
      await route.fulfill({ json: { ok: true, summary: 'Late AI response', fallback: false, agent_name: 'Claude Code' } });
    });
    await openApp();
    await page.locator('.chat-row').first().click();
    await page.locator('.model-btn').first().click();
    await page.getByRole('menu', { name: 'Agent' }).locator('> button.menu-item[aria-checked="false"]').first().click();
    const modal = page.getByRole('dialog', { name: 'Carry over long chat' });
    await expect(modal.getByRole('progressbar', { name: 'Generating summary' })).toBeVisible();
    await expect.poll(() => summaries).toBe(1);
    await page.screenshot({ path: testInfo.outputPath('generating-desktop.png') });
    await page.setViewportSize({ width: 390, height: 844 });
    await setTheme(page, action === 'edit' ? 'light' : 'dark');
    await expect(modal.getByRole('progressbar')).toBeVisible();
    const bounds = (await modal.boundingBox())!;
    expect(bounds.x).toBeGreaterThanOrEqual(0);
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(390);
    expect(bounds.y + bounds.height).toBeLessThanOrEqual(844);
    expect((await new AxeBuilder({ page }).include('.handoff-modal').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
    await page.screenshot({ path: testInfo.outputPath('generating-phone.png') });
    if (action === 'edit') {
      await modal.getByRole('button', { name: 'Use Noyce summary' }).click();
      await modal.getByRole('textbox').fill('My edited handoff');
    } else {
      await modal.getByRole('button', { name: 'Cancel', exact: true }).click();
    }
    const answered = page.waitForResponse('**/handoff/summarize');
    release();
    await answered;
    if (action === 'edit') await expect(modal.getByRole('textbox')).toHaveValue('My edited handoff');
    else await expect(modal).toBeHidden();
    expect(summaries).toBe(1);
  });
}

test('quota warning opens the editable handoff without using outgoing AI quota', async ({ page, openApp }) => {
  let summaries = 0;
  let savedSummary: string | undefined;
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const session of body.sessions ?? []) Object.assign(session, { managed: true, agent: 'claude-code' });
    await route.fulfill({ response, json: body });
  });
  await page.route('**/api/v1/providers/overview', (route) => route.fulfill({ json: [
    { provider: 'claude-code', display_name: 'Claude Code', headline_window: 0, windows: [
      { remaining_pct: 12, basis: 'exact', stale: false, pace: { runs_out_at: new Date(Date.now() + 600_000).toISOString() } },
    ] },
    { provider: 'codex', display_name: 'Codex', headline_window: 0, windows: [{ remaining_pct: 60, basis: 'exact' }] },
  ] }));
  await page.route('**/api/v1/command', (route) => route.request().postDataJSON().type === 'switch_target'
    ? route.fulfill({ json: { type: 'switch_target', agent: 'codex', models: { codex: 'gpt-5.4' } } })
    : route.fallback());
  await page.route('**/handoff/prepare', (route) => route.fulfill({ json: {
    needs_question: true, mode: 'ai', ai_available: true, outgoing_agent_name: 'Claude Code', noyce_summary: 'Carry over the existing plan.',
  } }));
  await page.route('**/handoff/summarize', (route) => {
    summaries++;
    return route.fulfill({ json: { summary: 'Unexpected automatic summary' } });
  });
  await page.route('**/switch', (route) => {
    savedSummary = route.request().postDataJSON().handoff_summary;
    return route.fulfill({ json: { ok: true } });
  });

  await openApp();
  await page.locator('.chat-row').first().click();
  await page.getByRole('button', { name: 'Switch to Codex' }).click();
  const modal = page.getByRole('dialog', { name: 'Carry over long chat' });
  await expect(modal.getByRole('button', { name: /AI summary/ })).toBeEnabled();
  await modal.getByRole('button', { name: /Noyce summary/ }).click();
  const editor = modal.getByRole('textbox', { name: 'Summary for Codex' });
  await expect(editor).toHaveValue('Carry over the existing plan.');
  await editor.fill('Resume PR #661 and wait for green CI.');
  await modal.getByRole('button', { name: 'Switch to Codex' }).click();
  await expect(modal).toBeHidden();
  expect(savedSummary).toBe('Resume PR #661 and wait for green CI.');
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
