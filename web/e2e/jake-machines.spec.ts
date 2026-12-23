// Jake on two computers of the same person: he runs on one, the other has the same conversation,
// and he moves over with everything when that one is the better place.
import { DatabaseSync } from 'node:sqlite';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { binaryPath, type Daemon } from './daemon';
import { expect, test } from './fixtures';
import { type Away, startCloud, startComputer } from './machines';

const DESK = 'd'.repeat(32);
const SERVER = 'a'.repeat(32);
// A release binary never talks to an account without HTTPS, so not to this one.
test.skip(/release/.test(binaryPath()), 'needs a debug build');

let cloud: Away;
let desk: Daemon;
let server: Daemon;

const jake = async (at: Daemon, op: string, more: Record<string, unknown> = {}) => {
  const reply = await fetch(`${at.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${at.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake', op, ...more }) });
  return await reply.json();
};
const on = async (at: Daemon) => (await jake(at, 'state')).machines?.on;
const remoteOn = async (at: Daemon) => {
  const reply = await fetch(`${at.base}/api/v1/remote/toggle`, { method: 'POST', headers: { Authorization: `Bearer ${at.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ enabled: true }) });
  expect(reply.ok, await reply.text()).toBe(true);
};

const git = (at: string, ...args: string[]) => execFileSync('git', ['-c', 'user.name=Test', '-c', 'user.email=test@example.com', ...args], { cwd: at, encoding: 'utf8' }).trim();

/** The same project on two computers. */
function twoClones() {
  const root = mkdtempSync(path.join(tmpdir(), 'noyce-e2e-clones-'));
  git(root, 'init', '--quiet', '--bare', '--initial-branch=main', 'origin.git');
  for (const name of ['one', 'two']) git(root, 'clone', '--quiet', 'origin.git', name);
  const [one, two] = [path.join(root, 'one'), path.join(root, 'two')];
  git(one, 'checkout', '--quiet', '-B', 'main');
  writeFileSync(path.join(one, 'cart.txt'), 'cart\n');
  git(one, 'add', '.');
  git(one, 'commit', '--quiet', '-m', 'start');
  git(one, 'push', '--quiet', 'origin', 'main');
  git(two, 'pull', '--quiet', 'origin', 'main');
  // Where it comes from is what makes it the same project on both.
  for (const clone of [one, two]) git(clone, 'remote', 'set-url', 'origin', 'https://git.invalid/shop/cart.git');
  return { root, one, two };
}

function database(at: Daemon): DatabaseSync {
  const db = new DatabaseSync(path.join(at.home, 'state.db'));
  db.exec('PRAGMA busy_timeout = 10000');
  return db;
}

function knows(at: Daemon, repo: string): void {
  const db = database(at);
  db.prepare("INSERT INTO project(id, canonical_key, repo_root, name) VALUES ('shop', 'shop', ?, 'shop')").run(repo);
  db.close();
}

/** A ticket he has worked on, with something in its folder that no commit has. */
function workOn(at: Daemon, repo: string): string {
  knows(at, repo);
  const root = path.join(at.home, 'worktrees');
  const tree = path.join(root, 'shop-41');
  mkdirSync(path.join(root, 'records'), { recursive: true });
  git(repo, 'worktree', 'add', '--quiet', '-b', 'shop-41', tree);
  writeFileSync(path.join(tree, 'cart.txt'), 'cart, half done\n');
  const now = new Date().toISOString();
  writeFileSync(path.join(root, 'records', 'run-41.json'), JSON.stringify({ session_id: 'run-41', repo, path: tree, cwd: tree, branch: 'shop-41', base_branch: 'main', base_commit: git(repo, 'rev-parse', 'main'), created_at: now }));
  const db = database(at);
  db.prepare("INSERT INTO jake_task(id, source, external_id, project_id, ticket_key, title, body_redacted, template, status, created_at, updated_at) VALUES ('t41', 'linear', 'x41', 'shop', 'SHOP-41', 'Cart loses items', '', 'fix', 'drafted', ?, ?)").run(now, now);
  db.prepare("INSERT INTO jake_step(id, task_id, kind, seq, agent, run_id, started_at, finished_at, verdict) VALUES ('t41/1', 't41', 'implement', 1, 'codex', 'run-41', ?, ?, 'done')").run(now, now);
  db.close();
  return 'run-41';
}

/** What is in the folder of that ticket, on this computer. */
function folderOf(at: Daemon, run: string): string {
  const record = path.join(at.home, 'worktrees', 'records', `${run}.json`);
  return existsSync(record) ? readFileSync(path.join(JSON.parse(readFileSync(record, 'utf8')).path, 'cart.txt'), 'utf8') : '';
}

test.beforeAll(async () => {
  cloud = await startCloud();
  [desk, server] = await Promise.all([startComputer(cloud, DESK, 'Desk'), startComputer(cloud, SERVER, 'Server')]);
  await Promise.all([desk, server].map(remoteOn));
});
test.afterAll(async () => { await Promise.all([desk?.stop(), server?.stop()]); cloud?.stop(); });

