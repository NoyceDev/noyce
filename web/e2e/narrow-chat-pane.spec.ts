// A chat pane dragged very narrow in the workspace grid keeps its primary action and its text in
// the pane: the Send or Stop button stays whole and clickable inside the composer, the empty
// composer shows its placeholder on one line with no scrollbar, and neither the pane, its header
// nor the composer scrolls sideways. Real daemon, seeded transcript, demo data only.
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { startDaemon, type Daemon } from './daemon';
import { expect, test } from './fixtures';

const ID = '44444444-4444-4444-8444-444444444444';
const DIR = path.join('claude', 'projects', '-work-narrow-demo');
const cwd = '/work/narrow-demo';
const ago = (seconds: number) => new Date(Date.now() - seconds * 1000).toISOString();
const line = (row: Record<string, unknown>) => JSON.stringify({ cwd, sessionId: ID, version: '2.1.353', gitBranch: 'feature/a-rather-long-branch-name', entrypoint: 'cli', ...row });

const reply = [
  'Here is the plan for the release checklist and what still needs a decision before it ships:',
  '',
  '- Only chats that are actually running appear in the list, and finished ones move to history.',
  '- Each background agent appears once, under its parent.',
  '',
  '```sh',
  'cargo test --workspace --all-targets -- --include-ignored --test-threads=1 --nocapture 2>&1 | tee target/verylongfilename.log',
  '```',
  '',
  '| Area | Status | Owner | Notes |',
  '| --- | --- | --- | --- |',
  '| Composer toolbar | fixed | console | The send button stays visible at every width |',
  '| Message outline | fixed | console | Hidden when the pane is too narrow for it |',
  '',
  'A path with no spaces: crates/daemon/src/some/deeply/nested/module/with_a_really_long_file_name_that_never_breaks.rs',
].join('\n');

async function seed(home: string) {
  const dir = path.join(home, DIR);
  await mkdir(path.join(dir, ID, 'subagents'), { recursive: true });
  const rows: string[] = [];
  let parent: string | null = null;
  // Enough turns for the message outline to show.
  for (let i = 0; i < 6; i++) {
    const u = `u${i}`; const a = `a${i}`;
    rows.push(line({ parentUuid: parent, isSidechain: false, type: 'user', uuid: u, timestamp: ago(600 - i * 60), message: { role: 'user', content: `hello claude how are you, question number ${i + 1}` } }));
    rows.push(line({ parentUuid: u, isSidechain: false, type: 'assistant', uuid: a, requestId: `r${i}`, timestamp: ago(590 - i * 60), message: { model: 'claude-opus-5', id: `m${i}`, type: 'message', role: 'assistant', stop_reason: 'end_turn', content: [{ type: 'text', text: reply }] } }));
    parent = a;
  }
  rows.push(line({ parentUuid: parent, isSidechain: false, type: 'assistant', uuid: 'bg', requestId: 'rbg', timestamp: ago(50), message: { model: 'claude-opus-5', id: 'mbg', type: 'message', role: 'assistant', stop_reason: 'tool_use', content: [
    { type: 'tool_use', id: 'tbg', name: 'Agent', input: { description: 'Review module one', run_in_background: true, prompt: 'Review' } },
  ] } }));
  rows.push(line({ parentUuid: 'bg', isSidechain: false, type: 'user', uuid: 'ubg', timestamp: ago(49), message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: 'tbg', content: [{ type: 'text', text: 'Async agent launched successfully.' }] }] }, toolUseResult: { isAsync: true, status: 'async_launched' } }));
  rows.push(line({ parentUuid: 'ubg', isSidechain: false, type: 'system', subtype: 'turn_duration', uuid: 'sbg', timestamp: ago(48), pendingBackgroundAgentCount: 1 }));
  await writeFile(path.join(dir, `${ID}.jsonl`), rows.join('\n') + '\n');
  await writeFile(path.join(dir, ID, 'subagents', 'agent-one.jsonl'), [
    line({ parentUuid: null, isSidechain: true, agentId: 'one', type: 'user', uuid: 'one-u', timestamp: ago(40), message: { role: 'user', content: 'Review module one' } }),
    line({ parentUuid: 'one-u', isSidechain: true, agentId: 'one', type: 'assistant', uuid: 'one-a', requestId: 'one-r', timestamp: ago(5), message: { model: 'claude-haiku-5', id: 'one-m', type: 'message', role: 'assistant', stop_reason: 'tool_use', content: [{ type: 'tool_use', id: 'one-t', name: 'Bash', input: { command: 'cargo test' } }] } }),
  ].join('\n') + '\n');
}

