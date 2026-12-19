// A chat whose agent ended its turn while background subagents keep running (Claude Code's
// "Waiting for 4 background agents to finish") is not working: no Working line, the composer
// shows Send, and the running subagents still show above it. Real daemon, seeded transcripts.
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { startDaemon, type Daemon } from './daemon';
import { expect, test } from './fixtures';

const PARENT = '22222222-2222-4222-8222-222222222222';
const DIR = path.join('claude', 'projects', '-work-background-demo');
const cwd = '/work/background-demo';

const ago = (seconds: number) => new Date(Date.now() - seconds * 1000).toISOString();
const line = (row: Record<string, unknown>) => JSON.stringify({ cwd, sessionId: PARENT, version: '2.1.353', gitBranch: 'main', entrypoint: 'cli', ...row });

async function seed(home: string) {
  const dir = path.join(home, DIR);
  await mkdir(path.join(dir, PARENT, 'subagents'), { recursive: true });
  // The parent starts two background agents, then ends its turn.
  await writeFile(path.join(dir, `${PARENT}.jsonl`), [
    line({ parentUuid: null, isSidechain: false, type: 'user', uuid: 'u1', timestamp: ago(60), message: { role: 'user', content: 'Review the two modules in parallel' } }),
    line({ parentUuid: 'u1', isSidechain: false, type: 'assistant', uuid: 'a1', requestId: 'r1', timestamp: ago(58), message: { model: 'claude-opus-5', id: 'm1', type: 'message', role: 'assistant', stop_reason: 'tool_use', content: [
      { type: 'tool_use', id: 't1', name: 'Agent', input: { description: 'Review module one', run_in_background: true, prompt: 'Review' } },
      { type: 'tool_use', id: 't2', name: 'Agent', input: { description: 'Review module two', run_in_background: true, prompt: 'Review' } },
    ] } }),
    line({ parentUuid: 'a1', isSidechain: false, type: 'user', uuid: 'u2', timestamp: ago(57), message: { role: 'user', content: [
      { type: 'tool_result', tool_use_id: 't1', content: [{ type: 'text', text: 'Async agent launched successfully.' }] },
      { type: 'tool_result', tool_use_id: 't2', content: [{ type: 'text', text: 'Async agent launched successfully.' }] },
    ] }, toolUseResult: { isAsync: true, status: 'async_launched' } }),
    line({ parentUuid: 'u2', isSidechain: false, type: 'assistant', uuid: 'a2', requestId: 'r2', timestamp: ago(55), message: { model: 'claude-opus-5', id: 'm2', type: 'message', role: 'assistant', stop_reason: 'end_turn', content: [{ type: 'text', text: 'Both reviews are running in the background.' }] } }),
    line({ parentUuid: 'a2', isSidechain: false, type: 'system', subtype: 'turn_duration', uuid: 's1', timestamp: ago(55), pendingBackgroundAgentCount: 2 }),
  ].join('\n') + '\n');
  // Each background agent is still running a command.
  for (const id of ['one', 'two']) {
    await writeFile(path.join(dir, PARENT, 'subagents', `agent-${id}.jsonl`), [
      line({ parentUuid: null, isSidechain: true, agentId: id, type: 'user', uuid: `${id}-u`, timestamp: ago(50), message: { role: 'user', content: `Review module ${id}` } }),
      line({ parentUuid: `${id}-u`, isSidechain: true, agentId: id, type: 'assistant', uuid: `${id}-a`, requestId: `${id}-r`, timestamp: ago(5), message: { model: 'claude-haiku-5', id: `${id}-m`, type: 'message', role: 'assistant', stop_reason: 'tool_use', content: [{ type: 'tool_use', id: `${id}-t`, name: 'Bash', input: { command: 'cargo test' } }] } }),
    ].join('\n') + '\n');
  }
}

let daemon: Daemon;
test.beforeAll(async () => { daemon = await startDaemon({ seedWith: seed }); });
test.afterAll(async () => { await daemon?.stop(); });

test('a chat whose turn ended shows Send, not Working, while its background agents run', async ({ page }) => {
  test.setTimeout(120_000);
  let id = '';
  await expect.poll(async () => {
    const r = await fetch(`${daemon.base}/api/v1/sessions`, { headers: { Authorization: `Bearer ${daemon.token}` } });
    const body = await r.json() as { sessions?: { id: string; subagents_ongoing?: number; live?: { state?: string } }[] } | { id: string; subagents_ongoing?: number; live?: { state?: string } }[];
    const rows = Array.isArray(body) ? body : body.sessions || [];
    const parent = rows.find((row) => row.id.includes(PARENT));
    id = parent?.id ?? '';
    return parent ? `${parent.subagents_ongoing}:${parent.live?.state}` : '';
  }, { timeout: 60_000 }).toBe('2:idle');
  // Treat it as a chat Noyce runs, so it has a reply box.
  await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const row of (Array.isArray(body) ? body : body.sessions) || []) row.managed = true;
    await route.fulfill({ response, json: body });
  });
  await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(id)}`);
  const chat = page.locator('section[data-pane="chat"]').first();
  await expect(chat.getByText('Both reviews are running in the background.')).toBeVisible({ timeout: 30_000 });
  await expect(chat.locator('.live-activity-pill')).toContainText('2 subagents running');
  await expect(chat.locator('.working')).toHaveCount(0);
  await expect(chat.getByRole('button', { name: 'Stop the agent' })).toHaveCount(0);
  await chat.getByPlaceholder(/^Reply/).fill('Next question');
  await expect(chat.getByRole('button', { name: 'Send', exact: true })).toBeVisible();
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});
