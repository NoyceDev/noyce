// Jake's screen: one conversation with everything he found, finished or needs in it. The database
// holds a day with him, so nothing here starts an agent or sends anything.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import type { Page } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { AxeBuilder, expect, setTheme, test } from './fixtures';

const SESSION = 'his-session';
const PR = '# Keep items in the cart when the page reloads\n\nThe cart was only kept in memory. It is now stored with the session.\n\n- Tests: 214 passed\n- Checked by a second agent';

function day(home: string): DatabaseSync {
  const db = new DatabaseSync(path.join(home, 'state.db'));
  db.exec('PRAGMA busy_timeout = 10000');
  return db;
}

/** A yesterday and a today with Jake. */
function seedDay(home: string): void {
  const db = day(home);
  const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
  db.exec("INSERT INTO project(id, canonical_key, repo_root, name) VALUES ('demo', 'demo', '/work/shop', 'shop')");
  db.prepare("INSERT INTO session(id, agent, surface, project_id, title, state, started_at, last_event_at) VALUES (?, 'codex', 'cli', 'demo', 'What Jake was told', 'idle', ?, ?)").run(SESSION, ago(1500), ago(41));
  db.prepare("INSERT INTO jake_session(run_id, kind, agent, started_at) VALUES ('his', 'chat', 'codex', ?)").run(ago(1500));
  db.prepare("INSERT INTO conversation_member(host_id, conversation_id, native_id, position, agent) VALUES ('his', 'his', ?, 0, 'codex')").run(SESSION);
  const chatEvent = db.prepare('INSERT INTO chat_event(event_id, session_id, turn_index, role, content, created_at) VALUES (?, ?, ?, ?, ?, ?)');
  // An answer, after what his agent was sent for it.
  const says = (id: string, turn: number, text: string, at: string) => {
    chatEvent.run(`${id}-asked`, SESSION, turn, 'user', 'Their message', at);
    chatEvent.run(id, SESSION, turn + 1, 'assistant', text, at);
  };
  const mine = db.prepare("INSERT INTO jake_message(id, text, created_at, session_id, about) VALUES (?, ?, ?, 'his', ?)");
  mine.run('m1', 'can you put milk, stamps and the plumber on a list for today', ago(1450), null);
  says('j1', 900, 'Done. Milk, stamps and calling the plumber are on your **today** list.', ago(1449));
  mine.run('m2', 'remind me at five to call the plumber', ago(1448), null);
  says('j2', 902, 'Will do, at 17:00.', ago(1447));
  mine.run('r1', 'Call the plumber', ago(1300), 'reminder');
  mine.run('m3', 'morning! anything new?', ago(42), null);
  says('j3', 904, 'Morning. Two things:\n\n1. The cart fix is finished and waits for you.\n2. The nightly tests passed.', ago(41));
  const task = db.prepare("INSERT INTO jake_task(id, source, external_id, project_id, ticket_key, title, body_redacted, template, status, created_at, updated_at) VALUES (?, 'linear', ?, 'demo', ?, ?, '', 'fix', ?, ?, ?)");
  task.run('t1', 'x1', 'SHOP-41', 'Cart loses items on reload', 'drafted', ago(200), ago(40));
  task.run('t2', 'x2', 'SHOP-52', 'Prices show the wrong currency for visitors from Switzerland', 'proposed', ago(12), ago(12));
  db.prepare("INSERT INTO jake_outbox(id, task_id, seq, kind, target, body_redacted, state, created_at) VALUES ('o1', 't1', 1, 'draft_pr_early', '{}', ?, 'draft', ?)").run(PR, ago(40));
  // The chat of the agent he had fix it.
  db.prepare("INSERT INTO session(id, agent, surface, project_id, title, state, started_at, last_event_at) VALUES ('codex:run', 'codex', 'cli', 'demo', 'SHOP-41: Cart loses items on reload', 'idle', ?, ?)").run(ago(200), ago(60));
  db.prepare("INSERT INTO jake_session(run_id, task_id, kind, agent, started_at) VALUES ('run-1', 't1', 'step', 'codex', ?)").run(ago(200));
  db.prepare("INSERT INTO conversation_member(host_id, conversation_id, native_id, position, agent) VALUES ('run-1', 'run-1', 'codex:run', 0, 'codex')").run();
  chatEvent.run('w1', 'codex:run', 1, 'user', 'Fix SHOP-41: items leave the cart when the page is loaded again. Add a test that fails first.', ago(200));
  chatEvent.run('w2', 'codex:run', 2, 'assistant', 'The cart was read before it was saved. I fixed the order and added a test.', ago(180));
  chatEvent.run('w3', 'codex:run', 3, 'user', 'thanks, also try it with two tabs open', ago(170));
  chatEvent.run('w4', 'codex:run', 4, 'assistant', 'Works with two tabs as well.', ago(160));
  const event = db.prepare("INSERT INTO jake_event(id, source, kind, external_id, title, labels_json, payload_redacted, updated_at, seen_at) VALUES (?, 'linear', 'assigned', ?, ?, '[]', ?, ?, ?)");
  const news = db.prepare('INSERT INTO jake_brief_item(id, event_id, kind, task_id, created_at) VALUES (?, ?, ?, ?, ?)');
  event.run(1, 'x1', 'SHOP-41: Cart loses items on reload', 'Items stay in the cart now. A second agent checked it and all 214 tests pass.', ago(40), ago(40));
  news.run(1, 1, 'draft_ready', 't1', ago(40));
  event.run(2, 'x2', 'SHOP-52: Prices show the wrong currency for visitors from Switzerland', '', ago(12), ago(12));
  news.run(2, 2, 'task_proposed', 't2', ago(12));
  const list = db.prepare("INSERT INTO jake_list_item(list, text, created_at, done_at) VALUES ('today', ?, ?, ?)");
  list.run('Milk', ago(1449), ago(100));
  list.run('Stamps', ago(1449), null);
  const soon = new Date(Date.now() + 25 * 60_000).toISOString();
  db.prepare("INSERT INTO jake_reminder(text, first_local, repeat, act, due_at, created_at) VALUES ('Stand-up with the team', ?, 'weekdays', 0, ?, ?)").run(soon.slice(0, 19), soon, ago(9));
  db.close();
}

