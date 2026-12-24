import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { setTheme } from './fixtures';
import fs from 'node:fs';
import path from 'node:path';

const origin = 'http://127.0.0.1:43219';
const daemonAssets = path.resolve(__dirname, '../../crates/daemon/src');
const publicDir = path.resolve(__dirname, '../../web/public');
const cssPath = path.resolve(__dirname, '../app-ui/app.css');
const screenshotDir = process.env.NOYCE_QA_SCREENSHOT_DIR || path.resolve(__dirname, '../test-results/pr40-qa');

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

function buildScenarioData(scenario: Scenario) {
  const stress = scenario === 'stress';

  const projects = stress
    ? [
        'noyce',
        'infra-control-plane-orchestrator',
        'mobile-sync-engine',
        'design-tokens',
        'billing-ledger',
        'agent-adapters',
        'remote-relay',
        'telemetry-guard',
      ].map((name, idx) => ({
        id: `proj-${idx}`,
        name,
        repo_root: `/workspace/${name}`,
        last_active: isoAgo(idx * 15),
        archived: false,
      }))
    : [
        { id: 'proj-0', name: 'noyce', repo_root: '/workspace/noyce', last_active: isoAgo(2), archived: false },
        { id: 'proj-1', name: 'remote-relay', repo_root: '/workspace/remote-relay', last_active: isoAgo(90), archived: false },
        { id: 'proj-2', name: 'mobile-sync', repo_root: '/workspace/mobile-sync', last_active: isoAgo(360), archived: false },
      ];

  const primaryChat = {
    id: stress ? 'chat-stress-main' : 'chat-normal-main',
    hosted_id: stress ? 'host-stress-main' : 'host-normal-main',
    agent: 'codex',
    model: 'gpt-5.3-codex',
    title: stress
      ? 'Harden multi-profile worktree reconciliation, lease epoch failover, and bounded delta replay across hosts'
      : 'Refactor toolbar chroming and composer seam',
    project_name: stress ? 'infra-control-plane-orchestrator' : 'noyce',
    repo_path: stress ? '/workspace/infra-control-plane-orchestrator' : '/workspace/noyce',
    managed: true,
    status: stress ? 'working' : 'idle',
    home_group: stress ? 'needs_you' : null,
    live: { state: stress ? 'waiting_for_you' : 'idle', can_background: stress },
    last_event_at: isoAgo(1),
    total_cost_usd: stress ? 48.72 : 1.84,
    total_tokens: stress ? 9_420_000 : 185_000,
    cost_basis: 'exact',
  };

  const extraCount = stress ? 44 : 5;
  const agents = ['codex', 'claude-code', 'antigravity'];
  const sessions = [
    primaryChat,
    ...Array.from({ length: extraCount }, (_, i) => {
      const proj = projects[i % projects.length];
      return {
        id: `chat-${scenario}-${i + 1}`,
        agent: agents[i % agents.length],
        model: i % 3 === 0 ? 'gpt-5.3-codex' : i % 3 === 1 ? 'claude-sonnet-4-6' : 'gemini-3-pro',
        title: stress
          ? `Task #${i + 2}: Verify cross-platform isolation, lease epochs, and edge cases in worker batch ${i + 1}`
          : [
              'Audit dark mode surface tokens',
              'Check Playwright fixture determinism',
              'Review remote delta checkpointing',
              'Polish mobile settings navigation',
              'Add Linux secret store tests',
            ][i % 5],
        project_name: proj.name,
        repo_path: proj.repo_root,
        managed: true,
        status: i === 0 && stress ? 'working' : 'idle',
        last_event_at: isoAgo((i + 1) * 14),
        total_cost_usd: 0.45 * (i + 1),
        total_tokens: 40_000 * (i + 1),
        cost_basis: i % 2 === 0 ? 'exact' : 'estimated',
      };
    }),
  ];

  const messages = [
    {
      event_id: 'm-1',
      role: 'user',
      content: 'Audit the session header and composer dock. Remove idle clutter and make the chat stream transition smoothly into the composer.',
      tool_name: null,
      created_at: isoAgo(18),
    },
    {
      event_id: 'm-2',
      role: 'assistant',
      content: [
        'Measured the layout across `1440px`, `960px`, and `390px`. Three items caused unnecessary chrome at rest:',
        '',
        '- Always-visible **Jira** button in `SessionToolbar` when no issue is linked',
        '- Always-visible **Preview ports** button on non-worktree sessions without reserved ports',
        '- Literal `0↓ 0↑` counters next to the Git sync icon when clean with upstream',
      ].join('\n'),
      tool_name: null,
      created_at: isoAgo(16),
    },
    {
      event_id: 'm-3',
      role: 'tool',
      content: 'Updated SessionToolbar.tsx and PreviewPorts.tsx',
      tool_name: 'edit_file',
      created_at: isoAgo(15),
    },
    {
      event_id: 'm-4',
      role: 'user',
      content: 'Also move Plan mode inside the composer bar and soften the hard seam between messages and the composer footer.',
      tool_name: null,
      created_at: isoAgo(12),
    },
    {
      event_id: 'm-5',
      role: 'assistant',
      content: [
        '### Composer & Elevation Changes',
        '',
        'Placed `PlanModeToggle` inside `.composer .bar` alongside model and effort controls, and replaced the hard boundary on `.chat-composer` with a `44px` vertical gradient fade mask using `--chat-surface`:',
        '',
        '```css',
        '.chat-composer::before {',
        '  height: 44px;',
        '  background: linear-gradient(to bottom, transparent 0%, var(--chat-surface) 100%);',
        '}',
        '```',
        '',
        'Floating menus and modals use `--surface-floating` with backdrop blur and single-layer shadows while respecting `prefers-reduced-transparency` and `[data-contrast="high"]`.',
      ].join('\n'),
      tool_name: null,
      created_at: isoAgo(10),
    },
    {
      event_id: 'm-6',
      role: 'user',
      content: 'Add long prose to verify how the bottom lines soften cleanly behind the composer dock gradient when scrolled.',
      tool_name: null,
      created_at: isoAgo(6),
    },
    {
      event_id: 'm-7',
      role: 'assistant',
      content: [
        'Here is a multi-paragraph verification block so scrolling stops right over the gradient seam:',
        '',
        '1. **Tonal hierarchy:** Panels rest on `--hairline` instead of crisp opaque borders, reserving `--shadow-float` exclusively for menus, popovers, dialogs, and toast feedback.',
        '2. **Keyboard & Accessibility:** All icon buttons expose descriptive `aria-label` attributes, focus outlines remain 2px high-contrast rings, and high-contrast mode restores explicit borders.',
        '3. **Reduced motion & transparency:** Setting either system preference disables non-essential transforms, animations, and compositor blur immediately without shifting geometry.',
      ].join('\n'),
      tool_name: null,
      created_at: isoAgo(2),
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
          windows: [
            {
              label: '5h limit',
              remaining_pct: 8,
              resets_at: new Date(Date.now() + 35 * 60_000).toISOString(),
              basis: 'api',
              stale: false,
              pace: { runs_out_at: new Date(Date.now() + 18 * 60_000).toISOString(), stale: false },
            },
            { label: 'Weekly', remaining_pct: 0, resets_at: new Date(Date.now() + 36 * 3600_000).toISOString(), basis: 'api', stale: false },
          ],
        },
        {
          provider: 'claude-code',
          display_name: 'Claude Code',
          plan: 'max',
          account: 'work@acme.dev',
          headline_window: null,
          enable_hint: null,
          auth_state: 'expired',
          source_issue: 'Subscription expired — renew or disable this account in Settings > Agents.',
          windows: [],
        },
        {
          provider: 'antigravity',
          display_name: 'Antigravity',
          plan: null,
          headline_window: 0,
          enable_hint: null,
          windows: [
            { label: 'Gemini Models', remaining_pct: 100, resets_at: new Date(Date.now() + 5 * 3600_000).toISOString(), basis: 'api', stale: false },
            { label: 'Claude & GPT', remaining_pct: 42, resets_at: new Date(Date.now() + 72 * 3600_000).toISOString(), basis: 'estimated', stale: true },
          ],
        },
      ]
    : [
        {
          provider: 'codex',
          display_name: 'Codex',
          plan: 'plus',
          headline_window: 0,
          enable_hint: null,
          windows: [
            { label: '5h limit', remaining_pct: 76, resets_at: new Date(Date.now() + 4 * 3600_000).toISOString(), basis: 'api', stale: false },
            { label: 'Weekly', remaining_pct: 84, resets_at: new Date(Date.now() + 96 * 3600_000).toISOString(), basis: 'api', stale: false },
          ],
        },
        {
          provider: 'claude-code',
          display_name: 'Claude Code',
          plan: 'pro',
          headline_window: 0,
          enable_hint: null,
          windows: [{ label: 'Session', remaining_pct: 91, resets_at: new Date(Date.now() + 3 * 3600_000).toISOString(), basis: 'api', stale: false }],
        },
      ];

  const approvals = stress
    ? [
        {
          id: 'appr-1',
          session_id: primaryChat.id,
          tool: 'Bash',
          summary: 'Run cargo test -p noyce-daemon worktree_session -- --nocapture inside isolated tempdir',
          native_session_scope: 'Allow Bash test commands in this worktree for this session',
        },
        {
          id: 'appr-2',
          session_id: primaryChat.id,
          tool: 'Write',
          summary: 'Update crates/daemon/src/byovm.rs capability serialization for ARM64 hosts',
        },
        {
          id: 'appr-3',
          session_id: primaryChat.id,
          tool: 'Question',
          questions: [
            {
              id: 'q-1',
              header: 'Rollout target',
              text: 'Should offline pinned hosts queue bot triggers or fail fast?',
              multi: false,
              free_text: false,
              options: [
                { label: 'Fail fast', description: 'Notify owner immediately on Phone' },
                { label: 'Queue up to 15m', description: 'Retry once VM reconnects' },
              ],
            },
          ],
        },
      ]
    : [];

  return { projects, sessions, primaryChat, messages, limits, approvals, stress };
}

