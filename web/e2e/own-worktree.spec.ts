import { execFileSync } from 'node:child_process';
import { mkdir, realpath, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { test, expect } from './fixtures';
import { startDaemon } from './daemon';

// An agent that makes its own worktree and works there: the header, Changes and an opened file show
// that worktree, read from the agent's own log, and the chat's folder again once it works there.

const ID = '44444444-4444-4444-8444-444444444444';
const at = () => new Date().toISOString();

const LOGS = {
  claude: {
    file: ['claude', 'projects', '-work-shop', `${ID}.jsonl`],
    start: (cwd: string) => [
      { type: 'user', uuid: 'u1', sessionId: ID, cwd, version: '2.1.321', timestamp: at(), message: { role: 'user', content: 'Update the prices' } },
    ],
    edit: (cwd: string, file: string, n: number) => [
      { type: 'assistant', uuid: `a${n}`, sessionId: ID, cwd, timestamp: at(), message: { id: `m${n}`, role: 'assistant', model: 'claude-opus-5', content: [{ type: 'tool_use', id: `t${n}`, name: 'Edit', input: { file_path: file, old_string: 'one', new_string: 'two' } }] } },
      { type: 'user', uuid: `r${n}`, sessionId: ID, cwd, timestamp: at(), message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: `t${n}`, content: 'done' }] } },
    ],
  },
  codex: {
    file: ['codex', 'sessions', '2026', '12', '24', `rollout-2026-12-24T10-00-00-${ID}.jsonl`],
    start: (cwd: string) => [
      { timestamp: at(), type: 'session_meta', payload: { id: ID, timestamp: at(), cwd, originator: 'codex_cli_rs', cli_version: '0.162.0', source: 'cli' } },
      { timestamp: at(), type: 'event_msg', payload: { type: 'user_message', message: 'Update the prices' } },
    ],
    edit: (_cwd: string, file: string, n: number) => [
      { timestamp: at(), type: 'response_item', payload: { type: 'custom_tool_call', call_id: `t${n}`, name: 'apply_patch', input: `*** Begin Patch\n*** Update File: ${file}\n@@\n-one\n+two\n*** End Patch` } },
      { timestamp: at(), type: 'response_item', payload: { type: 'custom_tool_call_output', call_id: `t${n}`, output: 'Success' } },
    ],
  },
};

for (const [agent, log] of Object.entries(LOGS)) {
  test(`the branch and changes follow a worktree the agent made itself, ${agent}`, async ({ page }) => {
    test.setTimeout(90_000);
    page.setDefaultTimeout(10_000);
    const daemon = await startDaemon({ seedWith: async (home) => { await mkdir(path.join(home, 'work', 'shop'), { recursive: true }); } });
    try {
      const work = await realpath(path.join(daemon.home, 'work'));
      const [main, tree] = [path.join(work, 'shop'), path.join(work, 'shop-prices')];
      const git = (...args: string[]) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@example.com', ...args], { cwd: main });
      git('init', '-q', '-b', 'main');
      await writeFile(path.join(main, 'price.txt'), 'one\n');
      git('add', '.');
      git('commit', '-qm', 'first');
      git('worktree', 'add', '-q', '-b', 'feat/prices', tree);
      await writeFile(path.join(tree, 'price.txt'), 'the new price\n');
      const file = path.join(daemon.home, ...log.file);
      await mkdir(path.dirname(file), { recursive: true });
      const lines: unknown[] = log.start(main);
      const save = () => writeFile(file, `${lines.map((line) => JSON.stringify(line)).join('\n')}\n`);
      lines.push(...log.edit(main, path.join(tree, 'price.txt'), 1));
      await save();

      await page.goto(daemon.consoleUrl);
      // Chats in temp folders are tucked away.
      await page.getByRole('button', { name: /scratch or temp folder/ }).click();
      await page.getByRole('checkbox', { name: 'Show scratch, temp and agent folders' }).check();
      await page.keyboard.press('Escape');
      await page.locator('.chat-row').first().click();
      const header = page.getByRole('region', { name: 'Session Git toolbar' });
      const overview = page.getByRole('complementary', { name: 'Overview' });
      await expect(header.getByRole('button', { name: /^Git: feat\/prices/ })).toBeVisible({ timeout: 30_000 });
      await expect(overview.locator('.ov-branch')).toHaveText('feat/pricesin shop-prices');
      await page.screenshot({ path: test.info().outputPath(`${agent}.png`) });
      await overview.getByRole('button', { name: /price\.txt/ }).click();
      await expect(page.getByText('the new price')).toBeVisible();

      lines.push(...log.edit(main, path.join(main, 'price.txt'), 2));
      await save();
      await expect(header.getByRole('button', { name: /^Git: main/ })).toBeVisible({ timeout: 40_000 });
      await expect(overview.locator('.ov-branch')).toHaveText('main');
    } finally {
      await page.unrouteAll({ behavior: 'ignoreErrors' });
      await daemon.stop();
    }
  });
}
