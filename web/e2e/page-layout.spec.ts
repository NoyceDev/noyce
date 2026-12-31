// Every page keeps its buttons in sight and its text readable, from a wide window to a phone.
import type { Page } from '@playwright/test';
import { AxeBuilder, expect, setTheme, test } from './fixtures';

const LONG = 'with a title long enough to need trimming in any list';
const at = (minutes: number) => new Date(Date.now() + minutes * 60_000).toISOString();
const job = (n: number) => ({ id: `job-${n}`, name: `Nightly check ${n} ${LONG}`, repo: '/work/some/long/path/to/sample-project', agent: 'claude-code', model: null, prompt: 'Run the tests.', interval_minutes: 1440, schedule: { mode: 'daily', hour: 9, minute: 0 }, trigger_kind: 'interval', next_run_at: at(60), paused: n === 2, created_at: at(-9000), approval_required: false, last_skip: null });
const run = { id: 'run-1', source: 'job', source_id: 'job-1', event_key: 'e1', name: `Nightly check 1 ${LONG}`, repo: '/work/sample-project', agent: 'claude-code', status: 'awaiting_approval', created_at: at(-5), updated_at: at(-5), finished_at: null };
const pull = (n: number) => ({ provider: 'github', repo: 'acme/app', number: n, title: `Request ${n} ${LONG}`, url: `https://github.com/acme/app/pull/${n}`, draft: n === 2, author: 'ada', mine: n === 1, review_requested: n === 3, created_at: at(-900), updated_at: at(-600), checks: 'passing', review: 'waiting', conflicts: false, source_branch: `fix/${n}`, target_branch: 'main', fork: false, projects: [], chat_id: null });
const ANSWERS: Record<string, unknown> = {
  automation_jobs_list: { type: 'automation_jobs_list', jobs: [1, 2, 3].map(job) },
  automation_runs_list: { type: 'automation_runs_list', runs: [run] },
  pull_requests: { type: 'pull_requests', reading: false, machines: [], elsewhere: [], without: [], pull_requests: [1, 2, 3].map(pull), hosts: [{ id: 'd|github', provider: 'github', name: 'GitHub', host: 'github.com', profile: null, projects: 1, left_out: 0, reading: false, read_at: at(-1), next_read_in: 40, error: null, unseen: [], asleep: [], more: [] }] },
};
const answer = (page: Page) => page.route('**/api/v1/command', (route) => {
  const known = ANSWERS[(route.request().postDataJSON() as { type: string }).type];
  return known ? route.fulfill({ json: known }) : route.fallback();
});

for (const [width, height] of [[1440, 900], [1180, 800], [820, 1100], [390, 844]]) {
  test(`the controls of every page are in sight at ${width}px`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height });
    await answer(page);
    await openApp('#/automations');
    const edit = page.getByRole('button', { name: /^Edit Nightly check 1/ });
    await expect(edit).toBeVisible();
    const list = (await page.locator('.op-auto-left').boundingBox())!;
    const box = (await edit.boundingBox())!;
    expect(box.x + box.width, 'the last button of a task is inside the list').toBeLessThanOrEqual(list.x + list.width);

    for (const [route, title] of [['pulls', 'Pull requests'], ['tasks', 'Tasks'], ['running', 'Running'], ['insights', 'Insights']]) {
      await page.evaluate((hash) => { window.location.hash = `#/${hash}`; }, route);
      const heading = page.getByRole('heading', { name: title, level: 1 });
      await expect(heading).toBeVisible();
      const refresh = page.locator('.op-toolbar > .btn.icon-only').first();
      const [a, b] = [(await heading.boundingBox())!, (await refresh.boundingBox())!];
      expect(Math.abs(a.y + a.height / 2 - b.y - b.height / 2), `${title}: Refresh is beside the title`).toBeLessThan(12);
    }
  });
}

test('Automations and Pull requests can be read in the light theme', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await answer(page);
  await openApp('#/automations');
  await setTheme(page, 'light');
  for (const [route, seen] of [['automations', 'Nightly check 2'], ['pulls', 'Request 2']]) {
    await page.evaluate((hash) => { window.location.hash = `#/${hash}`; }, route);
    await expect(page.getByText(seen).first()).toBeVisible();
    const found = await new AxeBuilder({ page }).include('main').withRules(['color-contrast']).analyze();
    expect(found.violations.flatMap((v) => v.nodes.map((n) => n.target.join(' '))), route).toEqual([]);
  }
});

test('the settings list shows the page that is open', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1200, height: 560 });
  await openApp('#/settings/about');
  await expect(page.locator('#settings-title')).toHaveText('About');
  const nav = page.getByRole('navigation', { name: 'Settings sections' });
  await expect(nav.getByRole('button', { name: 'About', exact: true })).toBeInViewport();
  await expect(nav.getByText('Insights & spend')).toBeHidden();
});
