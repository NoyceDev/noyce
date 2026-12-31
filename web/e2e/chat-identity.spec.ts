// One chat, one identity (#710, #689, #703), against the real daemon. Only the agent is stood in
// for: the launch, the hosted-session list (before and after the agent writes its own transcript,
// in the shape `/api/v1/sessions/hosted` sends), the switch reply and the model catalog. The
// agent's transcript is a seeded fixture read from the real daemon.
import { expect, test } from './fixtures';
import path from 'node:path';
import type { Page, Route } from '@playwright/test';
import type { Daemon } from './daemon';

type Frame = { chatNode: number; sk: boolean; msgs: number; bubbles: number; pr: string };

/** Records every distinct state of the chat view: which mounted node it is, skeletons, messages. */
async function record(page: Page) {
  await page.addInitScript(() => {
    const w = window as unknown as { __frames: unknown[]; __ids: WeakMap<Element, number>; __next: number };
    w.__frames = [];
    w.__ids = new WeakMap();
    w.__next = 0;
    let last = '';
    const snap = () => {
      const chat = document.querySelector('section[data-pane="chat"]');
      if (chat && !w.__ids.has(chat)) w.__ids.set(chat, ++w.__next);
      const f = {
        chatNode: chat ? w.__ids.get(chat)! : 0,
        sk: Boolean(document.querySelector('.sk-chat')),
        msgs: document.querySelectorAll('section[data-pane="chat"] [data-event-id]').length,
        bubbles: document.querySelectorAll('section[data-pane="chat"] .bubble-wrap').length,
        pr: (document.querySelector('.pr-ov-row .pr-ov-status')?.textContent || '').trim(),
      };
      const key = JSON.stringify(f);
      if (key !== last) { last = key; w.__frames.push(f); }
    };
    const start = () => { new MutationObserver(snap).observe(document.documentElement, { subtree: true, childList: true, characterData: true, attributes: true }); snap(); };
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start); else start();
  });
}
const frames = (page: Page) => page.evaluate(() => (window as unknown as { __frames: Frame[] }).__frames);

async function seededChat(daemon: Daemon, match: RegExp) {
  let chat: { id: string; repo_path?: string } | undefined;
  await expect.poll(async () => {
    const r = await fetch(`${daemon.base}/api/v1/sessions?page=1&limit=200`, { headers: { Authorization: `Bearer ${daemon.token}` } });
    const body = await r.json() as { sessions?: { id: string; agent?: string; repo_path?: string; parent_session_id?: string | null }[] };
    chat = (body.sessions || []).find((s) => !s.parent_session_id && match.test(s.agent ?? ''));
    return Boolean(chat);
  }, { timeout: 60_000 }).toBe(true);
  return chat!;
}

/** Rewrites the daemon's own chat list (`/api/v1/sessions`) as `edit` says. */
async function editList(page: Page, edit: (row: Record<string, unknown>) => void) {
  await page.route(/\/api\/v1\/sessions\?/, async (route: Route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const row of body.sessions || []) edit(row);
    await route.fulfill({ response, json: body });
  });
}

const catalog = (agent: string) => ({ providers: [{ agent, models: [{ model: 'model-a', display_name: 'Model A' }, { model: 'model-b', display_name: 'Model B' }] }] });

