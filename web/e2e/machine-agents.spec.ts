import path from 'node:path';
import { test, expect } from './fixtures';

// Phase 2: Settings > Machines lists each agent on an SSH machine with its real setup state, and
// the install or sign-in command to run there. Ready comes only from the agent's own check.

const setup = [
  { cli: 'claude', name: 'Claude Code', state: 'ready', install: 'curl -fsSL https://claude.ai/install.sh | bash', sign_in: 'claude auth login', status_check: 'claude auth status' },
  { cli: 'codex', name: 'Codex', state: 'sign_in_required', install: 'npm install -g @openai/codex', sign_in: 'codex login --device-auth', status_check: 'codex login status' },
  { cli: 'agy', name: 'Antigravity', state: 'error', install: 'Install the Antigravity CLI for Linux from https://antigravity.google/download', sign_in: 'agy login --no-browser', status_check: 'agy login --status' },
  { cli: 'opencode', name: 'OpenCode', state: 'not_checked', install: 'curl -fsSL https://opencode.ai/install | bash', sign_in: 'opencode auth login', status_check: null },
  { cli: 'goose', name: 'Goose', state: 'broken', problem: 'Goose at /home/dev/.local/bin/goose does not start. Reinstall it.', install: 'curl goose | bash', sign_in: 'goose configure', status_check: null },
  { cli: 'aider', name: 'Aider', state: 'not_installed', install: 'python -m pip install aider-install && aider-install', sign_in: 'x', status_check: null },
];

async function machines(page: import('@playwright/test').Page, openApp: (hash: string) => Promise<void>, rows: typeof setup) {
  await page.route('**/app/app.js', (route) =>
    route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) =>
    route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
  await page.route('**/api/v1/command', (route) => {
    if (route.request().postDataJSON().type !== 'ssh_targets') return route.fallback();
    return route.fulfill({ json: {
      type: 'ssh_targets',
      targets: [{ id: 't1', name: 'devbox', host: 'devbox.example', user: 'dev', cwd: '~/app' }],
      tunnels: [], sessions: [],
      checks: { t1: { reachable: true, checked_at: new Date().toISOString(), agents: [], git: true, folder: '/home/dev/app', folder_exists: true, git_repo: true, tmux: '/usr/bin/tmux', setup: rows } },
      launch: { t1: { agents: [], blocked: 'No supported agent was found there. Install one, then press Test.' } },
    } });
  });
  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('button', { name: 'Machines', exact: true }).click();
}

test('a machine lists its agents with the state their own checks reported', async ({ page, openApp }) => {
  await machines(page, openApp, setup);
  const list = page.getByRole('list', { name: 'Agents on devbox' });
  await expect(list).toBeVisible();
  const item = (name: string) => list.getByRole('listitem').filter({ hasText: name });
  await expect(item('Claude Code')).toContainText('Ready');
  await expect(item('Codex')).toContainText('Sign-in required');
  await expect(item('Codex').locator('code')).toHaveText('codex login --device-auth');
  await expect(item('Antigravity')).toContainText('Sign-in check did not answer');
  await expect(item('Antigravity').locator('code')).toHaveText('agy login --no-browser');
  await expect(item('OpenCode')).toContainText('Installed, sign-in not checked');
  await expect(item('OpenCode')).not.toContainText('Ready');
  await expect(item('Goose')).toContainText('Needs reinstalling');
  await expect(item('Goose')).toContainText('/home/dev/.local/bin/goose does not start');
  await expect(item('Goose').locator('code')).toHaveText('curl goose | bash');
  // Agents that are not there stay folded away until asked for.
  await expect(item('Aider')).toHaveCount(0);
  await list.getByRole('button', { name: 'Install another agent (1)' }).click();
  await expect(item('Aider')).toContainText('Not installed');
  await expect(item('Aider').locator('code')).toHaveText('python -m pip install aider-install && aider-install');
  await expect(list).toContainText("Noyce copies this computer's sign-ins to other machines only when you turn on sign-in sync for that machine.");
});

test('a fresh machine offers the main agents first and folds the rest', async ({ page, openApp }) => {
  const fresh = [...setup.map((row) => ({ ...row, state: 'not_installed' })),
    { cli: 'cline', name: 'Cline', state: 'not_installed', install: 'g', sign_in: 'g', status_check: null }];
  await machines(page, openApp, fresh);
  const list = page.getByRole('list', { name: 'Agents on devbox' });
  await expect(list).toContainText('No agents found there yet.');
  await expect(list.getByRole('listitem')).toHaveCount(4);
  await expect(list.getByRole('listitem').filter({ hasText: 'Claude Code' }).locator('code')).toHaveText('curl -fsSL https://claude.ai/install.sh | bash');
  await list.getByRole('button', { name: 'Other agents (3)' }).click();
  await expect(list.getByRole('listitem')).toHaveCount(7);
});

