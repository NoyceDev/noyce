// Every page of the console on a phone, with work in it: a page scrolls as one, what is opened has
// the page, and nothing is beside the screen or under a bar.
import { AxeBuilder, expect, test } from './fixtures';
import type { Page } from '@playwright/test';

test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 780 } });

const at = (minutes: number) => new Date(Date.now() + minutes * 60_000).toISOString();
const job = (n: number) => ({
  id: `job-${n}`, name: `Nightly check number ${n} of the whole workspace`, repo: '/work/some/long/path/to/sample-project', agent: ['claude-code', 'codex', 'antigravity'][n % 3], model: null,
  prompt: 'Run the tests. If any fail, find the cause and fix it, then summarise what you changed.\n'.repeat(6), trigger_kind: 'interval', repeat: 'daily', interval_minutes: 1440, time_of_day: '09:00',
  paused: n === 2, cancelled: false, next_run_at: at(300), last_run_at: at(-60),
});
const run = (n: number, status: string) => ({
  id: `run-${n}`, source: 'schedule', source_id: `job-${n}`, event_key: `e${n}`, name: `Nightly check number ${n} of the whole workspace`, repo: '/work/sample-project', agent: 'codex', prompt: 'Run the tests.',
  session_id: `s${n}`, status, created_at: at(-n * 20), updated_at: at(-n * 10), started_at: at(-n * 20), finished_at: null, error: null, output: 'All tests passed.',
});
const pull = (n: number) => ({
  provider: 'github', repo: 'acme/app', number: n, title: `Request ${n} with a title long enough to wrap on a narrow phone screen`, url: `https://github.com/acme/app/pull/${n}`, draft: false, author: 'ada', mine: false,
  review_requested: true, created_at: at(-9000), updated_at: at(-600), checks: 'failing', review: 'approved', conflicts: true, source_branch: `fix/${n}`, target_branch: 'main', fork: false,
  projects: [{ id: 'p1', name: 'shop', folder: '/work/shop', place: { kind: 'local' } }], chat_id: null,
});
const ANSWERS: Record<string, unknown> = {
  automation_jobs_list: { type: 'automation_jobs_list', jobs: [0, 1, 2, 3, 4, 5].map(job) },
  automation_runs_list: { type: 'automation_runs_list', runs: [run(1, 'awaiting_approval'), run(2, 'running'), run(3, 'completed')] },
  pull_requests: {
    type: 'pull_requests', reading: false, pull_requests: [1, 2, 3, 4, 5, 6].map(pull), machines: [], elsewhere: [], without: ['notes'],
    hosts: [{ id: 'd|github', provider: 'github', name: 'GitHub', host: 'github.com', profile: null, projects: 1, left_out: 0, reading: false, read_at: at(0), next_read_in: 40, error: null, unseen: [], asleep: [], more: [] }],
  },
};
const answer = (page: Page) => page.route(/\/api\/v1\/command$/, (route) => {
  const reply = ANSWERS[(route.request().postDataJSON() as { type?: string } | null)?.type ?? ''];
  return reply ? route.fulfill({ json: reply }) : route.fallback();
});

/** What a person cannot reach or read: a scroll area that is a strip, and controls past the side. */
const faults = (page: Page) => page.evaluate(() => {
  const name = (el: Element) => `${el.tagName.toLowerCase()}.${el.getAttribute('class') ?? ''}`;
  const wide = document.documentElement.clientWidth;
  return [...document.querySelectorAll('main, main *')].filter((el) => el.checkVisibility()).flatMap((el) => {
    const box = el.getBoundingClientRect();
    const style = getComputedStyle(el);
    const strip = /auto|scroll/.test(style.overflowY) && el.scrollHeight > el.clientHeight * 1.4 && el.clientHeight < 300 && !el.matches('textarea');
    const past = el.matches('button, a, input, select') && box.width > 0 && box.right > wide + 1 && !el.closest('.op-seg, .segmented, .table-scroll, .heat-scroll');
    return [...(strip ? [`${name(el)} shows ${el.clientHeight} of ${el.scrollHeight}`] : []), ...(past ? [`${name(el)} ends ${Math.round(box.right - wide)} past the screen`] : [])];
  });
});

