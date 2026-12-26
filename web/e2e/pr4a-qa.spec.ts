import { expect, test, type Page } from '@playwright/test';
import { setTheme } from './fixtures';
import fs from 'node:fs';
import path from 'node:path';

const origin = 'http://127.0.0.1:43221';
const daemonAssets = path.resolve(__dirname, '../../crates/daemon/src');
const publicDir = path.resolve(__dirname, '../../web/public');
const cssPath = path.resolve(__dirname, '../app-ui/app.css');
const screenshotDir = process.env.NOYCE_QA_SCREENSHOT_DIR || path.resolve(__dirname, '../test-results/pr4a-qa');

type Scenario = 'normal' | 'stress';
type Theme = 'dark' | 'light';

function isoAgo(minutes: number): string {
  return new Date(Date.now() - minutes * 60_000).toISOString();
}

function makeHeatmapDays() {
  const days: { date: string; total_tokens: number; level: number }[] = [];
  const start = new Date();
  start.setDate(start.getDate() - 180);
  for (let i = 0; i <= 180; i++) {
    const d = new Date(start);
    d.setDate(start.getDate() + i);
    const level = (i * 7 + (i % 5)) % 5;
    days.push({
      date: d.toISOString().slice(0, 10),
      total_tokens: level * 42_000,
      level,
    });
  }
  return days;
}