for (const agent of ['codex', 'claude-code'] as const) {
  test(`a new ${agent} chat mounts once from launch on, keeps its first message and does not remount on a model change (#710)`, async ({ page, openApp, daemon }) => {
    test.setTimeout(120_000);
    const HOST = `host-710-${agent}`;
    const native = await seededChat(daemon, agent === 'codex' ? /codex/ : /claude/);
    let launchedAt = 0;
    // The agent writes its transcript three seconds in; from then the daemon lists the chat
    // under its own session id, bound to the host it started in.
    const flipped = () => launchedAt > 0 && Date.now() - launchedAt > 3000;
    await page.route('**/api/v1/sessions/launch', (route) => { launchedAt = Date.now(); return route.fulfill({ json: { session_id: HOST } }); });
    await page.route('**/api/v1/sessions/hosted', (route) => route.fulfill({ json: { sessions: launchedAt ? [{
      session_id: HOST, conversation_id: HOST, alias_ids: flipped() ? [HOST, native.id] : [HOST], agent, repo_path: native.repo_path || '/work/console-demo',
      started_at: new Date(launchedAt).toISOString(), title: 'console-demo', ...(flipped() && { native_id: native.id }),
    }] : [] } }));
    await page.route(/\/api\/v1\/sessions\?/, async (route) => {
      const response = await route.fetch();
      const body = await response.json();
      // Before the agent writes, its session is not listed yet.
      body.sessions = (body.sessions || []).filter((row: { id: string }) => row.id !== native.id || flipped());
      await route.fulfill({ response, json: body });
    });
    await page.route(new RegExp(`/api/v1/sessions/${HOST}/(prompt|chat)`), (route) => route.fulfill({ json: route.request().url().endsWith('/prompt') ? { ok: true, status: 'sent' } : [] }));
    await page.route(/\/api\/v1\/model-catalog$/, (route) => route.fulfill({ json: catalog(agent) }));
    await page.route(/\/handoff\/prepare$/, (route) => route.fulfill({ json: { needs_question: false } }));
    let switched = '';
    await page.route(/\/api\/v1\/sessions\/[^/]+\/switch$/, (route) => {
      switched = decodeURIComponent(new URL(route.request().url()).pathname.split('/').at(-2)!);
      // What switch_session_handler answers: the id it was called with.
      return route.fulfill({ json: { ok: true, source_session_id: switched, session_id: switched, agent, model: 'model-b', after_turn: false } });
    });

    await record(page);
    await openApp('#/');
    // The new chat starts in the seeded project once the project list has loaded.
    await expect(page.getByRole('main').getByRole('button', { name: 'Folder: sample-project on This computer', exact: true })).toBeVisible();
    await page.getByPlaceholder(/Ask/i).fill('hi');
    await page.getByRole('button', { name: 'Send', exact: true }).click();
    const trust = page.getByRole('dialog', { name: /^How should agents work in / });
    if (await trust.waitFor({ state: 'visible', timeout: 4_000 }).then(() => true, () => false)) await trust.getByRole('button', { name: 'Start chat' }).click();
    // The message just sent (the seeded Codex transcript has none of its own).
    await expect(page.locator('section[data-pane="chat"] :is([data-event-id], .bubble-wrap)').first()).toBeVisible({ timeout: 30_000 });
    await page.waitForTimeout(3000);
    const launch = await frames(page);
    const shown = launch.findIndex((f) => f.chatNode > 0 && (f.msgs > 0 || f.bubbles > 0) && !f.sk);
    const after = launch.slice(shown + 1);
    expect(after.some((f) => f.sk), 'the transcript skeleton came back after the chat was shown').toBe(false);
    expect(new Set(launch.filter((f) => f.chatNode > 0).map((f) => f.chatNode)).size, 'the chat view mounted again').toBe(1);
    expect(after.every((f) => f.bubbles > 0), 'the message just sent disappeared').toBe(true);

    const before = launch.length;
    await page.locator('section[data-pane="chat"] .model-btn').first().click();
    await page.getByRole('menu', { name: 'Agent' }).getByRole('menuitemradio', { name: /Model B/ }).click();
    await expect.poll(() => switched).not.toBe('');
    await page.waitForTimeout(3000);
    const changed = (await frames(page)).slice(before);
    expect(page.url(), 'the model change opened another route').toContain(`#/chat/${HOST}`);
    expect(changed.some((f) => f.chatNode !== launch.at(-1)!.chatNode || f.sk || f.pr === 'Checking...'), 'the model change remounted or reloaded the chat').toBe(false);
  });
}

// The daemon's switch reply and the model its list reports afterwards are stood in for (no agent
// runs here): this checks the console's side, that the chip follows at once without a send or a reload.
test('a model picked while the chat is idle shows at once from the stood-in switch, with no message sent and no reload (#703)', async ({ page, openApp, daemon }) => {
  const chat = await seededChat(daemon, /claude/);
  let picked: string | null = null;
  let sent = false;
  // What the daemon's list says once the switch is recorded: the picked model (core shown_model).
  await editList(page, (row) => { if (row.id === chat.id) Object.assign(row, { managed: true, hosted_id: 'host-703', ...(picked && { model: picked }) }); });
  await page.route(/\/api\/v1\/model-catalog$/, (route) => route.fulfill({ json: catalog('claude-code') }));
  await page.route(/\/handoff\/prepare$/, (route) => route.fulfill({ json: { needs_question: false } }));
  await page.route(/\/api\/v1\/sessions\/[^/]+\/switch$/, (route) => {
    picked = 'model-b';
    return route.fulfill({ json: { ok: true, session_id: chat.id, agent: 'claude-code', model: picked, after_turn: false } });
  });
  await page.route(/\/prompt$/, (route) => { sent = true; return route.continue(); });
  await openApp(`#/chat/${encodeURIComponent(chat.id)}`);
  const loads = await page.evaluate(() => performance.getEntriesByType('navigation').length);
  const chip = page.locator('section[data-pane="chat"] .model-btn').first();
  await expect(chip).not.toContainText('Model B');
  await chip.click();
  await page.getByRole('menu', { name: 'Agent' }).getByRole('menuitemradio', { name: /Model B/ }).click();
  await expect(chip).toContainText('Model B');
  expect(sent).toBe(false);
  expect(await page.evaluate(() => performance.getEntriesByType('navigation').length)).toBe(loads);
  // Picking the previous model again is a real switch, not a no-op against a stale model.
  let again = false;
  await page.route(/\/api\/v1\/sessions\/[^/]+\/switch$/, (route) => { again = true; picked = 'model-a'; return route.fulfill({ json: { ok: true, session_id: chat.id, agent: 'claude-code', model: picked, after_turn: false } }); });
  await chip.click();
  await page.getByRole('menu', { name: 'Agent' }).getByRole('menuitemradio', { name: /Model A/ }).click();
  await expect.poll(() => again).toBe(true);
  await expect(chip).toContainText('Model A');
});

