import type { Page } from '@playwright/test';

// A made-up SSH machine for the README clips: "build-box" at a documentation address. Its replies
// are answered here in the page, so nothing connects anywhere.
const SETUP = [
  { cli: 'claude', name: 'Claude Code', state: 'ready', install: 'curl -fsSL https://claude.ai/install.sh | bash', sign_in: 'claude auth login', status_check: 'claude auth status' },
  { cli: 'codex', name: 'Codex', state: 'sign_in_required', install: 'npm install -g @openai/codex', sign_in: 'codex login --device-auth', status_check: 'codex login status' },
  { cli: 'agy', name: 'Antigravity', state: 'not_installed', install: 'Install the Antigravity CLI for Linux from https://antigravity.google/download', sign_in: 'agy login --no-browser', status_check: 'agy login --status' },
  { cli: 'opencode', name: 'OpenCode', state: 'not_installed', install: 'curl -fsSL https://opencode.ai/install | bash', sign_in: 'opencode auth login', status_check: null },
];
const TERMINAL = 'machine-terminal-5f1c2a9d0b7e4c31';
const PROMPT = '\x1b[32mdev@build-box\x1b[0m:\x1b[34m~/storefront\x1b[0m$ ';
const REPLIES: Record<string, string> = {
  'git status -sb': '## \x1b[32mmain\x1b[0m...\x1b[31morigin/main\x1b[0m\r\n',
  'codex --version': 'codex-cli 0.178.0\r\n',
};

/** A pretend shell on build-box: echoes what is typed and answers a few commands. */
export async function fakeMachine(page: Page) {
  let screen = PROMPT;
  let line = '';
  const bytes = (s: string) => Array.from(new TextEncoder().encode(s));
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    switch (body.type) {
      case 'ssh_targets':
        return route.fulfill({ json: {
          type: 'ssh_targets',
          targets: [{ id: 't1', name: 'build-box', host: '203.0.113.10', user: 'dev', cwd: '~/storefront' }],
          tunnels: [], sessions: [],
          checks: { t1: { reachable: true, checked_at: new Date(Date.now() - 120_000).toISOString(), agents: [{ id: 'claude', path: '/home/dev/.local/bin/claude', signed_in: 'yes' }, { id: 'codex', path: '/usr/local/bin/codex', signed_in: 'no' }], git: true, folder: '/home/dev/storefront', folder_exists: true, git_repo: true, tmux: '/usr/bin/tmux', system: 'Linux x86_64', setup: SETUP } },
        } });
      case 'ssh_machine_terminal':
        return route.fulfill({ json: { type: 'ssh_machine_terminal', target_id: 't1', terminal_id: TERMINAL } });
      case 'terminal_input': {
        if (body.session_id !== TERMINAL) return route.fallback();
        for (const ch of String(body.text)) {
          if (ch === '\r') {
            const cmd = line.trim();
            line = '';
            // A command that starts an agent's sign-in keeps running; others answer and give the prompt back.
            screen += '\r\n' + (cmd.startsWith('codex login') ? '' : (REPLIES[cmd] ?? '') + PROMPT);
          } else if (ch === '\x7f') {
            if (line) { line = line.slice(0, -1); screen += '\b \b'; }
          } else { line += ch; screen += ch; }
        }
        return route.fulfill({ json: { type: 'terminal_input_ack', session_id: TERMINAL } });
      }
      case 'terminal_screen': {
        if (body.session_id !== TERMINAL) return route.fallback();
        const all = bytes(screen);
        const after = typeof body.after === 'number' ? body.after : 0;
        return route.fulfill({ json: { type: 'terminal_screen', session_id: TERMINAL, terminal_data: all.slice(after), cursor: all.length, reset: after === 0 } });
      }
      default:
        return route.fallback();
    }
  });
}