let daemon: Daemon;
test.beforeAll(async () => {
  daemon = await startDaemon({ noAgents: true });
  await askJake('meet', { on: false });
});
test.afterAll(async () => { await daemon.stop(); });

const askJake = (op: string, more: Record<string, unknown>) => fetch(`${daemon.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake', op, ...more }) });

const open = async (page: Page) => {
  // The console of this checkout, also when the binary was built before its last change.
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
  await page.goto(`${daemon.consoleUrl}#jake`);
  await expect(page.getByRole('log', { name: 'Messages' })).toBeVisible();
};

test('an empty conversation says hello and offers a start', async ({ page }) => {
  await open(page);
  await expect(page.getByRole('log', { name: 'Messages' }).getByText(/Hey, I.m Jake/)).toBeVisible();
  await expect(page.getByRole('button', { name: 'Remind me in 20 minutes to stretch' })).toBeVisible();
  if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/empty.png` });
});

test.describe('after a day with him', () => {
  test.beforeAll(() => seedDay(daemon.home));

  test('every message keeps its time when more follow', async ({ page }) => {
    const db = day(daemon.home);
    const at = new Date(Date.now() - 12 * 60_000 + 2000).toISOString();
    db.prepare("INSERT INTO jake_event(id, source, kind, external_id, title, labels_json, payload_redacted, updated_at, seen_at) VALUES (77, 'ci', 'checks_failed', 'acme/shop#7', 'Add export', '[]', 'Failed: lint', ?, ?)").run(at, at);
    db.prepare("INSERT INTO jake_brief_item(id, event_id, kind, created_at) VALUES (77, 77, 'ci_red', ?)").run(at);
    await open(page);
    const bubbles = page.locator('.jake-bubble');
    await expect(page.getByText('Checks failed: Add export.')).toBeVisible();
    await expect(page.getByText('Failed: lint')).toBeVisible();
    expect(await page.locator('.jake-row:not([data-last])').count()).toBeGreaterThan(0);
    await expect(bubbles.locator('time')).toHaveCount(await bubbles.count());
    db.exec('DELETE FROM jake_brief_item WHERE id = 77; DELETE FROM jake_event WHERE id = 77');
    db.close();
  });

  test('what is over is not something he works on', async ({ page }) => {
    const db = day(daemon.home);
    const at = new Date().toISOString();
    const over = ['cancelled', 'failed', 'discarded', 'published'];
    const task = db.prepare("INSERT INTO jake_task(id, source, external_id, project_id, ticket_key, title, body_redacted, template, status, created_at, updated_at) VALUES (?, 'linear', ?, 'demo', ?, ?, '', 'fix', ?, ?, ?)");
    for (const status of over) task.run(status, status, `OVER-${status}`, 'Checks fail on main', status, at, at);
    try {
      await open(page);
      await page.locator('.jake-who').click();
      const works = page.locator('.jake-part').filter({ has: page.getByRole('heading', { name: 'Working on' }) });
      await expect(works.getByText('SHOP-41')).toBeVisible();
      await expect(works.getByText('OVER-')).toHaveCount(0);
    } finally {
      db.exec("DELETE FROM jake_task WHERE ticket_key LIKE 'OVER-%'");
      db.close();
    }
  });

  test('writing to him while reading further up moves nothing', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 560 });
    await open(page);
    const thread = page.getByRole('log', { name: 'Messages' });
    await expect.poll(() => thread.evaluate((el) => el.scrollHeight - el.clientHeight)).toBeGreaterThan(500);
    await thread.evaluate((el) => { el.scrollTop = 250; });
    await page.waitForTimeout(300);
    await page.locator('#jake-text').fill('written from further up');
    await page.locator('#jake-text').press('Enter');
    await expect(thread.getByText('written from further up')).toHaveCount(1);
    await page.waitForTimeout(500);
    expect(await thread.evaluate((el) => el.scrollTop)).toBe(250);
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/latest-390.png` });
    await page.getByRole('button', { name: 'Go to the latest message' }).click();
    await expect.poll(() => thread.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(60);
    await expect(page.getByRole('button', { name: 'Go to the latest message' })).toHaveCount(0);
  });

  test('it reads as one conversation', async ({ page }) => {
    await open(page);
    const thread = page.getByRole('log', { name: 'Messages' });
    await expect(thread.getByText('Today', { exact: true })).toBeVisible();
    await expect(thread.getByText('Yesterday', { exact: true })).toHaveCount(1);
    await expect(thread.getByText('Reminder', { exact: true })).toHaveCount(1);
    await expect(thread.getByRole('listitem').filter({ hasText: 'nightly tests passed' })).toBeVisible();
    // His status, and the dot where he is found from elsewhere.
    await expect(page.getByRole('status').filter({ hasText: 'Needs you for SHOP-41' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Jake, needs you' }).first()).toBeAttached();
    // The newest message is in view.
    await expect(thread.getByRole('button', { name: 'Start on it' })).toBeInViewport();
    // The session he speaks in is no chat of the person.
    await page.goto(`${daemon.consoleUrl}#home`);
    await expect(page.locator('.chat-row').first()).toBeVisible();
    await expect(page.getByText('What Jake was told')).toHaveCount(0);
  });

  test('the chats of the agents he starts are open to the person, and his words are marked as his', async ({ page }) => {
    await page.goto(`${daemon.consoleUrl}#home`);
    const row = page.locator('.chat-row').filter({ hasText: 'SHOP-41' });
    await expect(row.getByText('Started by Jake')).toBeAttached();
    await expect(page.locator('.chat-row').filter({ hasNotText: 'SHOP-41' }).getByText('Started by Jake')).toHaveCount(0);
    await row.click();
    const asked = page.locator('.bubble-wrap');
    await expect(asked).toHaveCount(2);
    await expect(asked.first()).toContainText('Fix SHOP-41');
    await expect(asked.first().locator('.said-by-jake')).toHaveText('Jake');
    // What the person writes there is their own.
    await expect(asked.nth(1).locator('.said-by-jake')).toHaveCount(0);
    if (process.env.JAKE_SHOTS) for (const [name, width, height] of [['run-wide', 1280, 800], ['run-phone', 390, 844]] as const) {
      await page.setViewportSize({ width, height });
      const back = page.getByRole('button', { name: 'Back to chat', exact: true });
      if (await back.isVisible()) await back.click();
      await page.screenshot({ path: `${process.env.JAKE_SHOTS}/${name}.png` });
    }
  });

  test('a draft opens in its message, and only what was shown is sent', async ({ page }) => {
    await open(page);
    let asked: Record<string, unknown> | null = null;
    await page.route('**/api/v1/command', async (route) => {
      const body = route.request().postDataJSON() as Record<string, unknown>;
      if (body.op !== 'approve') return route.continue();
      asked = body;
      return route.fulfill({ status: 409, json: { type: 'error', message: 'The draft changed. Have another look.' } });
    });
    await page.getByText('Keep items in the cart when the page reloads').first().click();
    await expect(page.getByText('Checked by a second agent')).toBeVisible();
    await page.getByRole('button', { name: 'Send it' }).click();
    await expect.poll(() => asked).toMatchObject({ op: 'approve', task: 't1', seen: { o1: PR } });
    await expect(page.getByRole('alert').filter({ hasText: 'Have another look' })).toBeVisible();
  });

  test('behind his name are reminders, lists and what he knows', async ({ page }) => {
    await open(page);
    await page.getByRole('button', { name: /^Jake/ }).filter({ hasText: 'Needs you' }).click();
    const about = page.getByRole('complementary', { name: 'About Jake' });
    await expect(about.getByText(/in 2\d min, weekdays/)).toBeVisible();
    await about.getByRole('checkbox', { name: 'Stamps' }).check();
    await expect(about.getByRole('checkbox', { name: 'Stamps' })).toBeChecked();
    await about.getByRole('textbox', { name: 'What Jake knows about you' }).fill('I work until six.');
    await about.getByRole('button', { name: 'Save' }).click();
    await expect(about.getByText('Saved.')).toBeVisible();
    await about.getByRole('button', { name: 'Cancel reminder: Stand-up with the team' }).click();
    await expect(about.getByText(/None set/)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(about).toHaveCount(0);
  });

  test('a message is answered, reacted to, starred and found again', async ({ page }) => {
    await open(page);
    const old = page.locator('.jake-row').filter({ hasText: 'calling the plumber are on' });
    await old.hover();
    await old.getByRole('button', { name: 'More for this message' }).click();
    await page.getByRole('menuitemradio', { name: 'Heart' }).click();
    await expect(old.getByRole('button', { name: 'You reacted heart. Take it off' })).toBeVisible();
    await old.hover();
    await old.getByRole('button', { name: 'More for this message' }).click();
    await page.getByRole('menuitem', { name: 'Important' }).click();
    await expect(old.locator('.jake-star')).toBeVisible();
    // Both are kept.
    await page.reload();
    await expect(old.locator('.jake-star')).toBeVisible();
    await page.getByRole('button', { name: 'Search messages' }).click();
    await page.getByRole('button', { name: 'Important only' }).click();
    const found = page.getByRole('list', { name: 'Found messages' });
    await expect(found.getByRole('listitem')).toHaveCount(1);
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/search.png` });
    await found.getByRole('button').click();
    await expect(old).toBeInViewport();
    await old.hover();
    await old.getByRole('button', { name: 'More for this message' }).click();
    await expect(page.getByRole('menu', { name: 'Message' })).toBeInViewport({ ratio: 1 });
    await setTheme(page, 'dark');
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/menu.png` });
    await page.keyboard.press('Escape');
    // An answer to it, with a picture. No agent is installed, which is said under the message.
    await old.hover();
    await old.getByRole('button', { name: 'Reply' }).click();
    const picture = readFileSync(path.join(__dirname, '../public/screens/insights-light.webp'));
    await page.locator('.jake-write input[type=file]').setInputFiles({ name: 'chart.webp', mimeType: 'image/webp', buffer: picture });
    await page.getByRole('textbox', { name: 'Message Jake' }).fill('why is this week so high?');
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/replying.png` });
    await page.keyboard.press('Enter');
    const mine = page.locator('.jake-row[data-mine]').filter({ hasText: 'why is this week so high?' });
    await expect(mine.locator('.jake-quote')).toContainText('Milk, stamps');
    await expect(mine.getByRole('img', { name: 'chart.webp' })).toBeVisible();
    await expect(mine.getByRole('alert')).toContainText('no agent');
    // A part of that picture goes into the next message.
    await mine.getByRole('img', { name: 'chart.webp' }).click();
    const popup = page.getByRole('dialog', { name: 'chart.webp' });
    await popup.getByRole('button', { name: 'Select area' }).click();
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await expect(popup).toHaveCount(0);
    await expect(page.getByRole('textbox', { name: 'Message Jake' })).toHaveValue(/^Part of `\w+-chart\.webp` .*attached as `chart-area-\w+\.png`:/);
    await expect(page.locator('.jake-write .ellipsis').getByText(/chart-area-\w+\.png/)).toBeVisible();
    // Both are still in his box after another page.
    await page.evaluate(() => { location.hash = '#/automations'; });
    await expect(page.getByRole('heading', { level: 1, name: 'Automations' })).toBeVisible();
    await page.evaluate(() => { location.hash = '#/jake'; });
    await expect(page.getByRole('textbox', { name: 'Message Jake' })).toHaveValue(/^Part of/);
    await expect(page.locator('.jake-write .ellipsis').getByText(/chart-area-\w+\.png/)).toBeVisible();
    await page.getByRole('textbox', { name: 'Message Jake' }).fill('');
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/replied.png` });
  });

  test('his settings: a chat with full access that he may write in can be taken back', async ({ page }) => {
    let chats = [{ chat: 'claude-code:a', title: 'Release', since: '2026-12-26T01:40:00Z' }];
    const asked: unknown[] = [];
    await page.route('**/api/v1/command', async (route) => {
      const body = route.request().postDataJSON() as { type?: string; op?: string; settings?: { writes_in?: typeof chats } };
      if (body.type !== 'jake') return route.fallback();
      if (body.op === 'settings' && body.settings?.writes_in) { asked.push(body.settings.writes_in); chats = body.settings.writes_in; }
      const reply = await route.fetch(body.op === 'settings' && body.settings?.writes_in ? { postData: { ...body, op: 'state' } } : {});
      const json = await reply.json();
      if (json.settings) json.settings.writes_in = chats;
      return route.fulfill({ response: reply, json });
    });
    await open(page);
    await page.locator('.jake-who').click();
    await page.getByRole('button', { name: /Jake.s settings/ }).click();
    const settings = page.getByRole('dialog', { name: 'Jake' });
    await expect(settings.getByText('Writes in chats with full access')).toBeVisible();
    await settings.getByRole('button', { name: 'Remove Release' }).click();
    await expect(settings.getByText('Writes in chats with full access')).toHaveCount(0);
    expect(asked).toEqual([[]]);
  });

  test('his settings: nothing is trusted before the person confirms it', async ({ page }) => {
    await open(page);
    await page.locator('.jake-who').click();
    await page.getByRole('button', { name: /Jake.s settings/ }).click();
    const settings = page.getByRole('dialog', { name: 'Jake' });
    const ready = settings.getByRole('switch', { name: 'Open pull requests for review' });
    await ready.click();
    const sure = page.getByRole('alertdialog', { name: 'Open pull requests for review: without asking?' });
    await expect(sure).toContainText('tell you afterwards');
    await sure.getByRole('button', { name: 'Cancel' }).click();
    await expect(ready).toHaveAttribute('aria-checked', 'false');
    await ready.click();
    await sure.getByRole('button', { name: 'Trust Jake' }).click();
    await expect(ready).toHaveAttribute('aria-checked', 'true');
    // A team goes to a project, and what is his to start.
    await settings.getByRole('textbox', { name: 'Team, such as NOY' }).fill('SHOP');
    await settings.getByRole('button', { name: 'Add' }).last().click();
    await expect(settings.getByText('Every tickets')).toHaveCount(0);
    await expect(settings.getByText('All tickets')).toBeVisible();
    // When he speaks first, and where else he is reached.
    await expect(settings.getByLabel('Good morning at')).toHaveCount(0);
    await settings.getByRole('switch', { name: 'Good morning' }).click();
    await settings.getByLabel('Good morning at').fill('07:45');
    await settings.getByLabel('Good morning at').press('Enter');
    expect((await settings.getByLabel('Good morning at').boundingBox())!.width, 'as wide as a time').toBeLessThan(200);
    // What is in it, and whether each failed check is a message too.
    const mail = settings.getByRole('switch', { name: 'Mail in the good morning' });
    await expect(settings.getByRole('switch', { name: / in the good morning$/ })).toHaveCount(8);
    await expect(mail).toHaveAttribute('aria-checked', 'true');
    await mail.click();
    const failing = settings.getByRole('switch', { name: 'Tell me about failing checks' });
    await expect(failing).toBeDisabled();
    await settings.getByRole('switch', { name: 'Watch Checks' }).click();
    await expect(failing).toHaveAttribute('aria-checked', 'true');
    await failing.click();
    await expect(failing).toHaveAttribute('aria-checked', 'false');
    await expect(settings.getByRole('switch', { name: 'Things you may have forgotten' })).toHaveAttribute('aria-checked', 'true');
    await page.route('**/api/v1/command', async (route) => {
      const asked = route.request().postDataJSON() as { op?: string };
      return asked.op === 'link' ? route.fulfill({ json: { type: 'jake', code: '123456' } }) : route.fallback();
    });
    const link = settings.getByRole('button', { name: 'Link Discord' }).or(settings.getByRole('button', { name: 'Set up Discord' }));
    await expect(link).toBeVisible();
    if (await settings.getByRole('button', { name: 'Link Discord' }).count()) {
      await link.click();
      await expect(settings.getByLabel('Code for Discord')).toHaveText('jake 123456');
    }
    // A mailbox is tried before it is kept.
    await settings.getByRole('button', { name: 'Add mail and calendar' }).click();
    const form = settings.getByRole('form', { name: 'Add mail and calendar' });
    await form.getByLabel('Mail address').fill('kim@outlook.com');
    await form.getByLabel('App password').fill('secret');
    await form.getByRole('button', { name: 'Connect' }).click();
    await expect(form.getByRole('alert')).toContainText('Microsoft');
    await form.getByLabel('Mail address').fill('kim@gmail.com');
    await expect(form.getByRole('link', { name: 'Make one' })).toBeVisible();
    await page.unroute('**/api/v1/command');
    // Once connected he is asked again and again how it stands, and has the mailbox then too.
    let connected = false;
    await page.route('**/api/v1/command', async (route) => {
      const asked = route.request().postDataJSON() as { type?: string; op?: string };
      connected ||= asked.op === 'connect';
      if (asked.op !== 'connect' && !(connected && asked.type === 'jake' && asked.op === 'state')) return route.fallback();
      const real = await (await askJake('state', {})).json() as Record<string, unknown>;
      return route.fulfill({ json: { ...real, accounts: [{ id: '1', name: 'kim@gmail.com', mail: true, calendars: [], read_only: true }] } });
    });
    if (process.env.JAKE_SHOTS) { await page.setViewportSize({ width: 390, height: 844 }); await form.scrollIntoViewIfNeeded(); await page.screenshot({ path: `${process.env.JAKE_SHOTS}/desk-390.png` }); await page.setViewportSize({ width: 1280, height: 800 }); }
    await form.getByRole('button', { name: 'Connect' }).click();
    await expect(settings.getByRole('button', { name: 'Remove kim@gmail.com' })).toBeVisible();
    await settings.getByText('Advanced', { exact: true }).last().click();
    const cap = settings.getByRole('spinbutton', { name: 'Stop the day at' });
    await expect(cap).toHaveValue('');
    await cap.fill('500000');
    await cap.press('Enter');
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/settings.png` });
    // It is all still there after a reload.
    await page.reload();
    await page.locator('.jake-who').click();
    await page.getByRole('button', { name: /Jake.s settings/ }).click();
    await expect(ready).toHaveAttribute('aria-checked', 'true');
    await expect(settings.getByText('All tickets')).toBeVisible();
    await expect(settings.getByLabel('Good morning at')).toHaveValue('07:45');
    await expect(mail).toHaveAttribute('aria-checked', 'false');
    await expect(settings.getByRole('switch', { name: 'Automations in the good morning' })).toHaveAttribute('aria-checked', 'true');
    await expect(failing).toHaveAttribute('aria-checked', 'false');
    await page.setViewportSize({ width: 390, height: 844 });
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/settings-390.png` });
    const found = await new AxeBuilder({ page }).include('.settings').analyze();
    expect(found.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual([]);
  });

  test('what he wants to post is asked in the conversation, not in a session of his', async ({ page }) => {
    await open(page);
    const asks = { items: [{ id: 'a1', session_id: SESSION, agent: 'codex', tool: 'slack', summary: 'Post in #shop on Slack', detail: 'The cart fix is ready.' }] };
    let answered = '';
    await page.route('**/api/v1/approvals', (route) => route.fulfill({ json: answered ? { items: [] } : asks }));
    await page.route('**/api/v1/approvals/a1/decision', (route) => { answered = String((route.request().postDataJSON() as { decision: string }).decision); return route.fulfill({ json: { ok: true } }); });
    const card = page.getByRole('group', { name: 'Jake asks' });
    await expect(card).toContainText('The cart fix is ready.');
    await expect(page.locator('.approval-bar')).toHaveCount(0);
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/asks.png` });
    // Elsewhere the bar leads here.
    await page.getByRole('button', { name: 'Insights', exact: true }).click();
    await expect(page.locator('.approval-bar')).toContainText('Jake needs you');
    await page.locator('.approval-bar').getByRole('button', { name: 'Open' }).click();
    await card.getByRole('button', { name: 'Yes' }).click();
    await expect(card).toHaveCount(0);
    expect(answered).toBe('allow');
  });

  test('what he may only do with a yes is asked in the conversation', async ({ page }) => {
    await open(page);
    const asks = { items: [{ id: 'a2', session_id: SESSION, agent: 'Jake', tool: 'noyce_app', summary: 'Delete the chat \u201cOld notes\u201d', detail: 'Delete the chat \u201cOld notes\u201d\n\naction: delete' }] };
    let answered = '';
    await page.route('**/api/v1/approvals', (route) => route.fulfill({ json: answered ? { items: [] } : asks }));
    await page.route('**/api/v1/approvals/a2/decision', (route) => { answered = String((route.request().postDataJSON() as { decision: string }).decision); return route.fulfill({ json: { ok: true } }); });
    const card = page.getByRole('group', { name: 'Jake asks' });
    await expect(card).toContainText('Old notes');
    await card.getByRole('button', { name: 'No' }).click();
    await expect(card).toHaveCount(0);
    expect(answered).toBe('deny');
  });

  test('a mail and a change to the calendar stand there whole before the yes', async ({ page }) => {
    const db = day(daemon.home);
    const at = new Date().toISOString();
    const drafts: [string, string, string, string][] = [
      ['mail', 'Your mail \u201cRe: The contract\u201d', 'mail', 'From: kim@acme.dev\nTo: "Sam Lee" <sam@acme.dev>\nSubject: Re: The contract\n\nHi Sam,\n\nYes, I will sign it today and send it back before six.\n\nKim'],
      ['event', '\u201cLunch with Sam\u201d in your calendar', 'event', 'Add to Work\n\nLunch with Sam\nWhen: 2026-12-24 12:00 to 13:00\nWhere: Caf\u00e9 Central'],
    ];
    drafts.forEach(([id, title, kind, body], i) => {
      db.prepare("INSERT INTO jake_task(id, source, external_id, project_id, ticket_key, title, body_redacted, template, status, created_at, updated_at) VALUES (?, 'local', ?, '', ?, ?, '', 'investigate_only', 'drafted', ?, ?)").run(id, id, id, title, at, at);
      db.prepare("INSERT INTO jake_outbox(id, task_id, seq, kind, target, body_redacted, state, created_at) VALUES (?, ?, 1, ?, '{}', ?, 'draft', ?)").run(`${id}/1`, id, kind, body, at);
      db.prepare("INSERT INTO jake_event(id, source, kind, external_id, title, labels_json, payload_redacted, updated_at, seen_at) VALUES (?, 'local', 'approval_waiting', ?, ?, '[]', '', ?, ?)").run(90 + i, id, title, at, at);
      db.prepare("INSERT INTO jake_brief_item(id, event_id, kind, task_id, created_at) VALUES (?, ?, 'draft_ready', ?, ?)").run(90 + i, 90 + i, id, at);
    });
    db.close();
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    const mail = page.locator('.jake-row').filter({ hasText: 'Re: The contract' });
    await expect(mail.getByText('before six.')).toBeVisible();
    await expect(mail.getByRole('button', { name: 'Send it' })).toBeVisible();
    const lunch = page.locator('.jake-row').filter({ hasText: 'Lunch with Sam' });
    await expect(lunch.getByText('Not done yet')).toBeVisible();
    await expect(lunch.getByRole('button', { name: 'Yes, do it' })).toBeVisible();
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/mail-390.png` });
    await lunch.getByRole('button', { name: 'Throw it away' }).click();
    await expect(lunch.getByRole('button', { name: 'Yes, do it' })).toHaveCount(0);
    await mail.getByRole('button', { name: 'Throw it away' }).click();
    await expect(mail.getByRole('button', { name: 'Send it' })).toHaveCount(0);
  });

  test('a review is offered with its page, and its comment is read before it goes out', async ({ page }) => {
    const db = day(daemon.home);
    const at = new Date().toISOString();
    const task = db.prepare("INSERT INTO jake_task(id, source, external_id, project_id, ticket_key, title, body_redacted, url, template, status, created_at, updated_at) VALUES (?, 'github', ?, 'demo', ?, ?, '', ?, 'review', ?, ?, ?)");
    const event = db.prepare("INSERT INTO jake_event(id, source, kind, external_id, title, url, labels_json, payload_redacted, updated_at, seen_at) VALUES (?, 'github', ?, ?, ?, ?, '[]', '', ?, ?)");
    const news = db.prepare('INSERT INTO jake_brief_item(id, event_id, kind, task_id, created_at) VALUES (?, ?, ?, ?, ?)');
    ([[80, 30, 'Faster cart', 'proposed', 'review_requested', 'review_requested'], [81, 31, 'New totals', 'drafted', 'approval_waiting', 'draft_ready']] as const).forEach(([id, number, title, status, kind, about]) => {
      const key = `acme/shop#${number}`;
      const url = `https://github.com/acme/shop/pull/${number}`;
      task.run(`github:${key}`, key, key, title, url, status, at, at);
      event.run(id, kind, key, title, url, at, at);
      news.run(id, id, about, `github:${key}`, at);
    });
    db.prepare("INSERT INTO jake_outbox(id, task_id, seq, kind, target, body_redacted, state, created_at) VALUES ('review/1', 'github:acme/shop#31', 1, 'pr_comment', 'acme/shop#31', ?, 'draft', ?)").run('`src/total.rs:14`: an empty cart divides by zero, so the page fails for every new visitor.\n\nReviewed by Codex at 0123456. Prepared by Jake in Noyce.', at);
    db.close();
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    const offer = page.locator('.jake-row').filter({ hasText: 'Your review is wanted on Faster cart' });
    await expect(offer).toContainText('Shall I read it first?');
    await expect(offer.getByRole('button', { name: 'Open', exact: true })).toBeVisible();
    const comment = page.locator('.jake-row').filter({ hasText: 'New totals' });
    await comment.locator('summary').click();
    await expect(comment.getByText('Comment on the pull request')).toBeVisible();
    await expect(comment.locator('summary')).toContainText('src/total.rs:14: an empty cart');
    await expect(comment.locator('.jake-card-body')).toContainText('Reviewed by Codex at 0123456.');
    await expect(comment.getByRole('button', { name: 'Send it' })).toBeVisible();
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/review-390.png` });
    await comment.getByRole('button', { name: 'Throw it away' }).click();
    await expect(comment.getByRole('button', { name: 'Send it' })).toHaveCount(0);
    await offer.getByRole('button', { name: 'Start on it' }).click();
    await expect(offer.getByRole('button', { name: 'Start on it' })).toHaveCount(0);
  });

  test('he says who is on it, and a tap opens that chat', async ({ page }) => {
    const db = day(daemon.home);
    const at = new Date().toISOString();
    db.prepare("INSERT INTO jake_task(id, source, external_id, project_id, ticket_key, title, body_redacted, template, status, created_at, updated_at) VALUES ('t9', 'linear', 'x9', 'demo', 'SHOP-60', 'Round the totals', '', 'fix', 'running', ?, ?)").run(at, at);
    db.prepare("INSERT INTO jake_step(id, task_id, kind, seq, agent, run_id, started_at) VALUES ('t9/1', 't9', 'implement', 1, 'codex', 'run-1', ?)").run(at);
    db.prepare("INSERT INTO jake_event(id, source, kind, external_id, title, labels_json, payload_redacted, updated_at, seen_at) VALUES (95, 'local', 'approval_waiting', 't9', 'SHOP-60: Round the totals', '[]', 'Codex', ?, ?)").run(at, at);
    db.prepare("INSERT INTO jake_brief_item(id, event_id, kind, task_id, created_at, dismissed_at) VALUES (95, 95, 'working', 't9', ?, ?)").run(at, at);
    db.close();
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    const said = page.locator('.jake-row').filter({ hasText: 'On it. Codex is working on SHOP-60: Round the totals.' });
    await expect(said).toBeVisible();
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/on-it-390.png` });
    await said.getByRole('button', { name: 'Open its chat' }).click();
    await expect(page.getByText('I fixed the order and added a test.')).toBeVisible();
  });

  test('the answer from a chat he opened has a button to that chat', async ({ page }) => {
    const db = day(daemon.home);
    const at = new Date().toISOString();
    db.prepare("INSERT INTO jake_event(id, source, kind, external_id, title, labels_json, payload_redacted, updated_at, seen_at) VALUES (96, 'local', 'approval_waiting', 'chat:run-1', 'Empty carts', '[]', 'It divides by zero.', ?, ?)").run(at, at);
    db.prepare("INSERT INTO jake_brief_item(id, event_id, kind, created_at) VALUES (96, 96, 'sent', ?)").run(at);
    db.close();
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    const said = page.locator('.jake-row').filter({ hasText: 'It divides by zero.' });
    await said.getByRole('button', { name: 'Open its chat' }).click();
    await expect(page.getByText('I fixed the order and added a test.')).toBeVisible();
  });

  test('all the tickets of a source that was just connected are one message, with a way to answer', async ({ page }) => {
    const db = day(daemon.home);
    const at = new Date().toISOString();
    const event = db.prepare("INSERT INTO jake_event(id, source, kind, external_id, project_key, title, url, labels_json, payload_redacted, updated_at, seen_at) VALUES (?, 'linear', 'assigned', ?, 'OPS', ?, 'https://linear.app/x', '[]', '', ?, ?)");
    const news = db.prepare("INSERT INTO jake_brief_item(id, event_id, kind, created_at) VALUES (?, ?, 'unmapped', ?)");
    ['Export has no header', 'Search forgets the filter', 'The date is a day off', 'Totals are not rounded', 'A long name is cut'].forEach((title, i) => { event.run(200 + i, `OPS-${i}`, title, at, at); news.run(200 + i, 200 + i, at); });
    db.close();
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    const said = page.locator('.jake-row').filter({ hasText: 'in OPS' });
    await expect(said).toHaveCount(1);
    await expect(said).toContainText('You have 5 open tickets in OPS');
    await expect(said).toContainText('and 2 more');
    await expect(said.getByRole('button', { name: 'Open', exact: true })).toHaveCount(0);
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/tickets-390.png` });
    await said.getByRole('button', { name: 'Choose the project' }).click();
    await expect(page.getByRole('combobox', { name: 'Agent he thinks with' })).toBeVisible();
  });

  test('the person chooses the model he thinks with', async ({ page }) => {
    await page.route('**/api/v1/model-catalog*', (route) => route.fulfill({ json: { providers: [
      { agent: 'antigravity', status: 'configured', models: [{ model: '@default', display_name: 'Default' }, { model: 'gemini-4-neon-high', display_name: 'Gemini Neon (High)' }] },
      { agent: 'codex', status: 'configured', models: [{ model: 'gpt-6.1-sol', display_name: 'GPT-6.1 Sol' }] },
    ] } }));
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    await page.locator('.jake-who').click();
    await page.getByRole('button', { name: 'Jake’s settings' }).click();
    const chosen = async () => { const { settings } = await (await askJake('state', {})).json() as { settings: { chat_agent: string | null; chat_model: string | null } }; return [settings.chat_agent, settings.chat_model]; };
    const choose = async (what: string, name: string) => { await page.getByRole('combobox', { name: what }).click(); await page.getByRole('option', { name, exact: true }).click(); };
    await expect(page.getByRole('combobox', { name: 'Model he thinks with' })).toHaveCount(0);
    await choose('Agent he thinks with', 'Antigravity');
    await choose('Model he thinks with', 'Gemini Neon (High)');
    await expect.poll(chosen).toEqual(['antigravity', 'gemini-4-neon-high']);
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/model-390.png` });
    // Another agent has other models.
    await choose('Agent he thinks with', 'Codex');
    await expect.poll(chosen).toEqual(['codex', null]);
    await askJake('settings', { settings: { chat_agent: null } });
  });

  for (const theme of ['dark', 'light']) {
    test(`it fits every width and passes the accessibility checks (${theme})`, async ({ page }) => {
      await open(page);
      for (const width of [320, 390, 768, 1024, 1440, 2560]) {
        await page.setViewportSize({ width, height: width < 700 ? 844 : 900 });
        for (const about of [false, true]) {
          const name = page.locator('.jake-who');
          if ((await name.getAttribute('aria-expanded')) !== String(about)) await (about ? name : page.locator('.jake-about').getByRole('button', { name: 'Close' })).click();
          expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), `${width} px`).toBeLessThanOrEqual(0);
          await setTheme(page, theme);
          // Nothing in the one header covers another thing.
          const boxes = await page.locator('.titlebar button:visible').evaluateAll((all) => all.map((el) => { const { left, right } = el.getBoundingClientRect(); return [left, right]; }).sort((a, b) => a[0] - b[0]));
          for (let i = 1; i < boxes.length; i += 1) expect(boxes[i][0], `header at ${width} px`).toBeGreaterThanOrEqual(boxes[i - 1][1] - 1);
          // Whatever the width does to the lines, the newest message stays above the box.
          if (!about) await expect.poll(() => page.locator('.jake-thread').evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight), `${width} px`).toBeLessThan(2);
          if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/${theme}-${width}${about ? '-about' : ''}.png` });
          if (width === 390 || width === 1440) {
            const found = await new AxeBuilder({ page }).include('.jake').include('.titlebar-jake').analyze();
            expect(found.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual([]);
          }
        }
      }
    });
  }

  test('the chat is cleared after asking, and what is important or waits stays', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await askJake('star', { id: 'j2', on: true });
    await open(page);
    const thread = page.getByRole('log', { name: 'Messages' });
    await expect(thread.getByText('Will do, at 17:00.')).toBeAttached();
    await page.locator('.jake-who').click();
    const about = page.getByRole('complementary', { name: 'About Jake' });
    await about.getByRole('button', { name: 'Clear chat' }).click();
    const sure = page.getByRole('alertdialog', { name: 'Clear the chat with Jake?' });
    await expect(sure.getByRole('checkbox', { name: 'Keep important messages' })).toBeChecked();
    // It fades in; the colors count once it is there.
    await sure.evaluate((el) => Promise.all(el.parentElement!.getAnimations({ subtree: true }).map((it) => it.finished)));
    const found = await new AxeBuilder({ page }).include('[role="alertdialog"]').analyze();
    expect(found.violations.map((v) => `${v.id}: ${v.nodes.map((n) => `${n.target} ${n.failureSummary}`).join(' ')}`)).toEqual([]);
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/clear-390.png` });
    await sure.getByRole('button', { name: 'Cancel' }).click();
    await expect(thread.getByText('The nightly tests passed.')).toBeAttached();
    await about.getByRole('button', { name: 'Clear chat' }).click();
    await sure.getByRole('button', { name: 'Clear chat' }).click();
    await expect(sure).toHaveCount(0);
    await expect(thread.getByText('Will do, at 17:00.')).toBeVisible();
    await expect(thread.getByText('The nightly tests passed.')).toHaveCount(0);
    // The offer that waits for an answer, and what he keeps for them.
    await expect(thread.getByText(/Prices show the wrong currency/).first()).toBeVisible();
    await page.locator('.jake-who').click();
    await expect(about.getByRole('checkbox', { name: 'Stamps' })).toBeVisible();

    await about.getByRole('button', { name: 'Jake’s settings' }).click();
    await page.getByRole('combobox', { name: 'Delete old messages' }).click();
    await page.getByRole('option', { name: 'After a month' }).click();
    await expect.poll(async () => (await (await askJake('state', {})).json() as { settings: { keep_days: number | null } }).settings.keep_days).toBe(30);
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/clear-settings-390.png` });
    await page.getByRole('dialog').getByRole('button', { name: 'Clear chat' }).click();
    await sure.getByRole('checkbox', { name: 'Keep important messages' }).uncheck();
    await sure.getByRole('button', { name: 'Clear chat' }).click();
    await expect(sure).toHaveCount(0);
    await open(page);
    await expect(thread.getByText('Will do, at 17:00.')).toHaveCount(0);
  });
});
