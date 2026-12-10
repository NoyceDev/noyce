import path from 'node:path';
import type { Page } from '@playwright/test';
import { test, expect } from './fixtures';

// Quote and Ask in side chat: the toolbar over text selected in a chat's history. The fixture
// chats run outside Noyce (watch only), so Quote is not offered and says why; Ask in side chat
// still starts a real chat beside it. These tests answer the side chat requests and the launch
// themselves, so the flow can be checked without starting an agent.

const appJs = process.env.NOYCE_APP_UI_JS ?? path.resolve(__dirname, '../../crates/daemon/src/app-ui.js');

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: appJs, contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

type Answer = Record<string, unknown> | ((body: Record<string, unknown>) => Record<string, unknown>);

/** Answers the side chat commands and the launch; every other request reaches the daemon. */
async function answerSideChat(page: Page, answers: { plan: Answer; link?: Answer; launch?: Record<string, unknown> }) {
  const seen: Record<string, unknown>[] = [];
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    const type = String(body?.type ?? '');
    if (!type.startsWith('side_chat')) return route.continue();
    seen.push(body);
    const pick = (a: Answer | undefined, fallback: Record<string, unknown>) => (typeof a === 'function' ? a(body) : a ?? fallback);
    if (type === 'side_chat_plan') return route.fulfill({ json: pick(answers.plan, {}) });
    if (type === 'side_chat_link') return route.fulfill({ json: pick(answers.link, { type: 'side_chat_linked', session_id: body.session_id, title: 'Side chat: Fixture', main_id: body.main_id }) });
    return route.fulfill({ json: { type: 'side_chat_info', session_id: body.session_id, main_id: null } });
  });
  await page.route('**/api/v1/sessions/launch', async (route) => {
    seen.push({ type: 'launch', ...(route.request().postDataJSON() as Record<string, unknown>) });
    await route.fulfill({ json: answers.launch ?? { session_id: 'claude-code-side-1' } });
  });
  return seen;
}

/** Opens the first chat and selects the text of its first agent reply. */
async function selectReply(page: Page) {
  await page.locator('.chat-row').first().click();
  const reply = page.locator('.chat-scroll .reply .md').first();
  await expect(reply).toBeVisible();
  await reply.scrollIntoViewIfNeeded();
  const box = await reply.boundingBox();
  if (!box) throw new Error('no reply box');
  // A real drag across the reply, so the toolbar appears on release as it does for a person.
  await page.mouse.move(box.x + 2, box.y + 4);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width - 2, box.y + box.height - 4, { steps: 8 });
  await page.mouse.up();
  return reply;
}

test('selecting chat history shows the toolbar above it; Escape and clicking away hide it', async ({ page, openApp }) => {
  await answerSideChat(page, { plan: { type: 'error', message: 'unused' } });
  await openApp();
  const reply = await selectReply(page);
  const bar = page.getByRole('toolbar', { name: 'Selected text' });
  await expect(bar).toBeVisible();
  const side = bar.getByRole('button', { name: 'Ask in side chat' });
  await expect(side).toHaveAttribute('aria-keyshortcuts', /(Control|Meta)\+Shift\+L/);
  // Watch-only chat: no message box, so Quote is not offered.
  await expect(bar.getByRole('button', { name: 'Quote' })).toHaveCount(0);
  const [barBox, replyBox] = [await bar.boundingBox(), await reply.boundingBox()];
  expect(barBox!.y + barBox!.height).toBeLessThanOrEqual(replyBox!.y + 2);
  const view = page.viewportSize()!;
  expect(barBox!.x).toBeGreaterThanOrEqual(0);
  expect(barBox!.x + barBox!.width).toBeLessThanOrEqual(view.width);
  await page.keyboard.press('Escape');
  await expect(bar).toBeHidden();
  await selectReply(page);
  await expect(bar).toBeVisible();
  await page.locator('.chat-composer, .watch-bar').first().click();
  await expect(bar).toBeHidden();
});

test('Ctrl+L explains why a watch-only chat cannot take a quote', async ({ page, openApp }) => {
  await answerSideChat(page, { plan: { type: 'error', message: 'unused' } });
  await openApp();
  await selectReply(page);
  await page.keyboard.press(process.platform === 'darwin' ? 'Meta+L' : 'Control+L');
  await expect(page.getByText(/so (only that app can send it messages|Noyce cannot send it messages yet)/).first()).toBeVisible();
});

test('Ask in side chat starts a chat with the same agent and folder, then puts the quote in its box', async ({ page, openApp }) => {
  const seen = await answerSideChat(page, {
    plan: (body) => ({ type: 'side_chat_plan', session_id: body.session_id, agent: 'claude-code', folder: '/work/console-demo', model: 'claude-haiku-4-5', effort: null, profile_id: null, context: 'brief' }),
  });
  await openApp();
  await selectReply(page);
  await page.getByRole('toolbar', { name: 'Selected text' }).getByRole('button', { name: 'Ask in side chat' }).click();
  const pane = page.locator('[data-pane="chat:claude-code-side-1"]');
  await expect(pane).toBeVisible();
  await expect(pane.getByText('Side chat: Fixture').first()).toBeVisible();
  const box = pane.locator('.chat-composer textarea');
  await expect(box).toBeFocused();
  await expect(box).toHaveValue(/^> .+\n\n$/s);
  // The side chat's banner then asks which chat it belongs to (side_chat_info).
  expect(seen.map((s) => s.type).filter((t) => t !== 'side_chat_info')).toEqual(['side_chat_plan', 'launch', 'side_chat_link']);
  expect(seen[1]).toMatchObject({ agent: 'claude-code', repo_path: '/work/console-demo', model: 'claude-haiku-4-5', worktree: false });
  expect(seen[2]).toMatchObject({ session_id: 'claude-code-side-1', main_id: seen[0].session_id });
});

