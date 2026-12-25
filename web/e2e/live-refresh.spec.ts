// Every action updates every place that shows its result at once, in this window and in other
// windows on the same desktop, with no reload. Runs against a real throwaway daemon with fixture
// chats. NOYCE_E2E_APP_UI may point at a freshly built app bundle to test the app sources
// before crates/daemon/src/app-ui.js is rebuilt.
import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { startDaemon } from './daemon';
import { expect, test } from './fixtures';

async function useFreshBundle(page: Page) {
  const bundle = process.env.NOYCE_E2E_APP_UI;
  if (!bundle) return;
  const body = await readFile(bundle);
  await page.route(/\/app\/app\.js$/, (route) => route.fulfill({ body, contentType: 'text/javascript; charset=utf-8' }));
}

const sidebar = (page: Page) => page.getByRole('navigation', { name: 'Projects and chats' });
const rows = (page: Page) => sidebar(page).locator('.chat-row-wrap');

async function open(page: Page, url: string) {
  await useFreshBundle(page);
  await page.goto(url);
  await expect(page.locator('.app')).toBeVisible();
  await expect(rows(page).first()).toBeVisible({ timeout: 20_000 });
}

test('a chat deleted in one window leaves the other window at once, and its open chat says so', async ({ browser }) => {
  const daemon = await startDaemon();
  try {
    const first = await (await browser.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
    const second = await (await browser.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
    await open(first, `${daemon.consoleUrl}#/`);
    await open(second, `${daemon.consoleUrl}#/`);
    // One fixture chat is listed (the other sits in a hidden temp folder).
    await expect(rows(first)).toHaveCount(1);
    // The second window has the chat open.
    const title = (await rows(second).first().locator('.chat-row .title').textContent()) || '';
    await rows(second).first().locator('.chat-row').click();
    await expect(second.locator('.crumb')).toContainText(title);
    await expect(second).toHaveURL(/#\/chat\//);

    // Delete it from the first window's sidebar; a double click on the confirm sends one delete.
    const deletes: string[] = [];
    first.on('request', (request) => { if (request.method() === 'DELETE') deletes.push(request.url()); });
    const target = rows(first).filter({ hasText: title });
    await target.getByLabel(`Actions for ${title}`).click();
    await target.getByRole('button', { name: 'Delete', exact: true }).click();
    await first.getByRole('alertdialog').getByRole('button', { name: 'Delete chat' }).dblclick();
    await expect(rows(first).filter({ hasText: title })).toHaveCount(0, { timeout: 3_000 });
    expect(deletes).toHaveLength(1);

    // The other window hears it from the desktop: no reload, and well before any 15 s timer.
    await expect(rows(second).filter({ hasText: title })).toHaveCount(0, { timeout: 4_000 });
    const gone = second.getByRole('main').locator('.empty-state');
    await expect(gone).toContainText('This chat was deleted', { timeout: 4_000 });
    await expect(gone.getByRole('button', { name: 'New chat' })).toBeVisible();

    // A history sweep and a fresh load still do not bring it back.
    await fetch(`${daemon.base}/api/v1/reconcile`, { method: 'POST', headers: { Authorization: `Bearer ${daemon.token}` } });
    await second.reload();
    // The list has loaded (only the hidden temp folder is left) and the chat is not in it.
    await expect(sidebar(second).getByRole('button', { name: /folder hidden/ })).toBeVisible({ timeout: 20_000 });
    await expect(rows(second).filter({ hasText: title })).toHaveCount(0);
    await first.context().close();
    await second.context().close();
  } finally {
    await daemon.stop();
  }
});

test('a failed delete says why and leaves the chat listed', async ({ page, openApp }) => {
  await useFreshBundle(page);
  await page.route(/\/api\/v1\/sessions\/[^/?]+$/, (route) => (route.request().method() === 'DELETE'
    ? route.fulfill({ status: 500, json: { ok: false, message: 'Noyce could not delete this chat because it could not update its records. The chat is unchanged. Try again; if it keeps happening, restart Noyce.' } })
    : route.fallback()));
  await openApp('#/');
  await expect(rows(page).first()).toBeVisible({ timeout: 20_000 });
  const title = (await rows(page).first().locator('.chat-row .title').textContent()) || '';
  const target = rows(page).filter({ hasText: title });
  await target.getByLabel(`Actions for ${title}`).click();
  await target.getByRole('button', { name: 'Delete', exact: true }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Delete chat' }).click();
  await expect(target.getByRole('alert')).toContainText('Could not delete this chat. Noyce could not delete this chat because it could not update its records. The chat is unchanged.');
  await expect(rows(page).filter({ hasText: title })).toHaveCount(1);
});

test('a double click on Hibernate sends one request and shows that it is working', async ({ page, openApp }) => {
  await useFreshBundle(page);
  let hibernated = false;
  let calls = 0;
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const session of (body.sessions ?? []) as Record<string, unknown>[]) Object.assign(session, { managed: true, hibernated });
    await route.fulfill({ response, json: body });
  });
  await page.route(/\/api\/v1\/sessions\/[^/]+\/hibernate$/, async (route) => {
    calls += 1;
    await new Promise((resolve) => setTimeout(resolve, 800));
    hibernated = true;
    await route.fulfill({ json: { ok: true, hibernated: true } });
  });
  await openApp('#/');
  await expect(rows(page).first()).toBeVisible({ timeout: 20_000 });
  await rows(page).first().locator('summary').click();
  const hibernate = rows(page).first().getByRole('button', { name: 'Hibernate', exact: true });
  await hibernate.dblclick();
  await expect(rows(page).first().getByRole('button', { name: 'Hibernating...' })).toBeDisabled();
  await expect(sidebar(page).locator('.hibernated-badge').first()).toHaveText('Hibernated');
  expect(calls).toBe(1);
});

test('a second Stop on a chat whose agent already stopped succeeds', async () => {
  const daemon = await startDaemon();
  try {
    const auth = { Authorization: `Bearer ${daemon.token}` };
    const list = await (await fetch(`${daemon.base}/api/v1/sessions?page=1`, { headers: auth })).json() as { sessions: { id: string }[] };
    const id = list.sessions[0].id;
    for (const press of [1, 2]) {
      const reply = await fetch(`${daemon.base}/api/v1/sessions/${encodeURIComponent(id)}/stop`, { method: 'POST', headers: auth });
      expect(reply.status, `press ${press}`).toBe(200);
      expect(await reply.json()).toMatchObject({ ok: true, already_stopped: true });
    }
    const unknown = await fetch(`${daemon.base}/api/v1/sessions/nobody%3Anothing/stop`, { method: 'POST', headers: auth });
    expect(unknown.status).toBe(404);
  } finally {
    await daemon.stop();
  }
});

test('two quick deletes of quick actions both stick', async ({ page, openApp }) => {
  await useFreshBundle(page);
  // Saves answer slowly, so the second delete is pressed while the first is still saving.
  await page.route(/\/api\/v1\/command$/, async (route) => {
    const body = route.request().postData() || '';
    if (body.includes('"quick_actions"') && body.includes('"set"')) await new Promise((resolve) => setTimeout(resolve, 600));
    await route.fallback();
  });
  await openApp('#/');
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Quick actions' }).click();
  for (const name of ['First check', 'Second check']) {
    await page.locator('#qa-label').fill(name);
    await page.locator('#qa-prompt').fill(`Run the ${name.toLowerCase()}.`);
    await page.getByRole('button', { name: 'Add quick action' }).click();
    await expect(page.getByRole('button', { name: 'Add quick action' })).toBeVisible();
    await expect(page.locator('#qa-label')).toHaveValue('');
  }
  const row = (name: string) => page.locator('.list-row', { hasText: name });
  await row('First check').getByRole('button', { name: 'Delete' }).click();
  await row('Second check').getByRole('button', { name: 'Delete' }).click();
  await expect(row('First check')).toHaveCount(0);
  await expect(row('Second check')).toHaveCount(0);
  // Both saves have landed and the first did not come back.
  await expect(page.getByRole('button', { name: 'Add quick action' })).toBeVisible({ timeout: 5_000 });
  await expect(row('First check')).toHaveCount(0);
  // What the desktop saved, not only what the screen shows.
  await page.reload();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Quick actions' }).click();
  await expect(row('Run tests')).toBeVisible({ timeout: 10_000 });
  await expect(row('First check')).toHaveCount(0);
  await expect(row('Second check')).toHaveCount(0);
});
