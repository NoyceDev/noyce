import { expect, test } from './fixtures';

const MOCK_FEED = {
  items: [
    {
      id: 'appr-1',
      kind: 'approval_waiting',
      timestamp: '2026-12-02T12:00:00Z',
      agent: 'claude-code',
      session_id: 's1',
      session_title: 'Refactor auth',
      worktree: 'feat/auth-refactor',
      project: 'sample-project',
      summary: 'Run cargo test in workspace',
      target: 'chat',
      needs_attention: true,
      attention: {
        what: 'Run cargo test in workspace',
        why: 'Tool `bash` requires your permission before running.',
        next_step: 'Open the chat to allow once or deny this request.',
      },
    },
    {
      id: 'evt-2',
      kind: 'files_changed',
      timestamp: '2026-12-02T11:30:00Z',
      agent: 'codex',
      session_id: 's2',
      session_title: 'Fix CSS tokens',
      worktree: 'fix/tokens',
      project: 'sample-project',
      summary: 'Updated 3 files in fix/tokens',
      files_changed: 3,
      target: 'diff',
      needs_attention: false,
    },
  ],
  total: 2,
  page: 1,
  limit: 30,
  has_more: false,
  worktrees: ['feat/auth-refactor', 'fix/tokens'],
  agents: ['claude-code', 'codex'],
};

test('desktop: a long session title truncates inside the pane instead of widening the page', async ({ page, openApp }) => {
  const long = 'Session number 1 with a fairly long title that should truncate nicely inside the pane';
  await page.route(/\/api\/v1\/activity\/feed/, async (route) => route.fulfill({ json: { ...MOCK_FEED, items: MOCK_FEED.items.map((i) => ({ ...i, session_title: long })) } }));
  await openApp();
  await page.getByTestId('activity-toggle').click();
  const title = page.getByTestId('activity-pane').locator('.activity-item-title').first();
  await expect(title).toHaveText(long);
  expect(await title.evaluate((el) => el.scrollWidth > el.clientWidth && getComputedStyle(el).textOverflow === 'ellipsis')).toBe(true);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test('desktop: activity pane opens, highlights needs-attention items, and filters', async ({ page, openApp }) => {
  await page.route(/\/api\/v1\/activity\/feed/, async (route) => {
    const url = new URL(route.request().url());
    const needsOnly = url.searchParams.get('needs_attention') === 'true';
    const items = needsOnly ? MOCK_FEED.items.filter((i) => i.needs_attention) : MOCK_FEED.items;
    await route.fulfill({ json: { ...MOCK_FEED, items, total: items.length } });
  });

  await openApp();
  await page.getByTestId('activity-toggle').click();
  const pane = page.getByTestId('activity-pane');
  await expect(pane).toBeVisible();
  await expect(pane.getByText('Refactor auth')).toBeVisible();
  await expect(pane.getByText('What:')).toBeVisible();
  await expect(pane.getByText('Why:')).toBeVisible();
  await expect(pane.getByText('Next step:')).toBeVisible();
  await expect(pane.getByText('3 edits')).toBeVisible();

  await pane.getByRole('button', { name: 'Needs attention only' }).click();
  await expect(pane.getByText('Refactor auth')).toBeVisible();
  await expect(pane.getByText('Fix CSS tokens')).toHaveCount(0);
});

test('phone (390px): activity opens as a full-screen sheet and closes cleanly', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route(/\/api\/v1\/activity\/feed/, async (route) => {
    await route.fulfill({ json: MOCK_FEED });
  });

  await openApp();
  await page.getByTestId('activity-toggle').click();
  const pane = page.getByTestId('activity-pane');
  await expect(pane).toBeVisible();
  const box = await pane.boundingBox();
  expect(box).not.toBeNull();
  expect(box!.width).toBeGreaterThanOrEqual(380);
  expect(box!.height).toBeGreaterThanOrEqual(800);

  await pane.getByRole('button', { name: 'Close activity' }).click();
  await expect(pane).toHaveCount(0);
});

test('desktop: error shows what/why/recovery and Retry recovers', async ({ page, openApp }) => {
  let calls = 0;
  await page.route(/\/api\/v1\/activity\/feed/, async (route) => {
    calls += 1;
    if (calls <= 1) await route.fulfill({ status: 500, body: 'boom' });
    else await route.fulfill({ json: MOCK_FEED });
  });
  await openApp();
  await page.getByTestId('activity-toggle').click();
  const pane = page.getByTestId('activity-pane');
  await expect(pane.getByText(/Could not load the activity feed/)).toBeVisible();
  await expect(pane.getByText('select Retry')).toBeVisible();
  await pane.getByRole('button', { name: 'Retry' }).click();
  await expect(pane.getByText('Refactor auth')).toBeVisible();
  await expect(pane.getByText(/Could not load the activity feed/)).toHaveCount(0);
});

test('desktop: empty feed explains itself and Load older appends a page', async ({ page, openApp }) => {
  await page.route(/\/api\/v1\/activity\/feed/, async (route) => {
    const url = new URL(route.request().url());
    if (url.searchParams.get('needs_attention') === 'true') {
      await route.fulfill({ json: { ...MOCK_FEED, items: [], total: 0 } });
      return;
    }
    const pageNo = Number(url.searchParams.get('page') || '1');
    const items = [pageNo === 1 ? MOCK_FEED.items[0] : MOCK_FEED.items[1]];
    await route.fulfill({ json: { ...MOCK_FEED, items, page: pageNo, has_more: pageNo === 1 } });
  });
  await openApp();
  await page.getByTestId('activity-toggle').click();
  const pane = page.getByTestId('activity-pane');
  await expect(pane.getByText('Refactor auth')).toBeVisible();
  await pane.getByRole('button', { name: 'Load older activity' }).click();
  await expect(pane.getByText('Fix CSS tokens')).toBeVisible();
  await expect(pane.getByText('Refactor auth')).toBeVisible();
  await pane.getByRole('button', { name: 'Needs attention only' }).click();
  await expect(pane.getByText('Nothing is waiting for your approval')).toBeVisible();
});

test('desktop: clicking an item opens its chat', async ({ page, openApp }) => {
  await page.route(/\/api\/v1\/activity\/feed/, async (route) => route.fulfill({ json: MOCK_FEED }));
  await openApp();
  await page.getByTestId('activity-toggle').click();
  const pane = page.getByTestId('activity-pane');
  await pane.getByRole('button', { name: /Refactor auth/ }).click();
  await expect(page).toHaveURL(/s1/);
});
