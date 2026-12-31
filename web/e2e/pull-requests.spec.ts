import { AxeBuilder, expect, setTheme, test } from './fixtures';

// Start a chat needs the new chat's message box, which a computer without an agent does not show.
test.use({ claudeInstalled: true });

// The Pull requests page: every project's open ones in one list. The hosts are answered here, so
// nothing leaves the computer.

const row = (number: number, more: Record<string, unknown> = {}) => ({
  provider: 'github', repo: 'acme/app', number, title: `Request ${number} with a title long enough to wrap on a narrow phone screen`, url: `https://github.com/acme/app/pull/${number}`, draft: false, author: 'ada', mine: false, review_requested: false,
  created_at: '2026-12-01T10:00:00Z', updated_at: '2026-12-10T10:00:00Z', checks: 'passing', review: 'none', conflicts: false, source_branch: `fix/${number}`, target_branch: 'main', fork: false,
  projects: [{ id: 'p1', name: 'shop', folder: '/work/shop', place: { kind: 'local' } }], chat_id: null, ...more,
});
const host = (more: Record<string, unknown> = {}) => ({ id: 'd|github', provider: 'github', name: 'GitHub', host: 'github.com', profile: null, projects: 1, left_out: 0, reading: false, read_at: new Date().toISOString(), next_read_in: 40, error: null, unseen: [], asleep: [], more: [], ...more });
const reply = (more: Record<string, unknown> = {}) => ({ type: 'pull_requests', reading: false, pull_requests: [], hosts: [host()], machines: [], elsewhere: [], without: [], ...more });

const FULL = reply({
  pull_requests: [
    row(1, { mine: true, review: 'approved' }),
    row(2, { review_requested: true, checks: 'failing', conflicts: true }),
    row(3, { provider: 'gitlab', repo: 'group/site', url: 'https://gitlab.com/group/site/-/merge_requests/3', checks: 'unknown', conflicts: null, projects: [{ id: 'p2', name: 'site', folder: '/work/site', place: { kind: 'local' } }] }),
  ],
  hosts: [host(), host({ id: 'd|bitbucket', provider: 'bitbucket', name: 'Bitbucket', host: 'bitbucket.org', read_at: null, error: { code: 'sign_in', message: 'Noyce is not signed in to Bitbucket.' } })],
});

type Body = Record<string, unknown>;
async function answer(page: import('@playwright/test').Page, list: (asked: Body[]) => unknown) {
  const asked: Body[] = [];
  const other: Body[] = [];
  await page.route(/\/api\/v1\/command/, async (route) => {
    const body = route.request().postDataJSON() as Body | null;
    if (body?.type === 'pull_requests') { asked.push(body); return route.fulfill({ json: list(asked) }); }
    if (body) other.push(body);
    return route.fallback();
  });
  return { asked, other };
}
const open = (page: import('@playwright/test').Page) => page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Pull requests', exact: true }).click();

test('one list for every host, with filters, and a missing sign-in beside it', async ({ page, openApp }) => {
  // Kept rows show while the hosts are read, then the read ones.
  const { asked } = await answer(page, (all) => (all.length === 1 ? reply({ reading: true, pull_requests: [row(9)] }) : FULL));
  await openApp();
  await open(page);
  const rows = page.locator('.pulls-list > li');
  await expect(rows).toHaveCount(1);
  await expect(page.getByText('Reading...')).toBeVisible();
  await expect(rows).toHaveCount(3);

  const whose = page.getByRole('group', { name: 'Whose' });
  await whose.getByRole('button', { name: /^Yours/ }).click();
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText('Approved');
  await whose.getByRole('button', { name: /^Your review/ }).click();
  await expect(rows).toContainText('Checks fail');
  await expect(rows).toContainText('Conflicts');
  await whose.getByRole('button', { name: /^From chats/ }).click();
  await expect(page.getByText('No pull requests match')).toBeVisible();
  await page.getByRole('button', { name: 'Clear filters' }).click();
  await page.getByRole('searchbox', { name: 'Search pull requests' }).fill('group/site');
  await expect(rows).toHaveCount(1);
  await expect(rows.getByRole('link').first()).toHaveAttribute('href', 'https://gitlab.com/group/site/-/merge_requests/3');
  await expect(rows).toContainText('Checks not read');

  // It asked twice and waits a minute now; Refresh asks at once and says when a read is possible.
  expect(asked).toHaveLength(2);
  await page.getByRole('button', { name: 'Refresh pull requests' }).click();
  await expect(page.getByText('The next read is possible in 40 seconds.')).toBeVisible();
  expect(asked.at(-1)).toMatchObject({ refresh: true });

  await expect(page.getByText('Noyce is not signed in to Bitbucket.')).toBeVisible();
  await page.getByRole('button', { name: 'Bitbucket settings' }).click();
  await expect(page.getByRole('dialog').getByRole('heading', { name: 'Bitbucket' }).first()).toBeVisible();
});

