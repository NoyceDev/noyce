// Jake moves between two real computers of one person: the noyce program twice, each in a home of
// its own, the real migrations in Postgres and the real PostgREST in front of them
// (jake-account.ts). The Rust tests play every second of this against an account written in Rust;
// only this shows that the programs, the database and the clock on the wall do the same.
// Needs Docker and a built noyce (NOYCE_BINARY). Nothing leaves this machine.
import { type ChildProcess, spawn } from 'node:child_process';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer, type AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { expect, test } from '@playwright/test';
import { binaryPath } from './daemon';
import { type Account, OWNER, startAccount } from './jake-account';
import { type Away, startCloud } from './machines';

// Each has an account and computers of its own, and mostly waits for real seconds.
test.describe.configure({ mode: 'parallel' });

type Reply = Record<string, unknown> & {
  type?: string; message?: string; code?: string; recovery_code?: string; away?: string | null;
  messages?: { id: string; text: string }[];
  me?: string; removed?: string; confirm?: { staying: { id: string; key: string }[] };
  machines?: { on?: string | null; me?: string | null; list?: { id: string }[]; trouble?: string | null; account?: boolean };
};
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

class Computer {
  child?: ChildProcess;
  base = '';
  token = '';
  private constructor(readonly who: string, readonly home: string, readonly env: NodeJS.ProcessEnv) {}

  static async make(cloud: Away, account: Account, who: string, desktop: string, direct = true) {
    const home = await mkdtemp(path.join(tmpdir(), 'noyce-e2e-'));
    const devices = path.join(home, 'remote-devices', OWNER);
    await mkdir(devices, { recursive: true });
    await mkdir(path.join(home, 'bin'));
    await writeFile(path.join(devices, 'devices.json'), JSON.stringify({ desktop, approved: {} }), { mode: 0o600 });
    const session = { access_token: account.token, refresh_token: 'none', expires_at: 4_102_444_800, token_type: 'bearer', user: { id: OWNER, email: 'person@example.com' } };
    await writeFile(path.join(home, 'session.json'), JSON.stringify(session), { mode: 0o600 });
    const it = new Computer(who, home, {
      ...process.env, PATH: path.join(home, 'bin'), NOYCE_HOME: home, HOME: home, USERPROFILE: home,
      CLAUDE_CONFIG_DIR: path.join(home, 'claude'), CODEX_HOME: path.join(home, 'codex'), NOYCE_DISABLE_WSL: '1', NOYCE_AUTO_UPDATE: '0',
      NOYCE_SUPABASE_URL: account.url(who), NOYCE_SUPABASE_KEY: account.key, NOYCE_TEST_ALLOW_LOOPBACK_HTTP: '1',
      NOYCE_REMOTE_RELAY_URL: direct ? `ws://${cloud.url}/relay` : 'ws://127.0.0.1:9/relay', NOYCE_TEST_LEASE_API: `http://${cloud.url}`, HTTPS_PROXY: `http://${cloud.url}`, COMPUTERNAME: who.toUpperCase(),
    });
    try { await it.start(); } catch (error) { await it.remove(); throw error; }
    return it;
  }

  /** Starts Noyce in its home, also once more after it ended. */
  async start() {
    const free = createServer();
    await new Promise<void>((resolve) => free.listen(0, '127.0.0.1', resolve));
    const { port } = free.address() as AddressInfo;
    await new Promise((resolve) => free.close(resolve));
    const file = path.join(this.home, 'daemon.json');
    await rm(file, { force: true });
    this.child = spawn(binaryPath(), ['daemon', '--port', String(port)], { env: this.env, stdio: 'ignore' });
    const up = async () => {
      const info = JSON.parse(await readFile(file, 'utf8')) as { port: number; token: string };
      [this.base, this.token] = [`http://127.0.0.1:${info.port}`, info.token];
      return (await fetch(`${this.base}/health`, { headers: { Authorization: `Bearer ${this.token}` } })).ok;
    };
    await seconds('Noyce to start', () => up().catch(() => false), 30);
  }

