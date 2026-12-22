// Jake's introduction: an example night that follows each choice. Nothing is watched, started or
// trusted by it before the person says so.
import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { expect, setTheme, test } from './fixtures';

let daemon: Daemon;
test.beforeEach(async () => { daemon = await startDaemon({ noAgents: true }); });
test.afterEach(async () => { await daemon.stop(); });

const settings = async () => {
  const reply = await fetch(`${daemon.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake', op: 'state' }) });
  return (await reply.json() as { settings: { met: boolean; enabled: boolean; sources: string[]; trusted: object; agent_order: string[]; claude_for: unknown[] } }).settings;
};

const open = async (page: Page) => {
  const agent = (id: string, name: string) => ({ agent: id, name, installed: true, models: [] });
  await page.route('**/api/v1/model-catalog*', (route) => route.fulfill({ json: { providers: [agent('codex', 'Codex'), agent('antigravity', 'Antigravity'), agent('claude', 'Claude Code')], agent_found: true } }));
  await page.goto(`${daemon.consoleUrl}#jake`);
  await expect(page.getByRole('heading', { name: 'Hi, I\u2019m Jake.' })).toBeVisible();
};
const next = (page: Page) => page.getByRole('button', { name: 'Next' }).click();
const now = (page: Page) => page.locator('.meet-now');

test('the night follows each choice, and he starts with the last button only', async ({ page }) => {
  await open(page);
  // The night can be walked through by hand.
  const time = page.getByRole('slider', { name: 'Time of the night' });
  await time.focus();
  await page.keyboard.press('End');
  await expect(now(page)).toContainText('Good morning');
  await expect(time).toHaveAttribute('aria-valuetext', /8:00 AM/);
  await page.getByRole('button', { name: 'Let\u2019s go' }).click();

  const github = page.getByRole('switch', { name: /GitHub/ });
  await expect(github).toHaveAttribute('aria-checked', 'false');
  await github.click();
  await expect(now(page)).toContainText('I keep an eye on GitHub');
  await next(page);

  // Claude Code only when the person says so; an unread limit is no number.
  await expect(now(page)).toContainText('Codex fixes it');
  await expect(page.locator('.meet-agents')).toContainText('Limit not known. I start anyway.');
  await page.getByRole('button', { name: 'Ask Antigravity first' }).click();
  await expect(now(page)).toContainText('Antigravity fixes it');
  expect((await settings()).claude_for).toEqual([]);
  await next(page);

  await expect(now(page)).toContainText('I send nothing before you have seen it');
  const send = page.getByRole('switch', { name: /Open pull requests/ });
  await send.click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Cancel' }).click();
  await expect(send).toHaveAttribute('aria-checked', 'false');
  await send.click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Trust Jake' }).click();
  await expect(now(page)).toContainText('I open the pull request');
  await next(page);

  await expect(page.locator('.meet-sum')).toContainText('I watch GitHub.');
  const before = await settings();
  expect([before.enabled, before.met]).toEqual([false, false]);
  await page.getByRole('button', { name: 'Turn Jake on' }).click();
  await expect(page.getByRole('log', { name: 'Messages' })).toContainText('watching GitHub from now on');
  const after = await settings();
  expect([after.enabled, after.met, after.agent_order[0]]).toEqual([true, true, 'antigravity']);
});

test('it goes on where the person left, and skipping leaves him off', async ({ page }) => {
  await open(page);
  await page.getByRole('button', { name: 'Let\u2019s go' }).click();
  await page.getByRole('switch', { name: /GitHub/ }).click();
  await next(page);
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Who should do the work?' })).toBeVisible();
  await page.locator('.meet-foot').getByRole('button', { name: 'Back' }).click();
  await expect(page.getByRole('switch', { name: /GitHub/ })).toHaveAttribute('aria-checked', 'true');
  await page.getByRole('button', { name: 'Not now' }).click();
  await expect(page.getByRole('log', { name: 'Messages' })).toContainText('Text me anything');
  expect((await settings()).enabled).toBe(false);
  // Shown again from his settings, with what was chosen.
  await page.locator('.jake-who').click();
  await page.getByRole('button', { name: /Jake.s settings/ }).click();
  await page.getByRole('button', { name: 'Show', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Hi, I\u2019m Jake.' })).toBeVisible();
});

for (const theme of ['dark', 'light']) {
  test(`every step fits every width and passes the accessibility checks (${theme})`, async ({ page }) => {
    test.setTimeout(120_000);
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await open(page);
    await setTheme(page, theme);
    const sizes = [[320, 640], [390, 844], [600, 900], [768, 1024], [844, 390], [1024, 768], [1440, 900], [1920, 1080], [2560, 1440]] as const;
    for (const [i, step] of ['meet', 'watch', 'agents', 'ask', 'ready'].entries()) {
      if (i) await page.getByRole('button', { name: i === 1 ? 'Let\u2019s go' : 'Next' }).click();
      for (const [width, height] of sizes) {
        await page.setViewportSize({ width, height });
        const wide = await page.locator('.meet, .meet *').evaluateAll((all) => all.filter((el) => { const r = el.getBoundingClientRect(); return r.width > 0 && !el.matches('i') && (r.right > innerWidth + 1 || r.left < -1); }).map((el) => el.className));
        expect(wide, `${step} at ${width}`).toEqual([]);
        await expect(page.locator('.meet-foot .primary'), `${step} at ${width}`).toBeInViewport({ ratio: 1 });
        await expect(now(page), `${step} at ${width}`).toBeInViewport({ ratio: 1 });
        if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/meet-${theme}-${i}-${width}.png` });
      }
      await page.setViewportSize({ width: 390, height: 844 });
      const found = await new AxeBuilder({ page }).include('.meet').analyze();
      expect(found.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`), step).toEqual([]);
    }
  });
}

test('setup ends with an offer to meet him', async ({ page }) => {
  await daemon.stop();
  daemon = await startDaemon({ noAgents: true, setup: 'fresh' });
  await page.goto(daemon.consoleUrl);
  const setup = page.getByRole('dialog', { name: 'Set up Noyce' });
  for (const width of [320, 390, 768, 1440]) {
    await page.setViewportSize({ width, height: 844 });
    await expect(setup).toBeVisible();
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/setup-0-${width}.png` });
  }
  await page.setViewportSize({ width: 390, height: 844 });
  await setup.getByRole('button', { name: 'Skip' }).click();
  await setup.getByRole('button', { name: 'Skip' }).click();
  const meet = setup.getByRole('button', { name: 'Meet Jake' });
  await meet.scrollIntoViewIfNeeded();
  if (process.env.JAKE_SHOTS) { await page.waitForTimeout(1200); await page.screenshot({ path: `${process.env.JAKE_SHOTS}/setup-2-390.png` }); }
  const found = await new AxeBuilder({ page }).include('.modal.setup').analyze();
  expect(found.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual([]);
  await meet.click();
  await expect(page.getByRole('heading', { name: 'Hi, I\u2019m Jake.' })).toBeVisible();
});