test('he moves to the better computer with everything he has', async () => {
  test.setTimeout(180_000);
  await jake(desk, 'settings', { settings: { enabled: true, sources: [] } });
  await jake(desk, 'memory', { about: 'me', text: '# Me\n\n- Likes short answers\n' });
  const db = new DatabaseSync(path.join(desk.home, 'state.db'));
  db.exec('PRAGMA busy_timeout = 10000');
  const now = new Date().toISOString();
  db.prepare("INSERT INTO jake_message(id, text, created_at, session_id) VALUES ('m1', 'put milk on the list', ?, '')").run(now);
  db.prepare("INSERT INTO jake_list_item(list, text, created_at) VALUES ('today', 'Milk', ?)").run(now);
  db.close();
  await jake(server, 'memory', { about: 'me', text: 'What the server knew' });

  // Added on one, let in on the other.
  await expect.poll(async () => (await jake(desk, 'computers')).computers?.find((it: { id: string }) => it.id === SERVER)?.remote, { timeout: 60_000 }).toBe(true);
  expect(await jake(desk, 'add_computer', { computer: 'Server' })).not.toHaveProperty('message');
  await expect.poll(async () => (await jake(server, 'state')).machines.asks?.name, { timeout: 60_000 }).toBe('Desk');
  expect((await jake(server, 'state')).lists).toEqual([]);
  await jake(server, 'allow_computer', { on: true });
  await expect.poll(async () => (await jake(server, 'state')).lists?.[0]?.text, { timeout: 60_000 }).toBe('Milk');
  expect(await on(desk)).toBe(DESK);
  expect(await on(server)).toBe(DESK);
  const memory = path.join(server.home, 'memory', 'me.md');
  await expect.poll(() => existsSync(memory) && readFileSync(memory, 'utf8')).toContain('short answers');

  // What is done on the other one is done where he is.
  await jake(server, 'tick', { id: 1, done: true });
  expect((await jake(desk, 'state')).lists[0].done_at).not.toBeNull();

  // The server becomes the better place: he goes there, and the desk passes on.
  await jake(desk, 'first_computer', { computer: SERVER });
  await expect.poll(() => on(desk), { timeout: 60_000 }).toBe(SERVER);
  await expect.poll(() => on(server)).toBe(SERVER);
  const thread = await jake(desk, 'thread');
  expect(thread.messages.map((it: { text: string }) => it.text)).toEqual(['put milk on the list']);
  await jake(desk, 'memory', { about: 'me', text: '# Me\n\n- Said at the desk\n' });
  expect(readFileSync(memory, 'utf8')).toContain('Said at the desk');

  // Taken off the list, the desk has no Jake any more, and the server is alone again.
  await jake(server, 'remove_computer', { computer: DESK });
  await expect.poll(async () => (await jake(server, 'state')).machines.on, { timeout: 30_000 }).toBeUndefined();
  await expect.poll(async () => (await jake(desk, 'state')).settings.enabled, { timeout: 30_000 }).toBe(false);
  expect((await jake(server, 'state')).settings.enabled).toBe(true);
  // What was his is not left behind there.
  expect((await jake(desk, 'state')).lists).toEqual([]);
  expect((await jake(desk, 'thread')).messages).toEqual([]);
  expect(existsSync(path.join(desk.home, 'memory', 'me.md'))).toBe(false);
});

test('when his computer dies the other one goes on with his work', async () => {
  test.setTimeout(240_000);
  const repo = twoClones();
  // Git is needed here. No agent starts: the ticket waits for the person.
  const withGit = { noAgents: false };
  const [here, there] = await Promise.all([startComputer(cloud, 'b'.repeat(32), 'Laptop', withGit), startComputer(cloud, 'c'.repeat(32), 'Tower', withGit)]);
  try {
    await Promise.all([here, there].map(remoteOn));
    await jake(here, 'settings', { settings: { enabled: true, sources: [] } });
    const run = workOn(here, repo.one);
    knows(there, repo.two);
    await expect.poll(async () => (await jake(here, 'computers')).computers?.find((it: { name: string }) => it.name === 'Tower')?.remote, { timeout: 60_000 }).toBe(true);
    await jake(here, 'add_computer', { computer: 'Tower' });
    await expect.poll(async () => (await jake(there, 'state')).machines.asks?.name, { timeout: 60_000 }).toBe('Laptop');
    await jake(there, 'allow_computer', { on: true });
    const packed = path.join(there.home, 'jake-work');
    await expect.poll(() => existsSync(packed) && readdirSync(packed).length, { timeout: 90_000 }).toBe(1);

    await here.stop();
    // The relay forgets a holder that stopped after a minute; the test does not wait for that.
    cloud.leases.clear();
    expect((await jake(there, 'state')).away).toBeTruthy();
    await expect.poll(() => on(there), { timeout: 150_000 }).toBe('c'.repeat(32));
    await expect.poll(() => folderOf(there, run), { timeout: 30_000 }).toContain('half done');
  } finally {
    await Promise.all([here.stop(), there.stop()]);
    rmSync(repo.root, { recursive: true, force: true });
  }
});