  async ask(request: Record<string, unknown>): Promise<Reply> {
    const reply = await fetch(`${this.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${this.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify(request) });
    return await reply.json() as Reply;
  }
  jake(op: string, more: Record<string, unknown> = {}) { return this.ask({ type: 'jake', op, ...more }); }
  devices(op: string, more: Record<string, unknown> = {}) { return this.ask({ type: 'jake_devices', op, ...more }); }
  async say(what: string) {
    const said = await this.jake('say', { id: what.replaceAll(' ', '-'), text: `This is ${what}.` });
    expect(said.type, JSON.stringify(said)).not.toBe('error');
  }
  /** Turns Remote on, as Settings does. */
  async remote() {
    const reply = await fetch(`${this.base}/api/v1/remote/devices`, { method: 'POST', headers: { Authorization: `Bearer ${this.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'enable_account_access', remote_access_confirmed: true }) });
    expect(await reply.json()).toMatchObject({ account_access: true });
    expect(await this.ask({ type: 'remote_toggle_set', enabled: true, auto_on_lock: false })).toMatchObject({ enabled: true });
  }
  /** How often it knows a message. */
  async knows(id: string) { return ((await this.jake('thread')).messages ?? []).filter((it) => it.text === `This is ${id}.`).length; }
  async has() {
    const { machines } = await this.jake('state');
    return Boolean(machines?.me) && machines?.on === machines?.me;
  }
  /** Ends it as a crash or a power cut does, or as a person who quits. */
  async end(signal: 'SIGKILL' | 'SIGTERM') {
    const child = this.child!;
    if (child.exitCode !== null || child.signalCode !== null) return;
    const gone = new Promise((resolve) => child.once('exit', resolve));
    child.kill('SIGCONT');
    child.kill(signal);
    await gone;
  }
  async remove() {
    await this.end('SIGKILL');
    await rm(this.home, { recursive: true, force: true, maxRetries: 5 });
  }
}

/** Waits until it is so, and says how many seconds that took. */
async function seconds(what: string, ready: () => Promise<boolean>, most: number) {
  const began = Date.now();
  while (!(await ready())) {
    if (Date.now() - began > most * 1_000) throw new Error(`${what} took more than ${most} seconds`);
    await wait(200);
  }
  return (Date.now() - began) / 1_000;
}

/**
 * Two computers of one account, with Jake on the first one, and what cleans up after them. `gone`
 * more of the person's are devices of his too and are off for good. Without `direct` the computers
 * do not reach each other, and every word goes through the account.
 */
async function together({ gone = [], direct = true }: { gone?: string[]; direct?: boolean } = {}) {
  const cloud = await startCloud();
  const account = await startAccount(`http://${cloud.url}`);
  const all: Computer[] = [];
  const clean = async () => { await Promise.all(all.map((it) => it.remove())); cloud.stop(); await account.stop(); };
  try {
    for (const [who, desktop] of [['one', 'a'], ['two', 'b']]) all.push(await Computer.make(cloud, account, who, desktop.repeat(32), direct));
    const [one, two] = all;
    await one.jake('meet', { on: true });
    await one.say('one');
    // He moves into the account by himself, a short while after the person is signed in.
    await seconds('the move into the account', async () => account.sql('select count(*) from public.noyce_jake_items;') !== '0', 30);
    const joins = async (it: Computer) => {
      const { code } = await it.devices('join');
      await one.devices('approve', { code });
      return (await it.devices('look')).me!;
    };
    await joins(two);
    await seconds('the second computer to know him', async () => await two.knows('one') === 1, 40);
    const lost: string[] = [];
    for (const [at, who] of gone.entries()) {
      const it = await Computer.make(cloud, account, who, 'cd'[at].repeat(32), direct);
      all.push(it);
      lost.push(await joins(it));
      await it.end('SIGKILL');
    }
    expect([await one.has(), await two.has()]).toEqual([true, false]);
    return { account, one, two, lost, clean };
  } catch (error) { await clean(); throw error; }
}
const holder = (account: Account) => account.sql('select epoch, released from public.noyce_jake_holder;');