test('a machine opens a full shell, and Run in terminal types a command into it', async ({ page, openApp }) => {
  const sent: { type: string; text?: string; session_id?: string; target_id?: string }[] = [];
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'ssh_machine_terminal') { sent.push(body); return route.fulfill({ json: { type: 'ssh_machine_terminal', target_id: 't1', terminal_id: 'machine-terminal-0123456789abcdef' } }); }
    if (body.type === 'ssh_machine_terminal_close') { sent.push(body); return route.fulfill({ json: { type: 'ssh_machine_terminal_closed', target_id: 't1' } }); }
    if (body.type === 'terminal_input') { sent.push(body); return route.fulfill({ json: { type: 'terminal_input_ack', session_id: body.session_id } }); }
    return route.fallback();
  });
  await machines(page, openApp, setup);
  await page.getByRole('button', { name: 'Run the Codex sign-in command in a terminal on devbox' }).click();
  const term = page.getByLabel('Terminal on devbox', { exact: true });
  await expect(term).toBeVisible();
  await expect(term).toContainText('A full shell on devbox');
  await expect.poll(() => sent.find((s) => s.type === 'terminal_input')).toMatchObject({ session_id: 'machine-terminal-0123456789abcdef', text: 'codex login --device-auth\r' });
  // The same shell takes the next command without opening another.
  await page.getByRole('list', { name: 'Agents on devbox' }).getByRole('button', { name: 'Run the Antigravity sign-in command in a terminal on devbox' }).click();
  await expect.poll(() => sent.filter((s) => s.type === 'terminal_input').length).toBe(2);
  expect(sent.filter((s) => s.type === 'ssh_machine_terminal')).toHaveLength(1);
  await term.getByRole('button', { name: 'End shell' }).click();
  await expect(term).toBeHidden();
  await expect.poll(() => sent.some((s) => s.type === 'ssh_machine_terminal_close' && s.target_id === 't1')).toBe(true);
});

test('an install or update on a machine asks with the exact command first', async ({ page, openApp }) => {
  const typed: string[] = [];
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'ssh_machine_terminal') return route.fulfill({ json: { type: 'ssh_machine_terminal', target_id: 't1', terminal_id: 'machine-terminal-0123456789abcdef' } });
    if (body.type === 'terminal_input') { typed.push(body.text); return route.fulfill({ json: { type: 'terminal_input_ack', session_id: body.session_id } }); }
    return route.fallback();
  });
  await machines(page, openApp, setup.map((row) => (row.cli === 'claude' ? { ...row, update: row.install } : row)));
  const list = page.getByRole('list', { name: 'Agents on devbox' });
  await list.getByRole('button', { name: 'Run the Goose reinstall command in a terminal on devbox' }).click();
  const ask = page.locator('.modal.confirm');
  await expect(ask).toContainText('Reinstall Goose?');
  await expect(ask).toContainText('on devbox');
  await expect(ask.locator('code')).toHaveText('curl goose | bash');
  await ask.getByRole('button', { name: 'Cancel' }).click();
  await expect(ask).toHaveCount(0);
  expect(typed).toEqual([]);
  await list.getByRole('button', { name: 'Update Claude Code on devbox' }).click();
  await ask.getByRole('button', { name: 'Update', exact: true }).click();
  await expect.poll(() => typed).toEqual(['curl -fsSL https://claude.ai/install.sh | bash\r']);
});

test('a machine offers its terminal before any check', async ({ page, openApp }) => {
  await page.route('**/api/v1/command', (route) => {
    if (route.request().postDataJSON().type !== 'ssh_targets') return route.fallback();
    return route.fulfill({ json: { type: 'ssh_targets', targets: [{ id: 't1', name: 'devbox', host: 'devbox.example', user: 'dev', cwd: '~/app' }], tunnels: [], sessions: [], checks: {}, launch: { t1: { agents: [], blocked: 'Not tested yet. Press Test in Settings, Machines.' } } } });
  });
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('button', { name: 'Machines', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Terminal', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Running agents' })).toHaveCount(0);
});
