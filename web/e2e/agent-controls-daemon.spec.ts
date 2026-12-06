import { test, expect } from '@playwright/test';
import { startDaemon, type Daemon } from './daemon';

let daemon: Daemon;
test.beforeAll(async () => { daemon = await startDaemon({ noAgents: true }); });
test.afterAll(async () => { await daemon?.stop(); });

test('real daemon hides context controls for imported chats and refuses compaction without launching', async ({ page, request }) => {
  const headers = { Authorization: `Bearer ${daemon.token}` };
  const session = 'claude-code:11111111-1111-4111-8111-111111111111';
  const controls = await request.post(`${daemon.base}/api/v1/command`, { headers, data: { type: 'chat_controls', session_id: session } });
  expect(await controls.json()).toMatchObject({ type: 'chat_controls', compact: false });
  const compact = await request.post(`${daemon.base}/api/v1/command`, { headers, data: { type: 'chat_compact', session_id: session } });
  expect(await compact.json()).toMatchObject({ type: 'error' });
  const invalid = await request.post(`${daemon.base}/api/v1/command`, { headers, data: { type: 'chat_compact' } });
  expect(await invalid.json()).toMatchObject({ type: 'error' });
  const unauthenticated = await request.post(`${daemon.base}/api/v1/command`, { data: { type: 'chat_compact', session_id: session } });
  expect(unauthenticated.status()).toBe(401);
  await page.goto(daemon.consoleUrl);
  await expect(page.locator('.app')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Compact context', exact: true })).toHaveCount(0);
});