async function mountApp(
  page: Page,
  scenario: Scenario,
  theme: Theme,
  hash = '',
  suppressGlobalApprovals = false,
) {
  const data = buildScenarioData(scenario);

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
      return route.fulfill({
        body: `document.documentElement.dataset.theme=${JSON.stringify(theme)};`,
        contentType: 'text/javascript; charset=utf-8',
      });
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

    if (pathname === '/api/v1/sessions') {
      return route.fulfill({ json: { sessions: data.sessions } });
    }
    if (pathname === '/api/v1/sessions/hosted') {
      return route.fulfill({
        json: {
          sessions: data.stress
            ? [
                {
                  session_id: data.primaryChat.hosted_id,
                  native_id: data.primaryChat.id,
                  agent: data.primaryChat.agent,
                  repo_path: data.primaryChat.repo_path,
                  started_at: isoAgo(10),
                  title: data.primaryChat.title,
                  waiting: 'Bash',
                },
              ]
            : [],
        },
      });
    }
    if (pathname === '/api/v1/providers/overview') {
      return route.fulfill({ json: data.limits });
    }
    if (pathname === '/api/v1/model-catalog') {
      return route.fulfill({
        json: {
          providers: [
            {
              agent: 'codex',
              models: [
                { model: 'gpt-5.3-codex', display_name: 'GPT-5.3 Codex', reasoning_effort: { levels: ['low', 'medium', 'high', 'xhigh'], default: 'medium' } },
              ],
            },
            {
              agent: 'claude-code',
              models: [
                { model: 'claude-sonnet-4-6', display_name: 'Claude Sonnet 4.6', reasoning_effort: { levels: ['low', 'medium', 'high'], default: 'medium' } },
              ],
            },
            {
              agent: 'antigravity',
              models: [{ model: 'gemini-3-pro', display_name: 'Gemini 3 Pro' }],
            },
          ],
        },
      });
    }
    if (pathname === '/api/v1/projects') {
      const range = url.searchParams.get('range');
      if (range && range !== 'all') {
        return route.fulfill({
          json: data.projects.map((p, idx) => ({
            name: p.name,
            sessions: (idx + 1) * 3,
            total_tokens: 180_000 * (idx + 1),
            cost_usd: 2.15 * (idx + 1),
          })),
        });
      }
      return route.fulfill({ json: data.projects });
    }
    if (pathname === '/api/v1/report') {
      return route.fulfill({
        json: {
          timeline: {
            total_tokens: data.stress ? 14_820_000 : 842_000,
            total_cost_usd: data.stress ? 72.4 : 4.18,
            cost_basis: 'exact',
            total_cache_savings_usd: data.stress ? 19.6 : 1.12,
            providers: [
              { provider: 'codex', total_cost_usd: data.stress ? 42.1 : 2.6 },
              { provider: 'claude-code', total_cost_usd: data.stress ? 24.8 : 1.58 },
              { provider: 'antigravity', total_cost_usd: data.stress ? 5.5 : 0 },
            ],
          },
          roi_by_provider: [
            { provider: 'codex', spend_usd: 42.1, plan_usd: 20, monthly_plan_usd: 20, multiplier: 2.1 },
            { provider: 'claude-code', spend_usd: 24.8, plan_usd: 20, monthly_plan_usd: 20, multiplier: 1.24 },
          ],
        },
      });
    }
    if (pathname === '/api/v1/activity/heatmap') {
      return route.fulfill({
        json: {
          days: makeHeatmapDays(),
          stats: { active_days: data.stress ? 142 : 48, current_streak: data.stress ? 19 : 7 },
        },
      });
    }
    if (pathname === '/api/v1/approvals') {
      return route.fulfill({ json: { items: suppressGlobalApprovals ? [] : data.approvals } });
    }
    if (pathname === '/api/v1/user') {
      return route.fulfill({ json: { display_name: 'Wahaj' } });
    }
    if (pathname === '/api/v1/host') {
      return route.fulfill({ json: { name: 'Studio-PC' } });
    }
    if (pathname.endsWith('/chat')) {
      return route.fulfill({ json: data.messages });
    }
    if (pathname.endsWith('/changes')) {
      return route.fulfill({ json: { diff: '' } });
    }
    if (pathname.endsWith('/queue')) {
      return route.fulfill({ json: { items: [] } });
    }
    if (pathname.endsWith('/proof')) {
      return route.fulfill({ json: { session_id: data.primaryChat.id, summary: { total: 0, unreviewed: 0, looks_good: 0, needs_work: 0 }, items: [] } });
    }
    if (pathname === '/api/v1/changes') {
      return route.fulfill({ status: 404, body: '' });
    }
    if (pathname === '/api/v1/command') {
      const body = req.postDataJSON() as { type?: string; session_id?: string };
      switch (body.type) {
        case 'jira_link':
          return route.fulfill({
            json: {
              type: 'jira_link',
              issue: data.stress
                ? {
                    key: 'ENG-4281',
                    summary: 'Reconcile cross-host lease epoch after VM reboot',
                    status: 'In Progress',
                    project_key: 'ENG',
                    url: 'https://acme.atlassian.net/browse/ENG-4281',
                  }
                : null,
            },
          });
        case 'setup':
          return route.fulfill({
            json: {
              type: 'setup',
              session_id: body.session_id,
              blocker: null,
              agent: 'Codex',
              folder: data.primaryChat.repo_path,
              busy: data.stress,
              plan_mode: { on: data.stress },
            },
          });
        case 'session_changes':
          return route.fulfill({
            json: {
              type: 'session_changes',
              diff: '',
              files: data.stress
                ? [
                    { path: 'crates/daemon/src/byovm.rs', state: 'modified', staged: true, unstaged: false, added: 184, removed: 12, binary: false },
                    { path: 'crates/core/src/byovm.rs', state: 'modified', staged: false, unstaged: true, added: 96, removed: 8, binary: false },
                  ]
                : [],
              git_branch: {
                name: data.stress ? 'feat/multi-profile-isolated-worktree-guardrails-reconciliation-v2' : 'main',
                upstream: data.stress ? 'origin/feat/multi-profile-isolated-worktree-guardrails-reconciliation-v2' : 'origin/main',
                ahead: data.stress ? 14 : 0,
                behind: data.stress ? 3 : 0,
              },
              stash_count: data.stress ? 4 : 0,
              has_origin: true,
            },
          });
        case 'worktree_ports':
          return route.fulfill({
            json: data.stress
              ? {
                  type: 'worktree_ports',
                  range: { base: 20000, end: 20019 },
                  previews: [
                    { port: 20001, url: 'http://127.0.0.1:20001', outside_range: false },
                    { port: 20002, url: 'http://127.0.0.1:20002', outside_range: false },
                  ],
                  busy: [],
                }
              : { type: 'worktree_ports', range: null, previews: [], busy: [] },
          });
        case 'running':
          return route.fulfill({
            json: {
              type: 'running',
              chats: [
                {
                  session_id: data.primaryChat.id,
                  can_background: data.stress,
                  tasks: data.stress
                    ? [
                        { id: 'task-1', kind: 'subagent', role: 'Cross-Host Lease Verifier', status: 'running', elapsed_secs: 42 },
                        { id: 'task-2', kind: 'bash', title: 'cargo test --workspace', status: 'running', elapsed_secs: 18 },
                      ]
                    : [],
                },
              ],
            },
          });
        case 'wsl_distros':
          return route.fulfill({ json: { type: 'wsl_distros', distros: [] } });
        case 'ssh_targets':
          return route.fulfill({ json: { type: 'ssh_targets', targets: [], checks: {} } });
        case 'switch_target':
          return route.fulfill({ json: { type: 'switch_target', agent: data.stress ? 'antigravity' : null } });
        default:
          return route.fulfill({ json: { type: body.type ?? 'ok' } });
      }
    }

    if (pathname === '/api/v1/rules') {
      return route.fulfill({ json: [] });
    }
    if (pathname === '/api/v1/settings/agent-habits') {
      return route.fulfill({ json: { settings: {} } });
    }
    if (pathname === '/api/v1/activity/feed') {
      return route.fulfill({ json: { items: [], total: 0, page: 1, limit: 20, has_more: false, worktrees: [], agents: [], attention: 0 } });
    }
    if (pathname === '/api/v1/auth/session') {
      return route.fulfill({ json: { paired: true, email: 'wahaj@noyce.dev' } });
    }
    if (pathname === '/api/v1/routing/policy') {
      return route.fulfill({
        json: {
          policy: 'ask_first',
          fallback_order: ['claude-code', 'codex', 'antigravity'],
          fallback_models: { codex: 'gpt-5.3-codex', antigravity: 'gemini-3-pro' },
          handoff_summary: 'ask',
        },
      });
    }
    if (pathname === '/api/v1/settings/notifications') {
      return route.fulfill({
        json: {
          approval_needed: true,
          turn_finished: true,
          limit_warning: true,
          quiet_hours_enabled: false,
        },
      });
    }
    if (pathname === '/api/v1/settings/hibernation') {
      return route.fulfill({ json: { enabled: true, idle_minutes: 30 } });
    }
    if (pathname === '/api/v1/onboarding/state') {
      return route.fulfill({ json: { dismissed: true } });
    }
    if (pathname.startsWith('/api/v1/')) {
      return route.fulfill({ status: 404 });
    }
    return route.fulfill({ status: 404 });
  });

  await page.goto(`${origin}${hash}`);
  await expect(page.locator('.app')).toBeVisible();
  await page.evaluate(() => document.fonts.ready);
  await setTheme(page, theme);
}