test('a side chat that cannot start says why, and Try again retries', async ({ page, openApp }) => {
  let plans = 0;
  await answerSideChat(page, {
    plan: (body) => (++plans === 1
      ? { type: 'error', message: "The main chat's folder /gone is not on this computer any more, so a side chat cannot start there. Restore the folder, or start a new chat in another one." }
      : { type: 'side_chat_plan', session_id: body.session_id, agent: 'codex', folder: '/work/console-demo', model: null, effort: null, profile_id: null }),
    launch: { session_id: 'codex-side-2' },
  });
  await openApp();
  await selectReply(page);
  await page.keyboard.press(process.platform === 'darwin' ? 'Meta+Shift+L' : 'Control+Shift+L');
  const alert = page.locator('.side-chat-status').getByRole('alert');
  await expect(alert).toContainText('is not on this computer any more');
  await expect(page.locator('.side-chat-quote')).not.toBeEmpty();
  await alert.getByRole('button', { name: 'Try again' }).click();
  await expect(page.locator('[data-pane="chat:codex-side-2"]')).toBeVisible();
});

test("a side chat's first message shows the person's words, with the brief folded into a chip", async ({ page, openApp }) => {
  // The block the desktop puts in front of a side chat's first message (crates/daemon/src/side_chat.rs),
  // as any agent's transcript gives it back after a reload.
  const block = '<noyce_side_chat main="Fix &quot;cart&quot; totals">\nThis is a side chat in Noyce about another chat.\n\nRules for this side chat:\n- Answer questions and explain.\n\n<main-chat-brief>\n## Handoff brief\n\n**Goal:** make the cart total test pass\n</main-chat-brief>\n\nThe person\'s first message in this side chat follows this block.\n</noyce_side_chat>\n\n';
  await page.route('**/api/v1/sessions/*/chat?*', async (route) => {
    const events = (await (await route.fetch()).json()) as { event_id: string; role: string; content: string; created_at: string }[];
    const first = events.find((e) => e.role === 'user');
    if (first) {
      first.content = `${block}> picked line\n\nWhy does this test fail?`;
      // A second question, so the rail of your messages shows.
      const last = events[events.length - 1];
      events.push({ ...first, event_id: `${first.event_id}-again`, content: 'And the other test?', created_at: new Date(Date.parse(last.created_at) + 1000).toISOString() });
    }
    await route.fulfill({ json: events });
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  const bubble = page.locator('.chat-scroll .bubble-wrap').first();
  await expect(bubble.locator('.bubble')).toHaveText('> picked line\n\nWhy does this test fail?');
  await expect(bubble).not.toContainText('Rules for this side chat');
  const chip = bubble.getByRole('button', { name: /Context from main chat/ });
  await expect(chip).toContainText('Fix "cart" totals');
  await expect(chip).toHaveAttribute('aria-expanded', 'false');
  await expect(page.locator('.ask-rail .ask-tick').first()).toHaveAttribute('aria-label', /^Go to: > picked line/);
  await chip.click();
  await expect(chip).toHaveAttribute('aria-expanded', 'true');
  const brief = bubble.getByRole('region', { name: 'Brief of Fix "cart" totals' });
  await expect(brief.locator('.md strong')).toHaveText('Goal:');
  await expect(brief).toContainText('make the cart total test pass');
  await expect(brief).not.toContainText('Rules for this side chat');
  await chip.click();
  await expect(brief).toBeHidden();
});

test('/btw sends the question to a side chat while the main agent is working', async ({ page, openApp }) => {
  const calls: { url: string; body: { text: string } }[] = [];
  await answerSideChat(page, {
    plan: (body) => ({ type: 'side_chat_plan', session_id: body.session_id, agent: 'claude-code', folder: '/work/console-demo' }),
  });
  await page.route('**/api/v1/sessions?*', async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    data.sessions = data.sessions.map((session: object) => ({ ...session, managed: true, live: { state: 'working' } }));
    await route.fulfill({ response, json: data });
  });
  await page.route('**/api/v1/sessions/*/prompt', async (route) => {
    const url = route.request().url();
    calls.push({ url, body: route.request().postDataJSON() });
    await route.fulfill({ json: { status: url.includes('claude-code-side-1') ? 'sent' : 'queued' } });
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  const composer = page.locator('[data-pane="chat"] .chat-composer textarea');
  await composer.fill('/btw How long will this take?');
  await composer.press('Enter');
  await expect.poll(() => calls.map(({ url, body }) => [url.split('/').at(-2), body.text])).toEqual([
    ['claude-code-side-1', 'How long will this take?'],
  ]);
});