test('a computer that is killed is followed within 45 seconds, and gets him back when it is there again', async () => {
  test.setTimeout(300_000);
  const { account, one, two, clean } = await together();
  try {
    // What the person says on either computer is on both. He answers nothing: there is no agent.
    await one.say('two');
    await seconds('a message to be on the other computer', async () => await two.knows('two') === 1, 6);
    // Without a way from one to the other it is found at the next look, every ten seconds.
    await two.say('three');
    await seconds('a message left on the other computer', async () => await one.knows('three') === 1, 13);
    // So is what the agent of a chat there leaves him. It is his to show, not the person's word.
    expect((await two.jake('chat_note', { id: 'four', text: 'This is four.' })).type).not.toBe('error');
    await seconds('a note of a chat on the other computer', async () => await one.knows('four') === 1, 13);
    const note = (await one.jake('thread')).messages!.find((it) => it.text === 'This is four.') as unknown as { mine: boolean; about: string };
    expect([note.mine, note.about]).toEqual([false, 'chat']);

    // The idle cost, on the wire: small questions, and nothing written. This test looked at his
    // chat until now, and a computer asks more often for a minute after that.
    await wait(66_000);
    const [from, position] = [account.asked.length, account.sql('select position from public.noyce_jake_holder;')];
    await wait(21_000);
    // Whether a device was lost is asked beside him, and is not his.
    const asked = account.asked.slice(from).filter((it) => it.path !== 'rpc/noyce_lost_state');
    const waits = asked.filter((it) => it.who === 'two').map((it) => it.path);
    expect(new Set(waits)).toEqual(new Set(['rpc/noyce_jake_home']));
    expect(waits.length).toBeLessThanOrEqual(3);
    expect(new Set(asked.filter((it) => it.who === 'one').map((it) => it.path))).toEqual(new Set(['rpc/noyce_jake_beat']));
    expect(account.sql('select position from public.noyce_jake_holder;')).toBe(position);

    await one.say('last');
    await wait(2_500);
    await one.end('SIGKILL');
    const took = await seconds('the other computer to have him', () => two.has(), 50);
    test.info().annotations.push({ type: 'dead computer', description: `${took.toFixed(1)} s` });
    expect(took).toBeGreaterThan(20);
    expect(took).toBeLessThanOrEqual(46);
    expect(await two.knows('last')).toBe(1);
    await two.say('while away');

    await one.start();
    const back = await seconds('him to be back on the first computer', () => one.has(), 40);
    test.info().annotations.push({ type: 'back on the first', description: `${back.toFixed(1)} s` });
    await seconds('what was said meanwhile', async () => await one.knows('while away') === 1, 5);
    for (const id of ['one', 'two', 'three', 'last', 'while away']) expect(await one.knows(id), id).toBe(1);
    expect(await two.has()).toBe(false);
    // Nothing that can be read got there.
    expect(account.sql(`select count(*) from public.noyce_jake_items where encode(sealed,'escape') like '%This is%';`)).toBe('0');
  } finally { await clean(); }
});

test('a computer that quits hands him over in seconds, and one that slept writes nothing', async () => {
  test.setTimeout(240_000);
  const { account, one, two, clean } = await together();
  try {
    await one.say('last');
    await one.end('SIGTERM');
    expect(holder(account)).toBe('1|t');
    const took = await seconds('the other computer to have him', () => two.has(), 15);
    test.info().annotations.push({ type: 'quit', description: `${took.toFixed(1)} s` });
    expect(await two.knows('last')).toBe(1);

    // The other one stands still, as in sleep, and the first one is started and takes him.
    two.child!.kill('SIGSTOP');
    await one.start();
    await seconds('the first computer to have him', () => one.has(), 50);
    await one.say('at night');
    await wait(2_500);
    const from = account.asked.length;
    two.child!.kill('SIGCONT');
    await two.say('in the morning');
    await seconds('its message to be with him', async () => await one.knows('in the morning') === 1, 10);
    await seconds('it to know what he did', async () => await two.knows('at night') === 1, 10);
    const wrote = account.asked.slice(from).filter((it) => it.who === 'two' && it.path === 'rpc/noyce_jake_put_all' && it.status < 300);
    expect(wrote).toEqual([]);
    expect([await one.has(), await two.has()]).toEqual([true, false]);

    // The whole account is away for a moment: he goes on, and says so only when it lasts.
    account.down(true);
    await wait(8_000);
    expect(await one.has()).toBe(true);
    account.down(false);
    await one.say('after that');
    await seconds('a message after that', async () => await two.knows('after that') === 1, 20);
  } finally { await clean(); }
});