for (const width of [1440, 390]) {
  test(`a draft survives its chat's ids changing, leaving it and a reload, at ${width} px (#689)`, async ({ page, openApp, daemon }) => {
    await page.setViewportSize({ width, height: 860 });
    const chat = await seededChat(daemon, /codex/);
    let step = 0;
    // 0: the daemon has not linked the agent's session to its host yet (the row is its own
    // conversation); 1: linked, host live; 2: the host is gone (exit, hibernation or a failed read).
    await editList(page, (row) => { if (row.id === chat.id) Object.assign(row, { managed: true, ...(step > 0 && { conversation_id: 'launch-689', alias_ids: ['launch-689'] }) }); });
    await page.route(/\/api\/v1\/sessions\/hosted/, (route) => route.fulfill({ json: { sessions: step === 1 ? [{ session_id: 'launch-689', conversation_id: 'launch-689', alias_ids: ['launch-689', chat.id], agent: 'codex', repo_path: chat.repo_path || '/work/console-demo', started_at: '2026-11-06T10:00:00Z', native_id: chat.id }] : [] } }));
    await openApp(`#/chat/${encodeURIComponent(chat.id)}`);
    const box = page.getByRole('textbox', { name: 'Message' });
    await expect(box).toBeVisible();
    await box.fill('my half-written reply');
    // The chat's key moves while the box is open.
    step = 1;
    await page.waitForResponse(/\/api\/v1\/sessions\/hosted/, { timeout: 30_000 });
    await box.press('End');
    await box.pressSequentially(', more');
    step = 2;
    await page.evaluate(() => { location.hash = '#/'; });
    await page.waitForResponse(/\/api\/v1\/sessions\/hosted/, { timeout: 30_000 });
    await page.evaluate((id) => { location.hash = `#/chat/${encodeURIComponent(id)}`; }, chat.id);
    await expect(page.getByRole('textbox', { name: 'Message' })).toHaveValue('my half-written reply, more');
    await page.reload();
    await expect(page.getByRole('textbox', { name: 'Message' })).toHaveValue('my half-written reply, more');
  });
}

for (const [how, first, then] of [['gets another id', false, true], ['goes by its older id again', true, false]] as const) {
  test(`a draft is there again when its chat ${how} while it is closed`, async ({ page, openApp, daemon }) => {
    const chat = await seededChat(daemon, /codex/);
    let linked: boolean = first;
    await editList(page, (row) => { if (row.id === chat.id) Object.assign(row, { managed: true, alias_ids: ['launch-689'], ...(linked && { conversation_id: 'launch-689' }) }); });
    await openApp(`#/chat/${encodeURIComponent(chat.id)}`);
    const box = page.locator('section[data-pane="chat"]').getByRole('textbox', { name: 'Message' });
    await box.fill('my half-written reply');
    await page.evaluate(() => { location.hash = '#/'; });
    await expect(box).toHaveCount(0);
    linked = then;
    // The list is read anew when the app starts; the draft was kept before that.
    await Promise.all([page.waitForResponse(/\/api\/v1\/sessions\?/), page.reload()]);
    await expect(page.locator('.app')).toBeVisible();
    await page.evaluate((id) => { location.hash = `#/chat/${encodeURIComponent(id)}`; }, chat.id);
    await expect(box).toHaveValue('my half-written reply');
    // Sent or emptied, it does not come back under the other id.
    await box.fill('');
    linked = first;
    await page.reload();
    await expect(box).toBeVisible();
    await expect(box).toHaveValue('');
  });
}

