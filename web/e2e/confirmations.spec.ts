// A message that only confirms something goes away by itself, wherever it shows. One with a button
// stays longer, one about something still going on stays until that is over, a problem stays.
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';

const openSettings = async (page: Page, tab: string) => {
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings', exact: true }).click();
  const settings = page.getByRole('dialog');
  await settings.getByRole('button', { name: tab, exact: true }).click();
  return settings;
};

/** The confirmation is there, inside the window and told to a screen reader, and then gone. */
const comesAndGoes = async (page: Page, text: string | RegExp) => {
  const said = page.locator('.chat-toast').filter({ hasText: text });
  await expect(said).toBeVisible();
  await expect(said).toHaveAttribute('role', 'status');
  const box = (await said.boundingBox())!;
  const size = page.viewportSize()!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(size.width);
  expect(box.y + box.height).toBeLessThanOrEqual(size.height);
  // Not scrolled away or covered: what is at its middle is the message itself.
  expect(await said.evaluate((el) => {
    const it = el.getBoundingClientRect();
    return el.contains(document.elementFromPoint(it.x + it.width / 2, it.y + it.height / 2));
  })).toBe(true);
  await expect(said).toHaveCount(0, { timeout: 8000 });
  await expect(page.getByText(text)).toHaveCount(0);
};

const queue = (page: Page, seen: Record<string, unknown>[], answer: Record<string, unknown> = {}) => page.route('**/api/v1/command', (route) => {
  const body = route.request().postDataJSON?.() ?? {};
  if (body.type === 'schedules') return route.fulfill({ json: { type: 'schedules', session_id: body.session_id, messages: [{ id: 'q-1', text: 'first thing', due_at: 0, status: 'pending' }] } });
  if (['send_now', 'cancel_schedule', 'schedule'].includes(body.type)) {
    seen.push(body);
    return route.fulfill({ json: { type: `${body.type}_ack`, session_id: body.session_id, id: body.id, ...answer } });
  }
  return route.continue();
});

test('Send now says what happened and the message goes away', async ({ page, openApp }) => {
  await queue(page, [], { interrupted: true });
  await openApp();
  await page.locator('.chat-row').first().click();
  const row = page.getByRole('group', { name: 'Queued messages' }).locator('.queued').first();
  await row.hover();
  await row.getByRole('button', { name: 'Send now' }).click();
  await comesAndGoes(page, 'Stopped the turn. The message goes next.');
});

test('a Send now that needs an answer stays next to its button', async ({ page, openApp }) => {
  await queue(page, [], { needs_interrupt: true, message: 'The agent is busy.' });
  await openApp();
  await page.locator('.chat-row').first().click();
  const list = page.getByRole('group', { name: 'Queued messages' });
  await list.locator('.queued').first().hover();
  await list.getByRole('button', { name: 'Send now' }).click();
  await expect(list.getByText('The agent is busy.')).toBeVisible();
  await page.waitForTimeout(6000);
  await expect(list.getByText('The agent is busy.')).toBeVisible();
  await expect(list.getByRole('button', { name: 'Interrupt and send' })).toBeVisible();
});

test('a removed message can be put back for longer than a plain confirmation shows', async ({ page, openApp }) => {
  const seen: Record<string, unknown>[] = [];
  await queue(page, seen);
  await openApp();
  await page.locator('.chat-row').first().click();
  const row = page.getByRole('group', { name: 'Queued messages' }).locator('.queued').first();
  await row.hover();
  await row.getByRole('button', { name: 'Remove' }).click();
  const said = page.getByRole('status').filter({ hasText: 'Message removed.' });
  await expect(said).toBeVisible();
  await page.waitForTimeout(7000);
  await said.getByRole('button', { name: 'Undo' }).click();
  await expect.poll(() => seen.find((it) => it.type === 'schedule')?.text).toBe('first thing');
  await expect(said).toHaveCount(0);
});