test('what the person wrote arrives once, although a device was removed while it waited', async () => {
  test.setTimeout(300_000);
  const { account, one, two, lost, clean } = await together({ gone: ['three', 'four'], direct: false });
  const removes = async (on: Computer, device: string) => {
    const { confirm } = await on.devices('remove', { device });
    const done = await on.devices('remove', { device, keep: confirm!.staying.map(({ id, key }) => ({ id, key })) });
    expect(done.removed, JSON.stringify(done)).toBe(device);
  };
  const took = (from: number, name: string) => async () => account.asked.slice(from).some((it) => it.path === `rpc/noyce_jake_${name}` && it.status < 300);
  try {
    // It waits in the account while he stands still.
    one.child!.kill('SIGSTOP');
    let from = account.asked.length;
    await two.say('in the account');
    await seconds('the account to have it', took(from, 'send'), 15);
    await removes(two, lost[0]);
    one.child!.kill('SIGCONT');
    await seconds('what waited in the account', async () => await one.knows('in the account') === 1, 40);
    await seconds('him to be on the first computer', () => one.has(), 60);

    // It is still on the computer that goes off. By the time that one is on again, everything is
    // sealed with the next key and nothing older is read any more.
    const held = account.hold(/^rpc\/noyce_jake_send$/, 'two');
    await two.say('kept there');
    await held.arrived;
    await two.end('SIGKILL');
    from = account.asked.length;
    await removes(one, lost[1]);
    await seconds('nothing older to be read any more', took(from, 'put_roster'), 90);
    held.release();
    expect(await one.knows('kept there')).toBe(0);
    await two.start();
    await seconds('what was kept there', async () => await one.knows('kept there') === 1, 60);

    await wait(12_000);
    expect([await one.knows('in the account'), await one.knows('kept there')]).toEqual([1, 1]);
    expect(account.sql('select count(*) from public.noyce_jake_inbox where taken_at is null;')).toBe('0');
  } finally { await clean(); }
});