function buildPr4aData(scenario: Scenario) {
  const stress = scenario === 'stress';

  const profiles = [
    {
      id: 'default',
      name: 'Personal',
      color: '#10B981',
      is_default: true,
      repo_rules: ['github.com/wahaj/*'],
      folder_rules: ['~/personal/*'],
      agents: {
        'claude-code': { enabled: true, account_mode: { mode: 'shared' }, default_model: null },
        codex: { enabled: true, account_mode: { mode: 'shared' }, default_model: null },
        antigravity: { enabled: true, account_mode: { mode: 'shared' }, default_model: null },
        opencode: { enabled: false, account_mode: { mode: 'shared' }, default_model: null },
      },
      agent_statuses: { 'claude-code': { sign_in: 'signed_in' }, codex: { sign_in: 'signed_in' } },
    },
    {
      id: 'work',
      name: 'Work',
      color: '#3B82F6',
      is_default: false,
      repo_rules: ['github.com/acme/*', 'gitlab.acme.dev/*'],
      folder_rules: ['D:\\work\\*', '~/work/*'],
      agents: {
        'claude-code': { enabled: true, account_mode: { mode: 'isolated' }, default_model: 'claude-sonnet-4-6' },
        codex: { enabled: true, account_mode: { mode: 'isolated' }, default_model: 'gpt-5.3-codex' },
        antigravity: { enabled: true, account_mode: { mode: 'shared' }, default_model: null },
        opencode: { enabled: true, account_mode: { mode: 'isolated' }, default_model: null },
      },
      agent_statuses: { 'claude-code': { sign_in: 'signed_in' }, codex: { sign_in: 'signed_in' } },
    },
    {
      id: 'client-acme',
      name: 'Client Acme',
      color: '#8B5CF6',
      is_default: false,
      repo_rules: ['github.com/client-acme/*'],
      folder_rules: ['D:\\clients\\acme\\*'],
      agents: {
        'claude-code': { enabled: true, account_mode: { mode: 'isolated' }, default_model: null },
        codex: { enabled: false, account_mode: { mode: 'shared' }, default_model: null },
        antigravity: { enabled: true, account_mode: { mode: 'shared' }, default_model: null },
        opencode: { enabled: false, account_mode: { mode: 'shared' }, default_model: null },
      },
      agent_statuses: { 'claude-code': { sign_in: 'signed_out' } },
    },
    {
      id: 'oss',
      name: 'Open Source',
      color: '#F59E0B',
      is_default: false,
      repo_rules: ['github.com/noycedev/*'],
      folder_rules: [],
      agents: {
        'claude-code': { enabled: true, account_mode: { mode: 'shared' }, default_model: null },
        codex: { enabled: true, account_mode: { mode: 'shared' }, default_model: null },
        antigravity: { enabled: true, account_mode: { mode: 'shared' }, default_model: null },
        opencode: { enabled: true, account_mode: { mode: 'shared' }, default_model: null },
      },
      agent_statuses: {},
    },
  ];

  const projects = [
    { id: 'proj-0', name: 'noyce', repo_root: 'C:\\repo\\noyce', last_active: isoAgo(1), archived: false },
    { id: 'proj-1', name: 'remote-relay', repo_root: 'C:\\repo\\remote-relay', last_active: isoAgo(30), archived: false },
    { id: 'proj-2', name: 'acme-api-gateway', repo_root: 'D:\\work\\acme-api-gateway', last_active: isoAgo(95), archived: false },
  ];

  const sessions = [
    {
      id: 'chat-main',
      hosted_id: 'host-main',
      agent: 'codex',
      model: 'gpt-5.3-codex',
      title: stress
        ? 'Reconcile multi-profile credential isolation and E2EE delta replay across Studio-PC and Oracle VM'
        : 'Wire unified profiles switcher and Remote toggle',
      project_name: 'noyce',
      repo_path: 'C:\\repo\\noyce',
      managed: true,
      status: stress ? 'working' : 'idle',
      home_group: stress ? 'needs_you' : null,
      live: { state: stress ? 'waiting_for_you' : 'idle', can_background: false },
      last_event_at: isoAgo(1),
      total_cost_usd: stress ? 31.4 : 2.15,
      total_tokens: stress ? 4_120_000 : 210_000,
      cost_basis: 'exact',
      profile_id: 'work',
      profile_label: 'Work',
      remote_exposed: true,
    },
    {
      id: 'chat-2',
      agent: 'claude-code',
      model: 'claude-sonnet-4-6',
      title: 'Fix Android home-screen widget expired state and Remote OFF privacy',
      project_name: 'remote-relay',
      repo_path: 'C:\\repo\\remote-relay',
      managed: true,
      status: 'idle',
      last_event_at: isoAgo(18),
      total_cost_usd: 1.4,
      total_tokens: 140_000,
      cost_basis: 'exact',
      profile_id: 'default',
      profile_label: 'Personal',
      remote_exposed: false,
    },
    ...(stress
      ? Array.from({ length: 12 }, (_, idx) => ({
          id: `chat-extra-${idx}`,
          agent: idx % 2 === 0 ? 'codex' : 'antigravity',
          model: idx % 2 === 0 ? 'gpt-5.3-codex' : 'gemini-3-pro',
          title: `Worker batch #${idx + 1}: verify cross-host lease epoch and offline cache compaction`,
          project_name: projects[idx % projects.length].name,
          repo_path: projects[idx % projects.length].repo_root,
          managed: true,
          status: 'idle',
          last_event_at: isoAgo(40 + idx * 15),
          total_cost_usd: 0.9 * (idx + 1),
          total_tokens: 95_000 * (idx + 1),
          cost_basis: 'estimated',
          profile_id: idx % 3 === 0 ? 'work' : 'default',
          profile_label: idx % 3 === 0 ? 'Work' : 'Personal',
          remote_exposed: idx % 2 === 0,
        }))
      : []),
  ];

  const messages = [
    {
      event_id: 'm-1',
      role: 'user',
      content: 'Switch active profile to Work, expose this thread to Remote, and keep the Git pane pinned.',
      tool_name: null,
      created_at: isoAgo(8),
    },
    {
      event_id: 'm-2',
      role: 'assistant',
      content: [
        'Updated **Studio-PC** with the `Work` profile active and `Remote` exposed on this thread:',
        '',
        '- Titlebar shows the active profile dot pill and `Remote: On` toggle popover',
        '- Git pane can stay pinned to `noyce` when switching between active chats',
      ].join('\n'),
      tool_name: null,
      created_at: isoAgo(5),
    },
  ];

  const limits = stress
    ? [
        {
          provider: 'codex',
          display_name: 'Codex',
          plan: 'pro',
          headline_window: 0,
          enable_hint: null,
          windows: [{ label: '5h limit', remaining_pct: 64, resets_at: new Date(Date.now() + 2 * 3600_000).toISOString(), basis: 'api', stale: false }],
        },
        {
          provider: 'claude-code',
          display_name: 'Claude Code',
          plan: 'max',
          account: 'work@acme.dev',
          headline_window: null,
          enable_hint: null,
          auth_state: 'expired',
          source_issue: 'Subscription expired - renew or unlink in Settings > Profiles.',
          windows: [],
        },
      ]
    : [
        {
          provider: 'codex',
          display_name: 'Codex',
          plan: 'plus',
          headline_window: 0,
          enable_hint: null,
          windows: [{ label: '5h limit', remaining_pct: 82, resets_at: new Date(Date.now() + 3 * 3600_000).toISOString(), basis: 'api', stale: false }],
        },
      ];

  return { profiles, projects, sessions, messages, limits, stress };
}