test('a saved setting is confirmed and the message goes away; a problem stays', async ({ page, openApp }) => {
  let refuse = false;
  await page.route('**/api/v1/settings/gitlab', (route) => {
    if (route.request().method() === 'GET') return route.fulfill({ json: { configured: false, host: 'gitlab.com' } });
    return refuse ? route.fulfill({ status: 400, json: { message: 'GitLab did not accept the token.' } }) : route.fulfill({ json: { configured: true } });
  });
  await openApp();
  const settings = await openSettings(page, 'GitLab');
  for (const closed of await settings.locator('details.set-advanced:not([open]) > summary').all()) await closed.click();
  const token = settings.getByLabel(/personal access token/i).first();
  await token.fill('glpat-test');
  await settings.getByRole('button', { name: /^Save/ }).first().click();
  await comesAndGoes(page, 'GitLab settings saved on this computer.');
  refuse = true;
  await token.fill('glpat-other');
  await settings.getByRole('button', { name: /^Save/ }).first().click();
  const problem = settings.getByRole('alert').first();
  await expect(problem).toBeVisible();
  await page.waitForTimeout(6000);
  await expect(problem).toBeVisible();
});

test('a sign-in that is still going on in the browser keeps saying so', async ({ page, openApp }) => {
  await page.addInitScript(() => { window.open = () => null; });
  let connected = false;
  const config = () => ({ client_id: '0123456789abcdef0123456789abcdef', redirect_uri: 'http://127.0.0.1/callback', connected, has_tokens: connected, preferred_device_id: null });
  await page.route('**/api/v1/spotify/config', (route) => route.fulfill({ json: config() }));
  await page.route('**/api/v1/spotify/oauth/start', (route) => route.fulfill({ json: { url: 'https://accounts.spotify.com/authorize' } }));
  await openApp();
  const settings = await openSettings(page, 'Spotify');
  await settings.getByRole('button', { name: 'Connect Spotify' }).click();
  const waiting = settings.getByRole('status').filter({ hasText: 'Finish signing in with Spotify in your browser.' });
  await expect(waiting).toBeVisible();
  await page.waitForTimeout(6000);
  await expect(waiting).toBeVisible();
  connected = true;
  await comesAndGoes(page, 'Connected to Spotify.');
  await expect(waiting).toHaveCount(0);
});

test('saved spending limits are confirmed, then the message goes away', async ({ page, openApp }) => {
  await openApp('#/insights');
  await page.getByLabel('Stop amount in dollars').fill('40');
  await page.getByRole('button', { name: 'Save limits' }).click();
  await comesAndGoes(page, 'Saved.');
});

test('on a phone the confirmation sits above the tabs', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route('**/api/v1/settings/gitlab', (route) => route.fulfill({ json: { configured: true, host: 'gitlab.com' } }));
  await openApp();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Settings' }).click();
  const settings = page.getByRole('dialog');
  await settings.getByRole('button', { name: 'GitLab', exact: true }).click();
  await settings.getByLabel(/personal access token/i).first().fill('glpat-test');
  await settings.getByRole('button', { name: /^Save/ }).first().click();
  const said = page.locator('.chat-toast');
  await expect(said).toBeVisible();
  const box = (await said.boundingBox())!;
  const tabs = (await page.getByRole('navigation', { name: 'Main' }).boundingBox())!;
  expect(box.y + box.height).toBeLessThanOrEqual(tabs.y);
  await comesAndGoes(page, 'GitLab settings saved on this computer.');
});

for (const [name, width] of [['desktop', 1280], ['phone', 390]] as const) {
  test(`what an Overview action did shows in the Overview and goes away (${name})`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height: 800 });
    await page.route('**/api/v1/command', (route) => {
      const body = route.request().postDataJSON?.() ?? {};
      if (body.type === 'session_changes') return route.fulfill({ json: { type: 'session_changes', branch: 'noyce/wt-demo', files: [] } });
      if (body.type === 'worktree_status') return route.fulfill({ json: { type: 'worktree_status', worktree: { exists: true, archived: false, branch: 'noyce/wt-demo', expected_branch: 'noyce/wt-demo' } } });
      if (body.type === 'worktree_archive') return route.fulfill({ json: { type: 'worktree_action_ack', ok: true, message: 'Archived worktree noyce/wt-demo.' } });
      return route.continue();
    });
    await openApp();
    if (name === 'phone') await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
    await page.locator('.chat-row').first().click();
    const overview = page.getByRole('complementary', { name: 'Overview' });
    const archive = overview.getByRole('button', { name: 'Archive worktree' });
    if (name === 'phone') await page.getByRole('button', { name: 'Show overview' }).click();
    await archive.click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Archive', exact: true }).click();
    await comesAndGoes(page, 'Archived worktree noyce/wt-demo.');
  });
}
