import path from 'node:path';
import type { Page } from '@playwright/test';
import { test, expect } from './fixtures';

async function openFirstChat(page: Page) {
  const phone = (page.viewportSize()?.width ?? 1280) < 761;
  if (phone) await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  await expect(page).toHaveURL(/#\/chat\//);
}

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) =>
    route.fulfill({
      path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'),
      contentType: 'text/javascript',
    }),
  );
  await page.route('**/app/app.css', (route) =>
    route.fulfill({
      path: path.resolve(__dirname, '../app-ui/app.css'),
      contentType: 'text/css',
    }),
  );
});

test('worktree setup consent dialog lists recipe items and handles Allow once', async ({ page, openApp }) => {
  let phase: 'awaiting_consent' | 'running' | 'completed' = 'awaiting_consent';
  let consentDecision = '';

  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown> | null;
    if (body?.type === 'worktree_setup_status') {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          type: 'worktree_setup_status',
          session_id: body.session_id,
          setup: {
            session_id: body.session_id,
            repo: '/repo/demo',
            worktree_path: '/worktrees/demo',
            recipe_hash: 'abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890',
            phase,
            copy: ['.env', 'config/local.json'],
            setup: ['npm ci', 'npm run build'],
            tabs: ['terminal'],
            steps: [
              { kind: 'copy', label: 'Copy .env', status: phase === 'completed' ? 'completed' : 'pending' },
              { kind: 'setup', label: 'npm ci', status: phase === 'completed' ? 'completed' : 'pending' },
            ],
            failure: null,
            updated_at: '2026-12-02T12:00:00Z',
          },
        }),
      });
      return;
    }
    if (body?.type === 'worktree_setup_consent') {
      consentDecision = String(body.decision ?? '');
      phase = 'completed';
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          type: 'worktree_setup_status',
          session_id: body.session_id,
          setup: {
            session_id: body.session_id,
            repo: '/repo/demo',
            worktree_path: '/worktrees/demo',
            recipe_hash: 'abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890',
            phase: 'completed',
            copy: ['.env', 'config/local.json'],
            setup: ['npm ci', 'npm run build'],
            tabs: ['terminal'],
            steps: [
              { kind: 'copy', label: 'Copy .env', status: 'completed' },
              { kind: 'setup', label: 'npm ci', status: 'completed' },
            ],
            failure: null,
            updated_at: '2026-12-02T12:00:01Z',
          },
        }),
      });
      return;
    }
    await route.continue();
  });

  await openApp('#/');
  await openFirstChat(page);

  const dialog = page.getByTestId('worktree-consent-dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText('Run worktree setup recipe?')).toBeVisible();
  await expect(dialog.getByText('.env')).toBeVisible();
  await expect(dialog.getByText('npm ci')).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Allow once' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Always for this repo' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Skip' })).toBeVisible();

  await page.mouse.click(2, 2);
  await expect(dialog).toBeHidden();
  expect(consentDecision).toBe('');
  await page.getByRole('button', { name: 'Review recipe', exact: true }).click();
  await expect(dialog).toBeVisible();

  await dialog.getByRole('button', { name: 'Allow once' }).click();
  await expect(dialog).toBeHidden();
  expect(consentDecision).toBe('allow_once');
});

test('worktree setup failure banner shows what, why, recovery and Retry', async ({ page, openApp }) => {
  let retried = false;

  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown> | null;
    if (body?.type === 'worktree_setup_status') {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          type: 'worktree_setup_status',
          session_id: body.session_id,
          setup: {
            session_id: body.session_id,
            repo: '/repo/demo',
            worktree_path: '/worktrees/demo',
            recipe_hash: '1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef',
            phase: retried ? 'completed' : 'failed',
            copy: ['.env'],
            setup: ['npm ci'],
            tabs: [],
            steps: [
              { kind: 'copy', label: 'Copy .env', status: retried ? 'completed' : 'failed', detail: retried ? undefined : '.env already exists in this worktree.' },
            ],
            failure: retried
              ? null
              : {
                  what: 'Skipped overwriting .env',
                  why: '.env already exists in this worktree.',
                  recovery: 'Select Retry and overwrite to replace existing files, or keep the file already in the worktree.',
                  needs_overwrite: true,
                },
            updated_at: '2026-12-02T12:00:00Z',
          },
        }),
      });
      return;
    }
    if (body?.type === 'worktree_setup_retry') {
      retried = true;
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          type: 'worktree_setup_status',
          session_id: body.session_id,
          setup: {
            session_id: body.session_id,
            repo: '/repo/demo',
            worktree_path: '/worktrees/demo',
            recipe_hash: '1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef',
            phase: 'completed',
            copy: ['.env'],
            setup: ['npm ci'],
            tabs: [],
            steps: [{ kind: 'copy', label: 'Copy .env', status: 'completed' }],
            failure: null,
            updated_at: '2026-12-02T12:00:02Z',
          },
        }),
      });
      return;
    }
    await route.continue();
  });

  await openApp('#/');
  await openFirstChat(page);

  const banner = page.getByTestId('worktree-setup-banner');
  await expect(banner).toBeVisible();
  await expect(banner.getByText('Skipped overwriting .env')).toBeVisible();
  await expect(banner.locator('p', { hasText: 'Why:' })).toContainText('.env already exists in this worktree.');
  await expect(banner.locator('p', { hasText: 'How to recover:' })).toContainText('Retry and overwrite');
  await expect(banner.getByRole('button', { name: 'Retry', exact: true })).toBeVisible();
  await expect(banner.getByRole('button', { name: 'Retry and overwrite' })).toBeVisible();

  await banner.getByRole('button', { name: 'Retry and overwrite' }).click();
  await expect(banner).toBeHidden();
});

test('worktree setup consent dialog fits phone viewport (390px)', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown> | null;
    if (body?.type === 'worktree_setup_status') {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          type: 'worktree_setup_status',
          session_id: body.session_id,
          setup: {
            session_id: body.session_id,
            repo: '/repo/demo',
            worktree_path: '/worktrees/demo',
            recipe_hash: 'abcdef1234567890',
            phase: 'awaiting_consent',
            copy: ['.env'],
            setup: ['npm ci'],
            tabs: [],
            steps: [],
            failure: null,
            updated_at: '2026-12-02T12:00:00Z',
          },
        }),
      });
      return;
    }
    await route.continue();
  });

  await openApp('#/');
  await openFirstChat(page);

  const dialog = page.getByTestId('worktree-consent-dialog');
  await expect(dialog).toBeVisible();
  const box = await dialog.boundingBox();
  expect(box).not.toBeNull();
  expect(box!.width).toBeLessThanOrEqual(390);
});
