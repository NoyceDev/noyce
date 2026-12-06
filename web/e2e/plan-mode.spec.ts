import { test, expect } from './fixtures';

test('plan mode toggle shows only for an agent that offers it and switches it', async ({ page, openApp }) => {
  let on: boolean | null = null;
  const sent: unknown[] = [];
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const s of body.sessions || []) s.managed = true;
    return route.fulfill({ response, json: body });
  });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'setup') {
      return route.fulfill({ json: { type: 'setup', session_id: body.session_id, blocker: null, agent: 'Codex', folder: '', busy: false, plan_mode: on === null ? null : { on } } });
    }
    if (body.type === 'plan_mode') {
      sent.push(body);
      on = body.on;
      return route.fulfill({ json: { type: 'plan_mode_ack', session_id: body.session_id, on: body.on } });
    }
    return route.fallback();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  // An agent with no plan mode gets no toggle.
  await expect(page.getByRole('button', { name: /Plan mode/ })).toHaveCount(0);
  on = false;
  await page.reload();
  const toggle = page.getByRole('button', { name: /Plan mode/ });
  await expect(toggle).toHaveAttribute('aria-pressed', 'false');
  await toggle.click();
  await expect.poll(() => sent).toHaveLength(1);
  expect(sent[0]).toMatchObject({ type: 'plan_mode', on: true });
  await expect(toggle).toHaveAttribute('aria-pressed', 'true');
  await expect(toggle).toHaveText(/Plan mode on/);
});
