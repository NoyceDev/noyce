// A chat that went on with another agent keeps what it had: the files the person sent and the
// subagents, also when the messages that named them are no longer on the loaded page.
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { startDaemon } from './daemon';
import { expect, test } from './fixtures';

test('sources and subagents stay after the chat goes on with another agent', async ({ page }) => {
  const daemon = await startDaemon({ noAgents: true });
  try {
    const sent = path.join(daemon.home, 'attachments', 'h1');
    await mkdir(sent, { recursive: true });
    await writeFile(path.join(sent, 'notes.md'), 'The cart must survive a reload.');
    const shop = path.join(daemon.home, 'shop');
    await mkdir(shop);
    const db = new DatabaseSync(path.join(daemon.home, 'state.db'));
    db.exec('PRAGMA busy_timeout = 10000');
    const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
    db.prepare("INSERT INTO project(id, canonical_key, repo_root, name) VALUES ('demo', 'demo', ?, 'shop')").run(shop);
    const session = db.prepare("INSERT INTO session(id, agent, surface, project_id, title, state, parent_session_id, started_at, last_event_at) VALUES (?, ?, 'cli', 'demo', ?, 'idle', ?, ?, ?)");
    session.run('codex:a', 'codex', 'Cart', null, ago(500), ago(300));
    session.run('codex:child', 'codex', 'Look at tests', 'codex:a', ago(480), ago(470));
    session.run('antigravity:b', 'antigravity', 'Cart', null, ago(290), ago(5));
    const member = db.prepare('INSERT INTO conversation_member(host_id, conversation_id, native_id, position, agent) VALUES (?, ?, ?, ?, ?)');
    member.run('h1', 'h1', 'codex:a', 0, 'codex');
    member.run('h2', 'h1', 'antigravity:b', 1, 'antigravity');
    const event = db.prepare('INSERT INTO chat_event(event_id, session_id, turn_index, role, content, created_at) VALUES (?, ?, ?, ?, ?, ?)');
    event.run('a1', 'codex:a', 1, 'user', `Look at this\n\nAttached files:\n- ${path.join(sent, 'notes.md')}`, ago(499));
    event.run('a2', 'codex:a', 2, 'assistant', 'Looked at it.', ago(498));
    for (let i = 0; i < 200; i++) event.run(`b${i}`, 'antigravity:b', i + 1, i % 2 ? 'assistant' : 'user', `Turn ${i}`, ago(280 - i));
    db.close();
    // The daemon may already have filed the test's folder, which is in the temp folder, as one.
    await page.addInitScript(() => localStorage.setItem('noyce-show-temp-folders', 'true'));
    await page.goto(`${daemon.consoleUrl}#home`);
    const rows = page.locator('.chat-row').filter({ hasText: 'Cart' });
    await expect(rows).toHaveCount(1);
    await expect(page.locator('.chat-row').filter({ hasText: 'Look at tests' })).toHaveCount(0);
    await rows.click();
    const sources = page.locator('.overview').getByRole('button', { name: /^Sources/ });
    await expect(sources).toHaveText(/1/);
    await sources.click();
    await page.locator('.overview').getByRole('button', { name: /notes\.md/ }).click();
    await expect(page.getByText('The cart must survive a reload.')).toBeVisible();
    const reply = await page.request.get(`${daemon.base}/api/v1/sessions?include_subagents=true`, { headers: { Authorization: `Bearer ${daemon.token}` } });
    const chat = ((await reply.json()).sessions as { id: string; subagent_count: number }[]).find((it) => it.id === 'antigravity:b');
    expect(chat?.subagent_count).toBe(1);
  } finally { await daemon.stop(); }
});

test('a chat in WSL says so everywhere, also when its agent has stopped', async ({ page }) => {
  const daemon = await startDaemon({ noAgents: true });
  try {
    const db = new DatabaseSync(path.join(daemon.home, 'state.db'));
    db.exec('PRAGMA busy_timeout = 10000');
    const at = new Date(Date.now() - 60_000).toISOString();
    const project = db.prepare('INSERT INTO project(id, canonical_key, repo_root, name) VALUES (?, ?, ?, ?)');
    project.run('linux', 'linux', '\\\\wsl.localhost\\Ubuntu-22.04\\home\\a\\shop', 'shop');
    project.run('here', 'here', daemon.home, 'site');
    const session = db.prepare("INSERT INTO session(id, agent, surface, project_id, title, state, started_at, last_event_at) VALUES (?, 'codex', 'cli', ?, ?, 'idle', ?, ?)");
    session.run('codex:linux', 'linux', 'In Linux', at, at);
    session.run('codex:here', 'here', 'Right here', at, at);
    db.close();
    await page.goto(`${daemon.consoleUrl}#home`);
    const machine = page.locator('.ov-machine .machine-name');
    const bar = page.locator('.status-name');
    await page.locator('.chat-row').filter({ hasText: 'In Linux' }).click();
    await expect(machine).toContainText('WSL: Ubuntu-22.04');
    await expect(bar).toHaveText('WSL: Ubuntu-22.04');
    await page.locator('.chat-row').filter({ hasText: 'Right here' }).click();
    await expect(machine).toContainText('This computer');
    await expect(bar).toHaveText('This computer');
  } finally { await daemon.stop(); }
});