async function mountPr4aApp(page: Page, scenario: Scenario, theme: Theme, hash = '') {
  const data = buildPr4aData(scenario);
  let activeProfileId = 'work';
  let remoteToggle = {
    enabled: true,
    auto_on_lock: true,
    screen_locked: false,
    effective_enabled: true,
    headless: false,
    host_name: 'Studio-PC',
  };

  await page.emulateMedia({ colorScheme: theme });
  await page.addInitScript(
    ({ mode }) => {
      if (document.documentElement) document.documentElement.dataset.theme = mode;
      try {
        localStorage.setItem('noyce-theme', mode);
      } catch {
        // Ignore storage restrictions.
      }
      Object.assign(window, {
        noyceDesktop: {
          platform: 'win32',
          browser: {
            open: async () => {},
            setVisible: async () => {},
            setBounds: async () => {},
            close: async () => {},
            state: async () => ({ url: '', loading: false, canGoBack: false, canGoForward: false }),
          },
        },
      });
    },
    { mode: theme },
  );

  const usage = () => ({
    timeline: {
      total_tokens: data.stress ? 14_820_000 : 1_240_000,
      total_cost_usd: data.stress ? 72.4 : 6.1,
      cost_basis: 'exact',
      total_cache_savings_usd: data.stress ? 19.6 : 1.4,
      providers: [
        { provider: 'codex', total_cost_usd: data.stress ? 42.1 : 3.9 },
        { provider: 'claude-code', total_cost_usd: data.stress ? 24.8 : 2.2 },
      ],
    },
    roi_by_provider: [
      { provider: 'codex', spend_usd: 42.1, plan_usd: 20, monthly_plan_usd: 20, multiplier: 2.1 },
      { provider: 'claude-code', spend_usd: 24.8, plan_usd: 20, monthly_plan_usd: 20, multiplier: 1.24 },
    ],
  });
  const usageByProject = () => data.projects.map((p, idx) => ({
    name: p.name,
    sessions: (idx + 1) * 4,
    total_tokens: 210_000 * (idx + 1),
    cost_usd: 2.8 * (idx + 1),
  }));
  await page.route(`${origin}/**`, async (route) => {
    const req = route.request();
    const url = new URL(req.url());
    const pathname = url.pathname;

    if (pathname === '/' || pathname === '/app') {
      return route.fulfill({ path: path.join(daemonAssets, 'app-ui.html'), contentType: 'text/html; charset=utf-8' });
    }
    if (pathname === '/app/app.js') {
      return route.fulfill({ path: path.join(daemonAssets, 'app-ui.js'), contentType: 'text/javascript; charset=utf-8' });
    }
    if (pathname === '/app/app.css') {
      return route.fulfill({ path: cssPath, contentType: 'text/css; charset=utf-8' });
    }
    if (pathname === '/theme-init.js') {
      return route.fulfill({ body: `document.documentElement.dataset.theme=${JSON.stringify(theme)};`, contentType: 'text/javascript; charset=utf-8' });
    }
    if (pathname === '/fonts/inter-variable.woff2') {
      return route.fulfill({ path: path.join(publicDir, 'fonts/inter-variable.woff2'), contentType: 'font/woff2' });
    }
    if (pathname === '/fonts/jetbrains-mono.woff2') {
      return route.fulfill({ path: path.join(publicDir, 'fonts/jetbrains-mono.woff2'), contentType: 'font/woff2' });
    }
    if (pathname === '/noyce.svg' || pathname === '/noyce-mark.svg') {
      const svgPath = path.join(publicDir, 'noyce-mark.svg');
      if (fs.existsSync(svgPath)) return route.fulfill({ path: svgPath, contentType: 'image/svg+xml' });
      return route.fulfill({ body: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16"/></svg>', contentType: 'image/svg+xml' });
    }

    if (pathname === '/api/v1/remote/toggle') {
      if (req.method() === 'POST') {
        const patch = (req.postDataJSON() || {}) as { enabled?: boolean; auto_on_lock?: boolean };
        if (typeof patch.enabled === 'boolean') {
          remoteToggle = { ...remoteToggle, enabled: patch.enabled, effective_enabled: patch.enabled };
        }
        if (typeof patch.auto_on_lock === 'boolean') {
          remoteToggle = { ...remoteToggle, auto_on_lock: patch.auto_on_lock };
        }
      }
      return route.fulfill({ json: remoteToggle });
    }
    if (/^\/api\/v1\/sessions\/[^/]+\/remote$/.test(pathname)) {
      const body = (req.postDataJSON() || {}) as { remote_exposed?: boolean };
      return route.fulfill({ json: { remote_exposed: Boolean(body.remote_exposed) } });
    }

    if (pathname === '/api/v1/sessions') return route.fulfill({ json: { sessions: data.sessions } });
    if (pathname === '/api/v1/sessions/hosted') return route.fulfill({ json: { sessions: [] } });
    if (pathname === '/api/v1/providers/overview') return route.fulfill({ json: data.limits });
    if (pathname === '/api/v1/model-catalog') {
      return route.fulfill({
        json: {
          providers: [
            { agent: 'codex', models: [{ model: 'gpt-5.3-codex', display_name: 'GPT-5.3 Codex' }] },
            { agent: 'claude-code', models: [{ model: 'claude-sonnet-4-6', display_name: 'Claude Sonnet 4.6' }] },
            { agent: 'antigravity', models: [{ model: 'gemini-3-pro', display_name: 'Gemini 3 Pro' }] },
          ],
        },
      });
    }
    if (pathname === '/api/v1/projects') {
      const range = url.searchParams.get('range');
      if (range && range !== 'all') {
        return route.fulfill({
          json: usageByProject(),
        });
      }
      return route.fulfill({ json: data.projects });
    }
    if (pathname === '/api/v1/report') return route.fulfill({ json: usage() });
    if (pathname === '/api/v1/command' && route.request().postDataJSON?.()?.type === 'insights') {
      return route.fulfill({ json: { type: 'insights', ...usage(), activity_heatmap: { days: makeHeatmapDays(), stats: { active_days: 142, current_streak: 19 } }, projects: usageByProject() } });
    }
    if (pathname === '/api/v1/approvals') return route.fulfill({ json: { items: [] } });
    if (pathname === '/api/v1/user') return route.fulfill({ json: { display_name: 'Wahaj' } });
    if (pathname === '/api/v1/host') return route.fulfill({ json: { name: 'Studio-PC' } });
    if (pathname.endsWith('/chat')) return route.fulfill({ json: data.messages });
    if (pathname.endsWith('/changes')) return route.fulfill({ json: { diff: '' } });
    if (pathname.endsWith('/queue')) return route.fulfill({ json: { items: [] } });
    if (pathname.endsWith('/proof')) {
      return route.fulfill({ json: { session_id: 'chat-main', summary: { total: 0, unreviewed: 0, looks_good: 0, needs_work: 0 }, items: [] } });
    }
    if (pathname === '/api/v1/changes') return route.fulfill({ status: 404, body: '' });

    if (pathname === '/api/v1/command') {
      const body = req.postDataJSON() as { type?: string; id?: string; provider?: string };
      switch (body.type) {
        case 'unified_profiles':
          return route.fulfill({ json: { type: 'unified_profiles', active_profile_id: activeProfileId, profiles: data.profiles } });
        case 'unified_profile_activate':
          activeProfileId = body.id || 'default';
          return route.fulfill({ json: { type: 'unified_profile_activate_ack', active_profile_id: activeProfileId } });
        case 'git_pr_status':
          return route.fulfill({
            json: {
              type: 'git_pr_status',
              pr: {
                number: 412,
                title: 'feat(profiles): unify Work and Personal credential boundaries with fail-closed resolution',
                state: 'OPEN',
                head_ref: 'feat/pr4a-mobile-remote-profiles-widgets',
                url: 'https://github.com/acme/noyce/pull/412',
              },
            },
          });
        case 'tasks':
          return route.fulfill({
            json: {
              type: 'tasks',
              tasks: body.provider === 'linear'
                ? [
                    { id: 'lin-1', key: 'ENG-421', provider: 'linear', title: 'Suppress laptop pushes when Remote is paused', state: 'In Progress', url: null, updated_at: isoAgo(12) },
                    { id: 'lin-2', key: 'ENG-422', provider: 'linear', title: 'Add expired badge in LimitsWidgetProvider', state: 'Todo', url: null, updated_at: isoAgo(48) },
                  ]
                : [
                    { id: 'gh-1', key: '#409', provider: 'github', title: 'Enforce 250 MB two-tier offline cache compaction at 90%', state: 'OPEN', url: null, updated_at: isoAgo(25) },
                    { id: 'gh-2', key: '#411', provider: 'github', title: 'Wire Android WaitingWidgetProvider host badges', state: 'OPEN', url: null, updated_at: isoAgo(65) },
                  ],
            },
          });
        case 'setup':
          return route.fulfill({ json: { type: 'setup', blocker: null, agent: 'Codex', folder: 'C:\\repo\\noyce', busy: false, plan_mode: { on: false } } });
        case 'session_changes':
          return route.fulfill({
            json: {
              type: 'session_changes',
              diff: '',
              files: [{ path: 'web/app-ui/shell/App.tsx', state: 'modified', staged: false, unstaged: true, added: 64, removed: 8, binary: false }],
              git_branch: { name: 'feat/pr4a-mobile-remote-profiles-widgets', upstream: 'origin/main', ahead: 2, behind: 0 },
              stash_count: 1,
              has_origin: true,
            },
          });
        case 'git_branches':
          return route.fulfill({ json: { type: 'git_branches', branches: [{ name: 'main', current: false, remote: false }, { name: 'feat/pr4a-mobile-remote-profiles-widgets', current: true, remote: false }], default_branch: 'main' } });
        case 'git_stashes':
          return route.fulfill({ json: { type: 'git_stashes', stashes: [{ reference: 'stash@{0}', message: 'WIP: widget badge alignment', sha: 'abc1234' }] } });
        case 'git_log':
          return route.fulfill({ json: { type: 'git_log', commits: [{ sha: '1a9e7f79', subject: 'feat(ui): mobile 4-tab shell and profiles wizard', author: 'Wahaj', when: '5m ago' }] } });
        case 'git_repo_state':
          return route.fulfill({ json: { type: 'git_repo_state', head: 'feat/pr4a-mobile-remote-profiles-widgets', detached: false, merge: false, rebase: false, upstream: 'origin/main', ahead: 2, behind: 0 } });
        case 'worktree_ports':
          return route.fulfill({ json: { type: 'worktree_ports', range: null, previews: [], busy: [] } });
        case 'running':
          return route.fulfill({ json: { type: 'running', chats: [{ session_id: 'chat-main', can_background: false, tasks: [] }] } });
        default:
          return route.fulfill({ json: { type: body.type ?? 'ok' } });
      }
    }

    if (pathname === '/api/v1/rules') return route.fulfill({ json: [] });
    if (pathname === '/api/v1/settings/agent-habits') return route.fulfill({ json: { settings: {} } });
    if (pathname === '/api/v1/activity/feed') return route.fulfill({ json: { items: [], total: 0, page: 1, limit: 20, has_more: false, worktrees: [], agents: [], attention: 0 } });
    if (pathname === '/api/v1/auth/session') return route.fulfill({ json: { paired: true, email: 'wahaj@noyce.dev' } });
    if (pathname === '/api/v1/routing/policy') return route.fulfill({ json: { policy: 'ask_first', fallback_order: ['claude-code', 'codex', 'antigravity'] } });
    if (pathname === '/api/v1/settings/notifications') return route.fulfill({ json: { approval_needed: true, turn_finished: true, limit_warning: true, quiet_hours_enabled: false } });
    if (pathname === '/api/v1/settings/hibernation') return route.fulfill({ json: { enabled: true, idle_minutes: 30 } });
    if (pathname === '/api/v1/onboarding/state') return route.fulfill({ json: { dismissed: true } });

    return route.fulfill({ status: 404, json: {} });
  });

  await page.goto(`${origin}${hash}`);
  await expect(page.locator('.app')).toBeVisible();
  await page.evaluate(() => document.fonts.ready);
  await setTheme(page, theme);
}

async function assertCleanLayout(page: Page, width: number, label: string) {
  const check = await page.evaluate(() => ({
    overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
    hasEmoji: /\p{Extended_Pictographic}/u.test(document.body.innerText),
  }));
  expect(check.overflow, `horizontal overflow on ${label} (${width}px)`).toBeLessThanOrEqual(0);
  expect(check.hasEmoji, `unexpected emoji in rendered text on ${label}`).toBe(false);
}

test.beforeAll(() => {
  fs.mkdirSync(screenshotDir, { recursive: true });
});

for (const theme of ['dark', 'light'] as const) {
  test(`PR 4A QA: desktop normal chat + pinned git + remote pill (${theme})`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await mountPr4aApp(page, 'normal', theme);
    await expect(page.getByTestId('profile-switcher')).toContainText('Work');
    await expect(page.getByTestId('desktop-remote-toggle')).toContainText('Remote: On');
    await expect(page.locator('.remote-chat-badge').first()).toContainText('Remote');

    await page.locator('.chat-row').first().click();
    await expect(page.locator('#composer-input')).toBeVisible();
    await page.locator('.st-git-btn').click();
    await expect(page.locator('[data-pane="git"]')).toBeVisible();
    await page.locator('[data-pane="git"] .pane-pin-btn').click();
    await expect(page.locator('[data-pane="git"] .pane-pin-btn')).toHaveAttribute('aria-label', /^Pinned to noyce\. /);

    await page.waitForTimeout(200);
    await assertCleanLayout(page, 1440, `desktop-normal-chat-${theme}`);
    await page.screenshot({ path: path.join(screenshotDir, `desktop-normal-chat-1440-${theme}.png`) });
  });
}

test('PR 4A QA: desktop compact 960px Remote popover', async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 760 });
  await mountPr4aApp(page, 'normal', 'dark');
  await page.getByTestId('desktop-remote-toggle').click();
  await expect(page.getByRole('dialog', { name: 'Remote access' })).toBeVisible();
  await page.waitForTimeout(200);
  await assertCleanLayout(page, 960, 'desktop-remote-popover');
  await page.screenshot({ path: path.join(screenshotDir, 'desktop-remote-popover-960-dark.png') });
});