test('what is missing can be closed: it stays closed, and something new still shows', async ({ page, openApp }) => {
  let json = reply({ pull_requests: [row(1)], hosts: [host({ unseen: ['acme/secret'] })], without: ['notes'] });
  await answer(page, () => json);
  await openApp();
  await open(page);
  const missing = page.getByRole('list', { name: 'Not shown' });
  await expect(missing.getByRole('listitem')).toHaveCount(2);
  await page.getByRole('button', { name: 'Close these notices' }).click();
  await expect(missing).toHaveCount(0);
  // One more folder without an address is no news.
  json = reply({ pull_requests: [row(1)], hosts: [host({ unseen: ['acme/secret'] })], without: ['notes', 'more'] });
  await page.reload();
  await expect(page.locator('.pulls-list > li')).toHaveCount(1);
  await expect(missing).toHaveCount(0);
  const refresh = page.getByRole('button', { name: 'Refresh pull requests' });
  const lost = { error: { code: 'sign_in', message: 'Noyce is not signed in to GitHub.' } };
  json = reply({ pull_requests: [row(1)], hosts: [host({ unseen: ['acme/secret'], ...lost })], without: ['notes'] });
  await refresh.click();
  await expect(missing.getByRole('listitem')).toHaveText([/not signed in to GitHub/]);
  // Closed, solved and back again: that is new.
  await page.getByRole('button', { name: 'Close these notices' }).click();
  await expect(missing).toHaveCount(0);
  json = reply({ pull_requests: [row(1)] });
  await refresh.click();
  await expect(page.getByText('The next read is possible')).toBeVisible();
  json = reply({ pull_requests: [row(1)], hosts: [host(lost)] });
  await refresh.click();
  await expect(missing.getByRole('listitem')).toHaveText([/not signed in to GitHub/]);
  // Without a pull request to show, the lines are the page.
  json = reply({ hosts: [host({ read_at: null, ...lost })] });
  await refresh.click();
  await expect(page.locator('.pulls-list > li')).toHaveCount(0);
  await expect(missing).toBeVisible();
  await expect(page.getByRole('button', { name: 'Close these notices' })).toHaveCount(0);
});

test('Start a chat opens New chat in the project with the first message, on its own worktree', async ({ page, openApp }) => {
  await answer(page, () => FULL);
  await openApp();
  await open(page);
  await page.getByRole('button', { name: 'Start a chat on acme/app #1' }).click();
  const box = page.locator('.composer textarea');
  await expect(box).toHaveValue(/pull request #1 of acme\/app/);
  await expect(box).toHaveValue(/fix\/1/);
  await expect(page.getByText('Isolate in worktree').first()).toBeVisible();
  // Another one replaces the text that was not sent.
  await open(page);
  await page.getByRole('button', { name: 'Start a chat on acme/app #2' }).click();
  await expect(box).toHaveValue(/#2/);
  await expect(box).not.toHaveValue(/#1 /);
});

test('a pull request from a chat opens the chat and its tab', async ({ page, openApp }) => {
  let chat = '';
  await answer(page, () => reply({ pull_requests: [row(5, { chat_id: chat })] }));
  await openApp();
  await page.locator('.sidebar .chat-row').first().click();
  await expect(page).toHaveURL(/#\/chat\//);
  chat = decodeURIComponent(page.url().split('#/chat/')[1]);
  await open(page);
  await page.getByRole('button', { name: 'Open acme/app #5 in a tab of its chat' }).click();
  await expect(page).toHaveURL(/#\/chat\//);
  await expect(page.getByRole('tab', { name: /5/ }).or(page.locator('[data-pane="pr:5"]')).first()).toBeVisible();
});

test('says what is wrong instead of an empty list', async ({ page, openApp }) => {
  let json: unknown = { type: 'error', message: 'Could not read your projects. Try again.' };
  await answer(page, () => json);
  await openApp();
  await open(page);
  await expect(page.getByRole('alert')).toContainText('Could not read your projects');
  json = reply();
  await page.getByRole('button', { name: 'Retry loading your pull requests' }).click();
  await expect(page.getByText('No open pull requests')).toBeVisible();
  json = reply({ hosts: [host({ read_at: null, error: { code: 'unreachable', message: 'Noyce could not reach GitHub.' } })] });
  await page.getByRole('button', { name: 'Refresh pull requests' }).click();
  await expect(page.getByText('Noyce could not reach GitHub.')).toBeVisible();
  await expect(page.getByText('No open pull requests')).toHaveCount(0);
});

for (const theme of ['light', 'dark'] as const) {
  test(`fits a 320 px phone and passes the accessibility check, ${theme}`, async ({ page, openApp }) => {
    await page.setViewportSize({ width: 320, height: 700 });
    await answer(page, () => FULL);
    await openApp();
    await setTheme(page, theme);
    await page.evaluate(() => { window.location.hash = '#/pulls'; });
    await expect(page.locator('.pulls-list > li')).toHaveCount(3);
    // The page fades in: colours are read once it is there.
    await page.locator('.pulls-page').evaluate(async (el) => { for (let at: Element | null = el; at; at = at.parentElement) await Promise.all(at.getAnimations().map((it) => it.finished)); });
    if (process.env.PULLS_SHOTS) for (const [width, height] of [[1280, 800], [320, 1500], [320, 700]] as const) {
      await page.setViewportSize({ width, height });
      await page.screenshot({ path: `${process.env.PULLS_SHOTS}/pulls-${theme}-${width}-${height}.png` });
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
    expect(await page.locator('.pulls-page').evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
    for (const button of await page.locator('.pulls-page button').all()) expect((await button.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    const { violations } = await new AxeBuilder({ page }).include('.pulls-page').analyze();
    expect(violations).toEqual([]);
  });
}