async function openPrimaryChat(page: Page, width: number, scenario: Scenario) {
  if (width < 761) {
    await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
  }
  await page.locator('.chat-row').first().click();
  await expect(page.locator('#composer-input')).toBeVisible();
  await expect(page.locator('.chat-scroll')).toBeVisible();
  // On phone (<761px), compact composer starts collapsed at rest and expands on focus.
  if (width < 761) {
    await page.locator('#composer-input').focus();
    await expect(page.locator('.composer[data-compact="true"]')).toHaveAttribute('data-expanded', 'true');
  }
  await expect(page.locator('.composer .plan-toggle')).toBeVisible();
  if (width < 761 && scenario === 'normal') {
    // Verify expanded visibility above, then blur so the normal phone capture shows the resting compact dock.
    await page.locator('#composer-input').blur();
    await expect(page.locator('.composer[data-compact="true"]')).not.toHaveAttribute('data-expanded', 'true');
  }
}

async function assertChatInvariants(page: Page, scenario: Scenario, viewportWidth: number) {
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow, `horizontal overflow at ${viewportWidth}px (${scenario})`).toBeLessThanOrEqual(0);

  const composerBox = await page.locator('.composer').boundingBox();
  expect(composerBox, 'composer bounding box missing').not.toBeNull();

  const barButtons = page.locator('.composer .bar > button');
  const buttonCount = await barButtons.count();
  for (let i = 0; i < buttonCount; i++) {
    const btn = barButtons.nth(i);
    if (!(await btn.isVisible())) continue;
    const btnBox = await btn.boundingBox();
    expect(btnBox, `visible composer bar button ${i} bounding box missing`).not.toBeNull();
    expect(btnBox!.x, `composer bar button ${i} overflows left`).toBeGreaterThanOrEqual(composerBox!.x - 1);
    expect(btnBox!.x + btnBox!.width, `composer bar button ${i} overflows right`).toBeLessThanOrEqual(composerBox!.x + composerBox!.width + 1);
    expect(btnBox!.y, `composer bar button ${i} overflows top`).toBeGreaterThanOrEqual(composerBox!.y - 1);
    expect(btnBox!.y + btnBox!.height, `composer bar button ${i} overflows bottom`).toBeLessThanOrEqual(composerBox!.y + composerBox!.height + 1);
  }

  const crumb = page.locator('.titlebar .crumb');
  if ((await crumb.count()) > 0 && (await crumb.isVisible())) {
    const crumbBox = await crumb.boundingBox();
    expect(crumbBox, 'titlebar crumb bounding box missing').not.toBeNull();
    expect(crumbBox!.height, 'titlebar crumb wrapped onto multiple lines').toBeLessThanOrEqual(36);
  }

  const planBtn = page.locator('.composer .plan-toggle');
  if (viewportWidth < 761 && scenario === 'normal') {
    await expect(planBtn).toBeHidden();
  } else {
    const planBox = await planBtn.boundingBox();
    expect(planBox, 'plan mode bounding box missing').not.toBeNull();
    expect(planBox!.y).toBeGreaterThanOrEqual(composerBox!.y - 1);
    expect(planBox!.y + planBox!.height).toBeLessThanOrEqual(composerBox!.y + composerBox!.height + 1);
  }

  if (scenario === 'normal') {
    await expect(page.locator('.session-toolbar .st-jira')).toHaveCount(0);
    await expect(page.locator('.session-toolbar').getByRole('button', { name: 'Preview ports' })).toHaveCount(0);
    const syncText = await page.locator('.session-toolbar .st-sync').innerText();
    expect(syncText).not.toContain('0↓');
    expect(syncText).not.toContain('0↑');
  } else {
    await expect(page.getByTestId('session-jira-badge')).toContainText('ENG-4281');
    await expect(page.locator('.session-toolbar').getByRole('button', { name: 'Preview ports' })).toBeVisible();
    const syncBtn = page.locator('.session-toolbar .st-sync');
    if (viewportWidth > 440) {
      await expect(syncBtn).toContainText('3↓ 14↑');
    } else {
      await expect(syncBtn).toHaveAttribute('aria-label', /3 to pull, 14 to push/);
    }
    await expect(planBtn).toHaveAttribute('aria-pressed', 'true');
  }
}

