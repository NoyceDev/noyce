import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import type { Page, Route } from '@playwright/test';
import { test, expect } from './fixtures';

// Settings > Report a problem: opened from the footer icon, opt-in attachments with a preview of the
// exact text, a draft that survives a failed send, and a success message that says where replies go.
// The daemon answers for real; only the call that would reach noyce.dev is replaced.

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

const DIAG = {
  version: '2.0.0',
  log_files: 1,
  logs: '===== daemon.log =====\nstarted on 127.0.0.1\nAuthorization: [redacted]',
  device_details: 'Noyce version: 2.0.0\nOperating system: linux\nArchitecture: x86_64\n\nAgents:\n  claude: not installed',
};

async function mockDiagnostics(page: Page) {
  await page.route('**/api/v1/support/diagnostics**', (route) => route.fulfill({ json: DIAG }));
}

/** Records each report the app sends and answers with `answer`. */
async function mockReport(page: Page, answer: (n: number) => { status: number; json: unknown }) {
  const sent: Record<string, unknown>[] = [];
  await page.route('**/api/v1/support/report', async (route: Route) => {
    sent.push(route.request().postDataJSON());
    const { status, json } = answer(sent.length);
    await route.fulfill({ status, json });
  });
  return sent;
}

async function openSection(page: Page) {
  await page.getByRole('contentinfo', { name: 'Status' }).getByRole('button', { name: 'Report a problem' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Report a problem' })).toBeVisible();
}

test('the footer icon opens Settings on Report a problem, with its own tooltip', async ({ page, openApp }) => {
  await openApp();
  const bar = page.getByRole('contentinfo', { name: 'Status' });
  const button = bar.getByRole('button', { name: 'Report a problem' });
  await button.focus();
  await expect(bar.getByRole('tooltip')).toHaveText('Report a problem');
  await button.press('Enter');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { level: 1, name: 'Report a problem' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Report a problem' })).toHaveAttribute('aria-current', 'page');
  // Both opt-ins start off, and the kind is a styled choice with Bug selected.
  await expect(dialog.getByRole('checkbox', { name: 'Include Noyce logs' })).not.toBeChecked();
  await expect(dialog.getByRole('checkbox', { name: 'Include device details' })).not.toBeChecked();
  await expect(dialog.getByRole('radio', { name: 'Bug' })).toHaveAttribute('aria-checked', 'true');
  // The settings-row input style once stretched these boxes into full-width bars (issue #581).
  for (const name of ['Include Noyce logs', 'Include device details']) {
    const box = await dialog.getByRole('checkbox', { name }).boundingBox();
    expect(box && box.width, `${name} checkbox width`).toBeLessThanOrEqual(24);
  }
});

test('with both boxes off only the description and kind are sent, then success says where replies go', async ({ page, openApp }) => {
  await mockDiagnostics(page);
  const sent = await mockReport(page, () => ({ status: 200, json: { ok: true, confirmation_sent: true } }));
  await openApp();
  await openSection(page);
  await page.getByRole('radio', { name: 'Problem' }).click();
  await page.getByLabel('Description').fill('The sidebar flickers when I resize');
  await page.getByLabel('Reply email (optional)').fill('me@example.org');
  await page.getByRole('button', { name: 'Send report' }).click();

  await expect(page.getByRole('status').filter({ hasText: 'Report sent' })).toContainText('Replies go to me@example.org, and we sent you a copy there.');
  expect(sent).toEqual([{ kind: 'problem', description: 'The sidebar flickers when I resize', email: 'me@example.org' }]);
  await page.getByRole('button', { name: 'Send another report' }).click();
  await expect(page.getByLabel('Description')).toHaveValue('');
});

test('without an email the success message says no reply is possible', async ({ page, openApp }) => {
  const sent = await mockReport(page, () => ({ status: 200, json: { ok: true, confirmation_sent: false } }));
  await openApp();
  await openSection(page);
  await page.getByLabel('Description').fill('Great app');
  await page.getByRole('button', { name: 'Send report' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Report sent' })).toContainText("You didn't add an email, so we can't reply");
  expect(sent[0]).not.toHaveProperty('email');
});

test('ticking a box previews the exact text and sends that text, each box on its own', async ({ page, openApp }) => {
  await mockDiagnostics(page);
  const sent = await mockReport(page, () => ({ status: 200, json: { ok: true, confirmation_sent: false } }));
  await openApp();
  await openSection(page);
  await page.getByLabel('Description').fill('Crash on start');

  const logsPreview = page.locator('.report-attach', { hasText: 'Include Noyce logs' });
  await logsPreview.getByText('Preview what is sent').click();
  await expect(logsPreview.getByLabel('Exact logs that would be attached')).toHaveText(DIAG.logs);
  await expect(logsPreview).toContainText('Nothing is attached unless you tick the box above.');

  await page.getByRole('checkbox', { name: 'Include Noyce logs' }).check();
  await expect(logsPreview).toContainText('This exact text is attached when you send.');
  await page.getByRole('button', { name: 'Send report' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Report sent' })).toBeVisible();
  expect(sent[0]).toEqual({ kind: 'bug', description: 'Crash on start', logs: DIAG.logs });

  await page.getByRole('button', { name: 'Send another report' }).click();
  await page.getByLabel('Description').fill('Second');
  await page.getByRole('checkbox', { name: 'Include device details' }).check();
  const devicePreview = page.locator('.report-attach', { hasText: 'Include device details' });
  await devicePreview.getByText('Preview what is sent').click();
  await expect(devicePreview.getByLabel('Exact device details that would be attached')).toHaveText(DIAG.device_details);
  await page.getByRole('button', { name: 'Send report' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Report sent' })).toBeVisible();
  expect(sent[1]).toEqual({ kind: 'bug', description: 'Second', device_details: DIAG.device_details });
});

test('the signed-in account email is filled in as the reply address and can be cleared', async ({ page, openApp }) => {
  await page.route('**/api/v1/auth/session', (route) => route.fulfill({ json: { paired: true, email: 'acct@example.org' } }));
  const sent = await mockReport(page, () => ({ status: 200, json: { ok: true, confirmation_sent: true } }));
  await openApp();
  await openSection(page);
  const email = page.getByLabel('Reply email (optional)');
  await expect(email).toHaveValue('acct@example.org');
  await expect(page.getByText('Replies go to this address')).toBeVisible();
  await email.fill('');
  await page.getByLabel('Description').fill('No reply needed');
  await page.getByRole('button', { name: 'Send report' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Report sent' })).toBeVisible();
  expect(sent[0]).not.toHaveProperty('email');
});

test('the real daemon previews device details for this computer without sending anything', async ({ page, openApp }) => {
  const sent = await mockReport(page, () => ({ status: 200, json: { ok: true } }));
  await openApp();
  await openSection(page);
  const device = page.locator('.report-attach', { hasText: 'Include device details' });
  await device.getByText('Preview what is sent').click();
  const pre = device.getByLabel('Exact device details that would be attached');
  await expect(pre).toContainText('Operating system:');
  await expect(pre).toContainText('Settings (secrets removed):');
  expect(sent).toEqual([]);
});

test('a failed send keeps the draft, explains how to recover, and can be retried', async ({ page, openApp }) => {
  const sent = await mockReport(page, (n) => n === 1
    ? { status: 502, json: { error: "Couldn't reach noyce.dev. Check your connection and send again; your text is kept.", code: 'unreachable' } }
    : { status: 200, json: { ok: true, confirmation_sent: false } });
  await openApp();
  await openSection(page);
  await page.getByLabel('Description').fill('It crashed when I pressed save');
  await page.getByLabel('Reply email (optional)').fill('me@example.org');
  await page.getByRole('button', { name: 'Send report' }).click();

  await expect(page.getByRole('alert').filter({ hasText: "Couldn't reach noyce.dev" })).toHaveText("Couldn't reach noyce.dev. Check your connection and send again; your text is kept.");
  await expect(page.getByLabel('Description')).toHaveValue('It crashed when I pressed save');
  await expect(page.getByLabel('Reply email (optional)')).toHaveValue('me@example.org');
  await expect(page.getByRole('status').filter({ hasText: 'Report sent' })).toHaveCount(0);

  await page.getByRole('button', { name: 'Send report' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Report sent' })).toBeVisible();
  expect(sent).toHaveLength(2);
});

test('the draft survives closing Settings, and an empty description is explained instead of sent', async ({ page, openApp }) => {
  const sent = await mockReport(page, () => ({ status: 200, json: { ok: true } }));
  await openApp();
  await openSection(page);
  await page.getByRole('button', { name: 'Send report' }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'Describe what happened' })).toBeVisible();
  await expect(page.getByLabel('Description')).toBeFocused();
  expect(sent).toEqual([]);
  await page.getByLabel('Description').fill('Half written');
  await page.keyboard.press('Escape');
  await openSection(page);
  await expect(page.getByLabel('Description')).toHaveValue('Half written');
});

for (const size of [{ width: 1440, height: 900 }, { width: 390, height: 844 }]) {
  test(`the form passes axe and does not scroll sideways at ${size.width}px in dark mode`, async ({ page, openApp }) => {
    await mockDiagnostics(page);
    await page.setViewportSize(size);
    await page.addInitScript(() => localStorage.setItem('noyce-theme', 'dark'));
    await openApp('#settings');
    await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Report a problem' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Report a problem' })).toBeVisible();
    for (const box of ['logs', 'device details']) {
      await page.locator('.report-attach', { hasText: box === 'logs' ? 'Include Noyce logs' : 'Include device details' }).getByText('Preview what is sent').click();
    }
    await expect(page.getByLabel('Exact logs that would be attached')).toBeVisible();
    await page.waitForTimeout(300);
    const { violations } = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']).analyze();
    expect(violations.map((v) => `${v.id}: ${v.nodes.slice(0, 3).map((n) => n.target.join(' ')).join(' | ')}`)).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
  });
}