test('PR 4A QA: desktop Settings > Profiles list & Create Wizard', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mountPr4aApp(page, 'stress', 'dark', '#settings');
  await page.locator('.set-nav').getByRole('button', { name: 'Profiles' }).click();
  await expect(page.locator('.profile-card')).toHaveCount(4);
  await page.waitForTimeout(200);
  await assertCleanLayout(page, 1440, 'desktop-profiles-settings');
  await page.screenshot({ path: path.join(screenshotDir, 'desktop-profiles-settings-1440-dark.png') });

  await setTheme(page, 'light');
  await page.getByRole('button', { name: 'New profile' }).click();
  await expect(page.locator('.profile-copy-panel')).toBeVisible();
  await page.waitForTimeout(200);
  await assertCleanLayout(page, 1440, 'desktop-profiles-wizard');
  await page.screenshot({ path: path.join(screenshotDir, 'desktop-profiles-wizard-1440-light.png') });
});

for (const theme of ['dark', 'light'] as const) {
  test(`PR 4A QA: phone 390px Chats 5-tab nav (${theme})`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await mountPr4aApp(page, 'normal', theme);
    const tabs = page.getByRole('navigation', { name: 'Main' }).locator('.tab');
    await expect(tabs).toHaveCount(5);
    for (let i = 0; i < 5; i++) {
      const box = await tabs.nth(i).boundingBox();
      expect(box, `tab ${i} bounding box`).not.toBeNull();
      expect(box!.height, `tab ${i} >= 44px touch target`).toBeGreaterThanOrEqual(44);
    }
    await tabs.filter({ hasText: 'Chats' }).click();
    await expect(page.locator('.remote-chat-badge').first()).toBeVisible();
    await page.waitForTimeout(200);
    await assertCleanLayout(page, 390, `phone-chats-${theme}`);
    await page.screenshot({ path: path.join(screenshotDir, `phone-chats-390-${theme}.png`) });
  });
}