test('he finds a chat on the other computer, does what was asked there, and brings its answer from wherever he is', async () => {
  test.setTimeout(240_000);
  const { one, two, clean } = await together();
  const write = (it: Computer, run: (db: DatabaseSync) => void) => {
    const db = new DatabaseSync(path.join(it.home, 'state.db'));
    try { db.exec('PRAGMA busy_timeout = 10000'); run(db); } finally { db.close(); }
  };
  const at = (seconds: number) => new Date(Date.now() + seconds * 1_000).toISOString();
  const says = (it: Computer, id: string, title: string, text: string, when: string) => write(it, (db) => {
    db.prepare("INSERT OR IGNORE INTO project(id, canonical_key, repo_root, name) VALUES ('bakery', 'bakery', '/work/bakery', 'bakery')").run();
    db.prepare("INSERT INTO session(id, agent, surface, project_id, title, state, started_at, last_event_at) VALUES (?, 'codex', 'cli', 'bakery', ?, 'idle', ?, ?) ON CONFLICT(id) DO UPDATE SET last_event_at = excluded.last_event_at").run(id, title, when, when);
    db.prepare("INSERT INTO chat_event(event_id, session_id, turn_index, role, content, created_at) VALUES (?, ?, ?, 'assistant', ?, ?)").run(`${id}-${when}`, id, Date.parse(when), text, when);
  });
  try {
    says(two, 'codex:oven', 'Oven plan', 'Compare the sourdough suppliers.', at(-60));
    says(two, 'codex:shelf', 'Shelf plan', 'Two shelves.', at(-50));
    write(one, (db) => db.prepare("INSERT INTO jake_session(run_id, kind, agent, started_at) VALUES ('his', 'chat', 'codex', ?)").run(at(0)));
    const uses = async (tool: string, args: Record<string, unknown>) => {
      const reply = await one.ask({ type: 'jake_agent', session_id: 'his', tool, args }) as Reply & { text?: string };
      return reply.text ?? `error: ${reply.message}`;
    };
    let there = { id: '', name: '' };
    await seconds('the first computer to learn the approved peer', async () => {
      const machines = (await one.jake('state')).machines as { me?: string; list?: { id: string; name: string }[] } | undefined;
      const peer = machines?.list?.find((it) => it.id !== machines.me);
      if (!peer?.name) return false;
      there = peer;
      return true;
    }, 40);
    // Without Remote there is no line between them, and he says so.
    expect(await uses('noyce_chat', { op: 'list', text: 'oven' })).toContain(`cannot reach ${there.name} directly. Turn on Remote on both.`);
    for (const it of [one, two]) await it.remote();
    const line = await seconds('a line to the other computer', async () => !(await uses('noyce_chat', { op: 'list', text: 'oven' })).includes('missing in this list'), 60);
    test.info().annotations.push({ type: 'a line', description: `${line.toFixed(1)} s` });
    // By name, and by what was said in it.
    for (const text of ['oven', 'sourdough']) {
      const found = await uses('noyce_chat', { op: 'list', text });
      expect(found).toContain('codex:oven');
      expect(found).toContain(`runs on ${there.name}`);
      expect(found).not.toContain('Shelf plan');
    }
    expect(await uses('noyce_chat', { op: 'read', chat: 'Oven plan' })).toContain('Compare the sourdough suppliers.');
    expect(await uses('noyce_app', { command: 'chat_presentation', with: { session_id: 'Shelf plan', action: 'rename', title: 'Two shelves' } })).not.toContain('error');
    expect(await uses('noyce_chat', { op: 'list', on: there.name })).toContain('Two shelves');
    expect(await uses('noyce_running', { on: there.name })).not.toContain('error');

    // An answer to come, as he leaves it when he wrote there.
    const waits = (it: Computer, chat: string, title: string) => write(it, (db) => {
      const { lastInsertRowid: id } = db.prepare("INSERT INTO jake_event(source, kind, external_id, title, labels_json, payload_redacted, updated_at, seen_at) VALUES ('local', 'approval_waiting', ?, ?, '[]', 'Codex', ?, ?)").run(`chat:${chat}?on=${there.id}`, title, at(0), at(0));
      db.prepare("INSERT INTO jake_brief_item(event_id, kind, created_at) VALUES (?, 'working', ?)").run(id, at(0));
    });
    const told = async (it: Computer, text: string) => ((await it.jake('thread')).messages ?? []).filter((m) => m.text === text).length;
    waits(one, 'codex:oven', 'Oven plan');
    says(two, 'codex:oven', 'Oven plan', 'Two more compared.', at(1));
    await seconds('the answer from the other computer', async () => await told(one, 'Done: Oven plan.\n\nTwo more compared.') === 1, 30);
    // He moves to the computer the chat is on, and still knows whose answer he waits for.
    waits(one, 'codex:shelf', 'Two shelves');
    await one.say('last');
    await seconds('the last word to be on the other computer', async () => await two.knows('last') === 1, 15);
    await one.end('SIGTERM');
    await seconds('him to be on the other computer', () => two.has(), 30);
    says(two, 'codex:shelf', 'Two shelves', 'Three now.', at(1));
    await seconds('the answer where he is now', async () => await told(two, 'Done: Two shelves.\n\nThree now.') === 1, 30);
    expect(await told(two, 'Done: Oven plan.\n\nTwo more compared.')).toBe(1);
  } finally { await clean(); }
});