test.beforeAll(() => {
  fs.mkdirSync(screenshotDir, { recursive: true });
});

for (const [scenario, width, height, theme] of [
  ['normal', 1440, 900, 'dark'],
  ['normal', 1440, 900, 'light'],
  ['normal', 960, 760, 'dark'],
  ['normal', 390, 844, 'dark'],
  ['normal', 390, 844, 'light'],
  ['stress', 1440, 900, 'dark'],
  ['stress', 1440, 900, 'light'],
  ['stress', 960, 760, 'dark'],
  ['stress', 390, 844, 'dark'],
] as const) {
  test(`PR 4.0 visual QA: ${scenario} chat ${width}px ${theme}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await mountApp(page, scenario, theme);
    await openPrimaryChat(page, width, scenario);
    await page.waitForTimeout(250);
    await assertChatInvariants(page, scenario, width);

    // Scroll mid-thread in normal mode so the bottom fade gradient behind the composer dock is clearly exercised.
    if (scenario === 'normal') {
      await page.locator('.chat-scroll').evaluate((el) => {
        el.scrollTop = Math.max(0, Math.floor((el.scrollHeight - el.clientHeight) * 0.65));
      });
      await page.waitForTimeout(100);
    }

    if (width === 1440 || width === 390) {
      const axe = await new AxeBuilder({ page })
        .include('.session-toolbar')
        .include('.chat-scroll')
        .include('.chat-composer')
        .withTags(['wcag2a', 'wcag2aa', 'wcag22aa'])
        .analyze();
      expect(axe.violations, `WCAG violations (${scenario} ${width} ${theme})`).toEqual([]);
    }

    await page.screenshot({ path: path.join(screenshotDir, `${scenario}-chat-${width}-${theme}.png`) });
  });
}

for (const [screen, hash, width, height, theme] of [
  ['home', '#/', 1440, 900, 'dark'],
  ['insights', '#/insights', 1440, 900, 'dark'],
  ['settings', '#settings', 1440, 900, 'dark'],
  ['insights', '#/insights', 390, 844, 'dark'],
] as const) {
  test(`PR 4.0 visual QA: ${screen} ${width}px ${theme}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await mountApp(page, screen === 'insights' ? 'stress' : 'normal', theme, hash, screen === 'insights');
    await expect(page.locator('.sk-wrap')).toHaveCount(0);
    await page.waitForTimeout(250);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow, `horizontal overflow on ${screen} ${width}px`).toBeLessThanOrEqual(0);
    await page.screenshot({ path: path.join(screenshotDir, `${screen}-${width}-${theme}.png`) });
    // A label only screen readers get, far down the page's own scroller, made the whole window
    // scroll and pushed the top bar out of it.
    const tall = await page.evaluate(() => {
      const scroller = document.querySelector('.page') ?? document.querySelector('.app')!;
      const far = document.createElement('div');
      far.style.paddingTop = '3000px';
      far.innerHTML = '<span class="sr-only">a note</span><span class="sr">a label</span>';
      scroller.append(far);
      const { scrollHeight, clientHeight } = document.documentElement;
      far.remove();
      return scrollHeight - clientHeight;
    });
    expect(tall, `the window scrolls on ${screen} ${width}px`).toBeLessThanOrEqual(0);
  });
}