test('PR 4A QA: phone 390px Tasks (stress)', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await mountPr4aApp(page, 'stress', 'dark');
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Tasks' }).click();
  await expect(page.locator('.tasks-page')).toBeVisible();
  await expect(page.getByRole('tab', { name: 'GitHub' })).toBeVisible();
  await page.waitForTimeout(200);
  await assertCleanLayout(page, 390, 'phone-tasks');
  await page.screenshot({ path: path.join(screenshotDir, 'phone-tasks-390-dark.png') });
});

test('PR 4A QA: phone 390px Hosts from Home', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await mountPr4aApp(page, 'normal', 'dark');
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Hosts' }).click();
  // On the computer itself the card is the one Remote switch, named as in Settings and the tray.
  const hub = page.locator('.mobile-hub-page');
  await expect(hub).toContainText('This computer');
  await expect(hub.getByRole('switch', { name: 'Use this desktop from your phone' })).toBeVisible();
  await page.waitForTimeout(200);
  await assertCleanLayout(page, 390, 'phone-hosts');
  await page.screenshot({ path: path.join(screenshotDir, 'phone-hosts-390-dark.png') });
});

test('PR 4A QA: phone 390px Insights scroll & zero clipping (stress)', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await mountPr4aApp(page, 'stress', 'dark', '#/insights');
  await expect(page.locator('.insights-page')).toBeVisible();
  await expect(page.locator('.sk-wrap')).toHaveCount(0);
  await expect(page.locator('.heat-scroll')).toBeVisible();
  await expect(page.locator('.table-scroll').first()).toBeVisible();
  await page.waitForTimeout(250);
  await assertCleanLayout(page, 390, 'phone-insights');
  await page.screenshot({ path: path.join(screenshotDir, 'phone-insights-390-dark.png') });
});

test('PR 4A QA: phone 390px Settings with Insights & Profiles', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await mountPr4aApp(page, 'normal', 'dark');
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Settings' }).click();
  await expect(page.locator('.set-mobile-insights')).toBeVisible();
  await expect(page.getByTestId('desktop-remote-toggle')).toBeHidden();
  await expect(page.getByTestId('profile-switcher')).toBeHidden();
  await page.waitForTimeout(200);
  await assertCleanLayout(page, 390, 'phone-settings');
  await page.screenshot({ path: path.join(screenshotDir, 'phone-settings-390-dark.png') });
});