test('a refused model change floats over the chat without moving it and clears when the turn ends (#710)', async ({ page, openApp, daemon }) => {
  const chat = await seededChat(daemon, /claude/);
  let working = true;
  await editList(page, (row) => { if (row.id === chat.id) Object.assign(row, { managed: true, hosted_id: 'host-409', status: working ? 'working' : 'idle' }); });
  await page.route(/\/api\/v1\/model-catalog$/, (route) => route.fulfill({ json: catalog('claude-code') }));
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  let handoffPreparations = 0;
  await page.route(/\/handoff\/prepare$/, (route) => {
    handoffPreparations++;
    return route.fulfill({ json: { needs_question: false } });
  });
  // What handoff_error_response sends for HandoffError::Busy.
  await page.route(/\/api\/v1\/sessions\/[^/]+\/switch$/, (route) => route.fulfill({ status: 409, json: { message: 'Wait for the current response or approval to finish before sending or changing models.', code: 'busy' } }));
  await openApp(`#/chat/${encodeURIComponent(chat.id)}`);
  const scroll = page.locator('section[data-pane="chat"] .chat-scroll');
  await expect(page.locator('section[data-pane="chat"] [data-event-id]').first()).toBeVisible({ timeout: 30_000 });
  await page.waitForTimeout(1000);
  const before = await scroll.evaluate((el) => el.getBoundingClientRect().height);
  await page.locator('section[data-pane="chat"] .model-btn').first().click();
  await page.getByRole('menu', { name: 'Agent' }).getByRole('menuitemradio', { name: /Model B/ }).click();
  const notice = page.locator('section[data-pane="chat"] [role="alert"]').filter({ hasText: 'Wait for the current response' });
  await expect(notice).toBeVisible();
  expect(handoffPreparations).toBe(0);
  expect(await scroll.evaluate((el) => el.getBoundingClientRect().height)).toBe(before);
  working = false;
  await expect(notice).toBeHidden({ timeout: 20_000 });
});

test('a problem that is not a busy refusal stays when the turn ends (#719)', async ({ page, openApp, daemon }) => {
  const chat = await seededChat(daemon, /claude/);
  let working = true;
  await editList(page, (row) => { if (row.id === chat.id) Object.assign(row, { managed: true, hosted_id: 'host-502', status: working ? 'working' : 'idle' }); });
  await page.route(/\/api\/v1\/model-catalog$/, (route) => route.fulfill({ json: catalog('claude-code') }));
  await page.route(/\/handoff\/prepare$/, (route) => route.fulfill({ json: { needs_question: false } }));
  await page.route(/\/api\/v1\/sessions\/[^/]+\/switch$/, (route) => route.fulfill({ status: 502, json: { message: 'Claude Code did not start with Model B. Check that it is signed in, then try again.' } }));
  await openApp(`#/chat/${encodeURIComponent(chat.id)}`);
  await expect(page.locator('section[data-pane="chat"] [data-event-id]').first()).toBeVisible({ timeout: 30_000 });
  await page.locator('section[data-pane="chat"] .model-btn').first().click();
  await page.getByRole('menu', { name: 'Agent' }).getByRole('menuitemradio', { name: /Model B/ }).click();
  const notice = page.locator('section[data-pane="chat"] [role="alert"]').filter({ hasText: 'did not start with Model B' });
  await expect(notice).toBeVisible();
  const runningNote = page.getByText('Resume and other actions appear when the agent is idle.');
  await expect(runningNote).toBeVisible();
  working = false;
  // The turn ends (the Overview offers its idle actions); the problem stays until dismissed.
  await expect(runningNote).toHaveCount(0, { timeout: 20_000 });
  await page.waitForTimeout(1000);
  await expect(notice).toBeVisible();
});

test('a problem shown over an idle chat can be dismissed and goes once the person types', async ({ page, openApp, daemon }) => {
  const chat = await seededChat(daemon, /claude/);
  await editList(page, (row) => { if (row.id === chat.id) Object.assign(row, { managed: true, hosted_id: 'host-idle', status: 'idle' }); });
  await page.route(/\/api\/v1\/model-catalog$/, (route) => route.fulfill({ json: catalog('claude-code') }));
  await page.route(/\/handoff\/prepare$/, (route) => route.fulfill({ json: { needs_question: false } }));
  await page.route(/\/api\/v1\/sessions\/[^/]+\/switch$/, (route) => route.fulfill({ status: 502, json: { message: 'Claude Code did not start with Model B. Check that it is signed in, then try again.' } }));
  await openApp(`#/chat/${encodeURIComponent(chat.id)}`);
  await expect(page.locator('section[data-pane="chat"] [data-event-id]').first()).toBeVisible({ timeout: 30_000 });
  const notice = page.locator('section[data-pane="chat"] [role="alert"]').filter({ hasText: 'did not start with Model B' });
  const refuse = async () => {
    await page.locator('section[data-pane="chat"] .model-btn').first().click();
    await page.getByRole('menu', { name: 'Agent' }).getByRole('menuitemradio', { name: /Model B/ }).click();
    await expect(notice).toBeVisible();
  };
  await refuse();
  // Nothing ends a turn here, so the problem stays until the person moves on.
  await page.waitForTimeout(6000);
  await expect(notice).toBeVisible();
  await notice.getByRole('button', { name: 'Dismiss' }).click();
  await expect(notice).toHaveCount(0);
  await refuse();
  await page.getByRole('textbox', { name: 'Message' }).pressSequentially('n');
  await expect(notice).toHaveCount(0);
});
