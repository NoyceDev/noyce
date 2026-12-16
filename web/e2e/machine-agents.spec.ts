import path from 'node:path';
import { test, expect } from './fixtures';

// Phase 2: Settings > Machines lists each agent on an SSH machine with its real setup state, and
// the install or sign-in command to run there. Ready comes only from the agent's own check.

const setup = [
  { cli: 'claude', name: 'Claude Code', state: 'ready', install: 'curl -fsSL https://claude.ai/install.sh | bash', sign_in: 'claude auth login', status_check: 'claude auth status' },
  { cli: 'codex', name: 'Codex', state: 'sign_in_required', install: 'npm install -g @openai/codex', sign_in: 'codex login --device-auth', status_check: 'codex login status' },
  { cli: 'agy', name: 'Antigravity', state: 'error', install: 'Install the Antigravity CLI for Linux from https://antigravity.google/download', sign_in: 'agy login --no-browser', status_check: 'agy login --status' },
  { cli: 'opencode', name: 'OpenCode', state: 'not_checked', install: 'curl -fsSL https://opencode.ai/install | bash', sign_in: 'opencode auth login', status_check: null },
  { cli: 'aider', name: 'Aider', state: 'not_installed', install: 'python -m pip install aider-install && aider-install', sign_in: 'x', status_check: null },
];

test('a machine lists its agents with the state their own checks reported', async ({ page, openApp }) => {
  await page.route('**/app/app.js', (route) =>
    route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) =>
    route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
  await page.route('**/api/v1/command', (route) => {
    if (route.request().postDataJSON().type !== 'ssh_targets') return route.continue();
    return route.fulfill({ json: {
      type: 'ssh_targets',
      targets: [{ id: 't1', name: 'devbox', host: 'devbox.example', user: 'dev', cwd: '~/app' }],
      tunnels: [], sessions: [],
      checks: { t1: { reachable: true, checked_at: new Date().toISOString(), agents: [], git: true, folder: '/home/dev/app', folder_exists: true, git_repo: true, tmux: '/usr/bin/tmux', setup } },
    } });
  });
  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('button', { name: 'Machines', exact: true }).click();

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
  // Agents that are not there stay folded away until asked for.
  await expect(item('Aider')).toHaveCount(0);
  await list.getByRole('button', { name: 'Install another agent (1)' }).click();
  await expect(item('Aider')).toContainText('Not installed');
  await expect(item('Aider').locator('code')).toHaveText('python -m pip install aider-install && aider-install');
  await expect(list).toContainText("Noyce does not copy this computer's sign-ins");
});