let daemon: Daemon;
test.beforeAll(async () => { daemon = await startDaemon({ seedWith: seed }); });
test.afterAll(async () => { await daemon?.stop(); });

async function openChat(page: Page): Promise<Locator> {
  let id = '';
  await expect.poll(async () => {
    const r = await fetch(`${daemon.base}/api/v1/sessions`, { headers: { Authorization: `Bearer ${daemon.token}` } });
    const body = await r.json() as { sessions?: { id: string }[] } | { id: string }[];
    const rows = Array.isArray(body) ? body : body.sessions || [];
    id = rows.find((row) => row.id.includes(ID))?.id ?? '';
    return id;
  }, { timeout: 60_000 }).not.toBe('');
  await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const row of (Array.isArray(body) ? body : body.sessions) || []) {
      row.managed = true;
      row.title = 'hello claude how are you, a chat title long enough to need cutting short';
    }
    await route.fulfill({ response, json: body });
  });
  await page.route('**/api/v1/approvals', (route) => route.fulfill({ json: { items: [
    { id: 'q-narrow', session_id: id, agent: 'claude-code', tool: 'AskUserQuestion', summary: '', questions: [
      { id: 'db', header: 'Database', text: 'Which database should the export job write to when it runs overnight?', multi: false, free_text: true, options: [{ label: 'Postgres', description: 'The shared server everyone already uses' }, { label: 'SQLite', description: 'One file next to the job' }] },
    ] },
    { id: 'a-narrow', session_id: id, agent: 'claude-code', tool: 'Bash', summary: 'cargo test --workspace --all-targets -- --include-ignored --test-threads=1 --nocapture 2>&1 | tee target/verylongfilename.log' },
  ] } }));
  // Every optional composer control on, as on a busy chat: compact, effort, dictation, Stop, queued messages.
  await page.route('**/api/v1/model-catalog**', (route) => route.fulfill({ json: { providers: [
    { agent: 'claude-code', installed: true, models: [{ model: 'claude-opus-5', display_name: 'Claude Opus 5.5', reasoning_effort: { levels: ['low', 'medium', 'high', 'xhigh'], default: 'high' } }] },
  ] } }));
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'chat_controls') return route.fulfill({ json: { type: 'chat_controls', compact: true, ready: true } });
    if (body.type === 'dictation_status') return route.fulfill({ json: { type: 'dictation_status', engine_available: true } });
    if (body.type === 'setup') return route.fulfill({ json: { type: 'setup', blocker: null, busy: true, plan_mode: { on: false } } });
    if (body.type === 'schedules') return route.fulfill({ json: { type: 'schedules', messages: [{ id: 'q1', text: 'After this, also update the docs for the composer toolbar and the message outline rail so they match', status: 'pending', due_at: 0 }] } });
    return route.continue();
  });
  await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(id)}`);
  const chat = page.locator('section[data-pane="chat"]').first();
  await expect(chat.locator('.composer')).toBeVisible({ timeout: 30_000 });
  await expect(chat.getByText('A path with no spaces').first()).toBeVisible({ timeout: 30_000 });
  await expect(chat.getByRole('button', { name: 'Stop the agent' })).toBeVisible();
  return chat;
}

/** Drags the divider between the chat and the Overview pane so the chat pane is `width` px wide, or as narrow as the grid allows. */
async function dragChatTo(page: Page, chat: Locator, width: number): Promise<number> {
  const divider = page.getByRole('separator', { name: 'Resize Chat and Overview' });
  const handle = (await divider.boundingBox())!;
  const left = (await chat.boundingBox())!.x;
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(left + width, handle.y + handle.height / 2, { steps: 8 });
  await page.mouse.up();
  return chat.evaluate((el) => Math.round(el.getBoundingClientRect().width));
}

/** Sideways overflow in the pane: an element that scrolls sideways, or one past the pane's edges that no scroll box holds. */
async function sidewaysOverflow(pane: Locator): Promise<string[]> {
  return pane.evaluate((root) => {
    const edge = root.getBoundingClientRect();
    const found: string[] = [];
    for (const el of [root, ...root.querySelectorAll<HTMLElement>('.session-toolbar, .chat-pane-head, .composer, .composer .bar, .chat-scroll, .inline-ask, .live-activity-bar')]) {
      if (el.scrollWidth > el.clientWidth + 1) found.push(`${el.className} scrolls ${el.scrollWidth}>${el.clientWidth}`);
    }
    for (const el of root.querySelectorAll<HTMLElement>('*')) {
      const r = el.getBoundingClientRect();
      if (!r.width || (r.left >= edge.left - 1 && r.right <= edge.right + 1) || !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
      // Code blocks and tables scroll inside themselves; that is where wide content belongs.
      let held = false;
      for (let p = el.parentElement; p && p !== root && !held; p = p.parentElement) held = ['auto', 'scroll'].includes(getComputedStyle(p).overflowX);
      if (!held) found.push(`${el.tagName.toLowerCase()}.${el.className} ${Math.round(r.left)}-${Math.round(r.right)} outside ${Math.round(edge.left)}-${Math.round(edge.right)}`);
    }
    return found;
  });
}

test('the chat pane can be dragged narrow and keeps Send, its placeholder and its width at every size', async ({ page }) => {
  test.setTimeout(180_000);
  await page.setViewportSize({ width: 1440, height: 900 });
  const chat = await openChat(page);
  // The grid's floor: dragged as far as it goes, the chat pane stops near 320 px (its cell, less the gutter).
  const narrowest = await dragChatTo(page, chat, 40);
  expect(narrowest).toBeGreaterThanOrEqual(305);
  expect(narrowest).toBeLessThanOrEqual(320);
  for (const target of [narrowest, 360, 480, 640]) {
    const width = await dragChatTo(page, chat, target);
    expect(Math.abs(width - target), `pane is ${width} px, wanted ${target}`).toBeLessThanOrEqual(4);
    if (process.env.NOYCE_NARROW_SHOTS) await page.screenshot({ path: path.join(process.env.NOYCE_NARROW_SHOTS, `pane-${target}.png`) });

    const composer = chat.locator('.composer');
    const send = composer.locator('.bar > .send');
    const box = (await composer.boundingBox())!;
    const sendBox = (await send.boundingBox())!;
    expect(sendBox.x, `${width} px: Send starts inside the composer`).toBeGreaterThanOrEqual(box.x);
    expect(sendBox.x + sendBox.width, `${width} px: Send ends inside the composer`).toBeLessThanOrEqual(box.x + box.width);
    // One row of controls: Send sits level with the attach button.
    const attachBox = (await composer.getByRole('button', { name: 'Attach files' }).boundingBox())!;
    expect(Math.abs((sendBox.y + sendBox.height / 2) - (attachBox.y + attachBox.height / 2)), `${width} px: Send is on the first row`).toBeLessThanOrEqual(2);
    // Nothing covers it: the topmost element at its centre is the button.
    expect(await send.evaluate((el) => {
      const r = el.getBoundingClientRect();
      return el.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2));
    }), `${width} px: Send is not covered`).toBe(true);

    // The empty field shows its placeholder on one line, cut with an ellipsis: no scrollbar, nothing clipped mid-line.
    const input = chat.locator('#composer-input');
    await expect(input).toHaveValue('');
    const field = await input.evaluate((el) => ({ sh: el.scrollHeight, ch: el.clientHeight, sw: el.scrollWidth, cw: el.clientWidth }));
    expect(field.sh, `${width} px: ${JSON.stringify(field)}`).toBeLessThanOrEqual(field.ch + 1);
    expect(field.sw, `${width} px: ${JSON.stringify(field)}`).toBeLessThanOrEqual(field.cw + 1);

    expect(await sidewaysOverflow(chat), `${width} px`).toEqual([]);
    // The message rail would sit on the text of a narrow pane.
    if (width <= 480) await expect(chat.locator('.ask-rail')).toBeHidden();
    else {
      // A wide pane keeps it, and its hover peek still opens beside it, inside the window.
      const tick = chat.locator('.ask-tick').first();
      await tick.hover();
      const peek = (await tick.locator('.ask-peek').boundingBox())!;
      expect(peek.x).toBeGreaterThanOrEqual(0);
      expect(peek.x + peek.width).toBeLessThanOrEqual((await tick.boundingBox())!.x);
    }
  }

  // The folded controls are one click away, and Stop still works at the narrowest size.
  await dragChatTo(page, chat, narrowest);
  await chat.getByRole('button', { name: 'More actions' }).click();
  const more = page.getByRole('menu', { name: 'More actions' });
  await expect(more.getByRole('menuitem')).toHaveText(['Compact context', 'Dictate', 'Send later', 'Thinking effort']);
  await more.getByRole('menuitem', { name: 'Send later' }).click();
  await expect(page.getByRole('dialog', { name: 'Send later' })).toBeVisible();
  await page.keyboard.press('Escape');
  await page.route('**/api/v1/sessions/*/interrupt', (route) => route.fulfill({ json: { sent: true } }));
  const stopped = page.waitForRequest((r) => r.url().endsWith('/interrupt'));
  await chat.getByRole('button', { name: 'Stop the agent' }).click();
  await stopped;
  // The chat list keeps refreshing; drop the rewrite route so a read in flight cannot fail the test after it ends.
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});
