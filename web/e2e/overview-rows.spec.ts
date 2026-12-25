// Every Overview row ends in the same place, whatever its status says.
import { expect, test } from './fixtures';

const statuses = {
  'no pull request': null,
  'a pull request with a long status': { number: 1234567, url: 'https://github.com/acme/widget/pull/1234567', state: 'OPEN', title: 'Add widgets', base_branch: 'main' },
};

for (const [what, existing] of Object.entries(statuses)) {
  for (const [width, text] of [[230, 1], [320, 1], [620, 1], [320, 1.5]] as const) {
    test(`with ${what} the arrows line up in an Overview ${width}px wide at text size ${text}`, async ({ page, openApp }) => {
      await page.route('**/api/v1/command', (route) => {
        const body = route.request().postDataJSON?.() ?? {};
        if (body.type === 'session_changes') return route.fulfill({ json: { type: 'session_changes', diff: '', files: [], git_branch: { name: 'feat/x', upstream: 'origin/feat/x', ahead: 0, behind: 0 }, has_origin: true } });
        if (body.type === 'git_pr_status') return route.fulfill({ json: { type: 'git_pr_status', pr: { forge: 'github', branch: 'feat/x', remote: 'git@github.com:acme/widget.git', dirty: false, approvals: null, gh_error: null, reviews: [], checks: [{ name: 'test', status: 'COMPLETED', conclusion: 'FAILURE' }, { name: 'lint', status: 'IN_PROGRESS', conclusion: '' }], existing_pr: existing } } });
        return route.continue();
      });
      await openApp();
      await page.locator('.chat-row').first().click();
      const overview = page.getByRole('complementary', { name: 'Overview' });
      const show = page.getByRole('button', { name: /^Show overview$/i });
      await expect(overview.or(show).first()).toBeVisible();
      if (!await overview.isVisible()) await show.click();
      const row = overview.locator('.pr-ov-row');
      await expect(row).toBeVisible();
      if (existing) await expect(row).toContainText('1234567');
      await page.addStyleTag({ content: `:root { --text-scale: ${text} !important; } .overview { width: ${width}px !important; min-width: ${width}px !important; max-width: none !important; }` });
      const ends = await overview.evaluate((el) => [...el.querySelectorAll('.ov-row')].flatMap((it) => {
        const last = it.lastElementChild!;
        if (last.tagName.toLowerCase() !== 'svg' || last === it.firstElementChild) return [];
        const row = it.getBoundingClientRect();
        return [{ row: it.textContent, gap: Math.round(row.right - last.getBoundingClientRect().right), right: Math.round(last.getBoundingClientRect().right), over: it.scrollWidth - it.clientWidth }];
      }));
      expect(ends.length).toBeGreaterThan(4);
      expect(new Set(ends.map((it) => it.right)).size, JSON.stringify(ends)).toBe(1);
      expect(ends.filter((it) => it.over > 0)).toEqual([]);
    });
  }
}