for (const [width, height] of [[390, 780], [320, 568]] as const) {
  test(`every page scrolls as one and keeps its controls on the screen (${width}px)`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height });
    await page.addInitScript(() => localStorage.setItem('noyce-app-range', 'all'));
    await answer(page);
    await openApp();
    const pages: [string, string, string?][] = [
      ['insights', 'By agent'], ['automations', 'Nightly check number 0 of the whole workspace'],
      ['automations', 'Every run from your scheduled tasks', 'Runs'], ['automations', 'People ask a bot for work', 'Bots'],
      ['pulls', 'Request 1 with a title'], ['running', 'Running'], ['hosts', 'Hosts'],
    ];
    for (const [route, text, tab] of pages) {
      await page.evaluate((to) => { location.hash = `#/${to}`; }, route);
      if (tab) await page.getByRole('tab', { name: tab }).click();
      await expect(page.locator('main').getByText(text).first()).toBeVisible();
      await expect(page.locator('main .sk-wrap')).toHaveCount(0);
      expect(await faults(page), `${route} ${tab ?? ''}`).toEqual([]);
      expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), route).toBeLessThanOrEqual(0);
    }
  });

  test(`a scheduled task opens on the whole page, and so does its form (${width}px)`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height });
    await answer(page);
    await openApp('#/automations');
    const details = page.getByRole('complementary', { name: 'Task details' });
    const third = page.getByRole('button', { name: 'Nightly check number 3 of the whole workspace', exact: true });
    await expect(third).toBeAttached();
    await expect(details).toBeHidden();

    await third.click();
    await expect(details.getByText('Execution scope')).toBeAttached();
    await expect(details.getByText('Prompt', { exact: true })).toBeInViewport();
    await expect(third).toBeHidden();
    expect((await details.boundingBox())!.height).toBeGreaterThan(height * 0.6);
    const back = details.getByRole('button', { name: 'Back to the list' });
    await expect(back).toBeFocused();
    await expect(page.locator('[data-back]:visible').last()).toHaveAccessibleName('Back to the list');
    expect((await new AxeBuilder({ page }).include('main').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);

    await back.click();
    await expect(details).toBeHidden();
    await expect(third).toBeFocused();
    await expect(third).toBeInViewport();

    await page.getByRole('button', { name: 'New task' }).click();
    await expect(page.getByRole('heading', { name: 'New scheduled task' })).toBeInViewport();
    await expect(page.getByLabel('Task name')).toBeInViewport();
    await expect(page.locator('[data-back]:visible').last()).toHaveText('Cancel');
  });
}

test('the panes of a chat fill the screen under Back to chat', async ({ page, openApp }) => {
  await openApp();
  await page.locator('.chat-row').first().click();
  const panes: [string, string][] = [['Agent terminal', '.term-pane'], ['Workers', '.wk-pane'], ['Agent graph', '.ag-pane'], ['Device', '.device-pane']];
  for (const [name, pane] of panes) {
    await page.getByRole('button', { name: 'Show overview' }).click();
    await page.locator('.overview').getByRole('button', { name: new RegExp(`^${name}`) }).first().click();
    const bar = page.getByRole('navigation', { name: 'Tool navigation' });
    await expect(bar).toBeVisible();
    await expect(page.locator(pane)).toBeVisible();
    await expect.poll(async () => {
      const [top, box] = [await bar.boundingBox(), await page.locator(pane).boundingBox()];
      return { gap: Math.round(box!.y - top!.y - top!.height), left: Math.round(780 - box!.y - box!.height) };
    }, { message: name }).toEqual({ gap: 0, left: 0 });
  }
  await expect(page.locator('.device-pane').getByRole('tab', { name: 'Android' })).toBeInViewport();
});
