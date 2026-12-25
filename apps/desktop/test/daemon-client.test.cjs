const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const http = require('node:http');
const { readDaemon } = require('../dist/daemon-client.js');

test('discovers only a healthy daemon with valid local metadata', async () => {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'noyce-daemon-test-'));
  const token = 'a'.repeat(64);
  const server = http.createServer((request, response) => {
    response.writeHead(request.url === '/health' && request.headers.authorization === `Bearer ${token}` ? 200 : 401);
    response.end();
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  try {
    const port = server.address().port;
    await fs.writeFile(path.join(dir, 'daemon.json'), JSON.stringify({port, token}));
    assert.equal(await readDaemon(dir), `http://127.0.0.1:${port}/?token=${token}`);
    await fs.writeFile(path.join(dir, 'daemon.json'), JSON.stringify({port, token: 'b'.repeat(64)}));
    assert.equal(await readDaemon(dir), null);
    await fs.writeFile(path.join(dir, 'daemon.json'), '{malformed');
    assert.equal(await readDaemon(dir), null);
  } finally {
    await new Promise(resolve => server.close(resolve));
    await fs.rm(dir, {recursive: true, force: true});
  }
});


test('data home preserves existing history and honors the new override first', async () => {
  const { dataHome } = require('../dist/daemon-client.js');
  const root = await fs.mkdtemp(path.join(os.tmpdir(), 'noyce-home-test-'));
  try {
    assert.equal(dataHome({}, root), path.join(root, '.noyce'));
    // Not moved yet: the Gnomcode folder is still the data folder.
    await fs.mkdir(path.join(root, '.gnomcode'));
    assert.equal(dataHome({}, root), path.join(root, '.gnomcode'));
    await fs.mkdir(path.join(root, '.spawnt'));
    assert.equal(dataHome({}, root), path.join(root, '.spawnt'));
    // Moved: .noyce wins, as in the daemon.
    await fs.mkdir(path.join(root, '.noyce'));
    assert.equal(dataHome({}, root), path.join(root, '.noyce'));
    assert.equal(dataHome({SPAWNT_HOME:' /legacy '}, root), '/legacy');
    assert.equal(dataHome({GNOMCODE_HOME:' /old ',SPAWNT_HOME:'/legacy'}, root), '/old');
    assert.equal(dataHome({NOYCE_HOME:' /new ',GNOMCODE_HOME:'/old'}, root), '/new');
  } finally { await fs.rm(root, {recursive:true,force:true}); }
});

test('daemonRequest sends optional JSON POST body cleanly', async () => {
  const { daemonRequest } = require('../dist/daemon-client.js');
  const token = 'c'.repeat(64);
  let received = null;
  const server = http.createServer((request, response) => {
    let raw = '';
    request.on('data', chunk => { raw += chunk; });
    request.on('end', () => {
      received = { method: request.method, url: request.url, contentType: request.headers['content-type'], body: JSON.parse(raw) };
      response.writeHead(200, { 'Content-Type': 'application/json' });
      response.end(JSON.stringify({ enabled: true, effective_enabled: true }));
    });
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  try {
    const port = server.address().port;
    const reply = await daemonRequest(`http://127.0.0.1:${port}/?token=${token}`, 'POST', '/api/v1/remote/toggle', 2000, { enabled: true });
    assert.deepEqual(reply, { enabled: true, effective_enabled: true });
    assert.equal(received.method, 'POST');
    assert.equal(received.url, '/api/v1/remote/toggle');
    assert.equal(received.contentType, 'application/json');
    assert.deepEqual(received.body, { enabled: true });
  } finally {
    await new Promise(resolve => server.close(resolve));
  }
});

test('a stale daemon.json naming a live, unrelated PID does not stop the daemon from starting', async () => {
  const { readDaemon, startDaemon } = require('../dist/daemon-client.js');
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'noyce-daemon-stale-'));
  const token = 'd'.repeat(64);
  const server = http.createServer((request, response) => { response.writeHead(request.headers.authorization === `Bearer ${token}` ? 200 : 401); response.end(); });
  try {
    // Left by a daemon killed with taskkill /F; its PID now belongs to this test process.
    await fs.writeFile(path.join(dir, 'daemon.json'), JSON.stringify({ pid: process.pid, port: 1, token: 'e'.repeat(64), started_at: new Date().toISOString() }));
    let spawns = 0;
    const spawnDaemon = () => {
      spawns++;
      server.listen(0, '127.0.0.1', () => fs.writeFile(path.join(dir, 'daemon.json'), JSON.stringify({ pid: process.pid, port: server.address().port, token, started_at: new Date().toISOString() })));
      return { exitedEarly: () => false };
    };
    const url = await startDaemon(spawnDaemon, () => readDaemon(dir), 5000, 20);
    assert.equal(spawns, 1);
    assert.match(url ?? '', new RegExp(`token=${token}$`));
  } finally {
    await new Promise(resolve => server.close(() => resolve()));
    await fs.rm(dir, { recursive: true, force: true });
  }
});

test('a daemon copy that exits early is started once more, then the wait ends at the deadline', async () => {
  const { startDaemon } = require('../dist/daemon-client.js');
  let spawns = 0;
  const url = await startDaemon(() => { spawns++; return { exitedEarly: () => true }; }, async () => null, 900, 20);
  assert.equal(url, null);
  assert.equal(spawns, 2);
});

test('no daemon is started again once Noyce quits', async () => {
  const { startDaemon } = require('../dist/daemon-client.js');
  assert.equal(await startDaemon(() => null, async () => assert.fail('nothing to wait for'), 5000, 20), null);
  let spawns = 0;
  const quitsMeanwhile = () => (++spawns === 1 ? { exitedEarly: () => true } : null);
  const began = Date.now();
  assert.equal(await startDaemon(quitsMeanwhile, async () => null, 10_000, 20), null);
  assert.equal(spawns, 2);
  assert.ok(Date.now() - began < 5000, 'the wait ends with it');
});

test('the wait goes on while the chats are copied or updated', async () => {
  const { startDaemon } = require('../dist/daemon-client.js');
  const began = Date.now();
  const working = () => ({ working: Date.now() - began < 900, problem: '' });
  const read = async () => (Date.now() - began > 1100 ? 'http://127.0.0.1:1/' : null);
  assert.equal(await startDaemon(() => ({ exitedEarly: () => false }), read, 400, 20, working), 'http://127.0.0.1:1/');
});

test('a daemon that ended because of the chats is not started again', async () => {
  const { startDaemon } = require('../dist/daemon-client.js');
  let spawns = 0;
  const began = Date.now();
  assert.equal(await startDaemon(() => { spawns++; return { exitedEarly: () => true }; }, async () => null, 10_000, 20, () => ({ working: false, problem: 'No room.' })), null);
  assert.equal(spawns, 1);
  assert.ok(Date.now() - began < 5000, 'it is said at once');
});

test('what the daemon does with the chats is read from its folder, and a process that ended does nothing', async () => {
  const { databaseNow } = require('../dist/daemon-client.js');
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'noyce-database-now-'));
  const nothing = { working: false, problem: '', offer: null };
  try {
    assert.deepEqual(databaseNow(dir), nothing);
    await fs.mkdir(path.join(dir, 'state.db-copies'));
    const say = now => fs.writeFile(path.join(dir, 'state.db-copies', 'now.json'), now);
    await say(JSON.stringify({ pid: process.pid }));
    assert.equal(databaseNow(dir).working, true);
    assert.equal(databaseNow(dir, () => false).working, false);
    await say(JSON.stringify({ problem: 'No room.', why: 'no room', offer: { name: 'a.db', made_at: '2026-12-25T14:03:00Z' } }));
    assert.deepEqual(databaseNow(dir), { working: false, problem: 'No room.', offer: { name: 'a.db', madeAt: '2026-12-25T14:03:00Z' } });
    await say(JSON.stringify({ problem: 'No room.', why: 'no room', offer: null }));
    assert.equal(databaseNow(dir).offer, null);
    for (const broken of ['{"pid":', 'null', '[]', '7']) { await say(broken); assert.deepEqual(databaseNow(dir), nothing, broken); }
  } finally {
    await fs.rm(dir, { recursive: true, force: true });
  }
});

test('only a started child that has not exited counts as running', async () => {
  const { childRunning } = require('../dist/daemon-client.js');
  const { spawn } = require('node:child_process');
  assert.equal(childRunning(null), false);
  const child = spawn(process.execPath, ['-e', 'process.stdin.resume()'], { stdio: ['pipe', 'ignore', 'ignore'] });
  assert.equal(childRunning(child), true);
  const exited = new Promise(resolve => child.once('exit', resolve));
  child.stdin.end();
  await exited;
  // Exited on its own, so `killed` stays false: only the exit code shows its PID is free for reuse.
  assert.equal(child.killed, false);
  assert.equal(childRunning(child), false, 'exited child');
  const failed = spawn(path.join(os.tmpdir(), 'noyce-no-such-binary'), [], { stdio: 'ignore' });
  await new Promise(resolve => failed.once('error', resolve));
  assert.equal(childRunning(failed), false, 'never started');
});

test('notices are bounded plain text, named after their chat, and open only a real one', () => {
  const { readNotices } = require('../dist/daemon-client.js');
  assert.deepEqual(readNotices(null), []);
  assert.deepEqual(readNotices({ messages: 'x' }), []);
  const old = readNotices({ messages: ['Turn finished', 42, '', 'a\nb\u0007c', 'x'.repeat(600)] });
  assert.deepEqual(old.map(it => it.body), ['Turn finished', 'a b c', 'x'.repeat(512)]);
  assert.ok(old.every(it => it.title === 'Noyce' && it.to === ''));
  assert.equal(readNotices({ messages: Array(9).fill('n') }).length, 5);
  assert.deepEqual(readNotices({
    messages: ['Jake: Hi'],
    notices: [{ title: 'Jake', body: 'Hi', to: 'jake' }, { title: 'Fix\nauth', body: 'Done', to: '../x' }, { title: 'Empty' }],
  }), [{ title: 'Jake', body: 'Hi', to: 'jake' }, { title: 'Fix auth', body: 'Done', to: '' }]);
});

test('notices are claimed only where they can be shown, with a longer wait', async () => {
  const { claimNotices } = require('../dist/daemon-client.js');
  const calls = [];
  const request = async (...args) => { calls.push(args); return { messages: ['Turn finished'] }; };
  assert.deepEqual(await claimNotices('http://127.0.0.1:1/?token=t', false, request), []);
  assert.equal(calls.length, 0, 'an unsupported system leaves the notices to the daemon');
  assert.deepEqual(await claimNotices('http://127.0.0.1:1/?token=t', true, request), [{ title: 'Noyce', body: 'Turn finished', to: '' }]);
  assert.equal(calls[0][2], '/api/v1/notifications/claim');
  assert.ok(calls[0][3] > 3000, 'waits longer than a plain request');
});

test('the daemon is started holding nothing in the data folder', () => {
  const main = require('node:fs').readFileSync(path.join(__dirname, '..', 'src', 'main.ts'), 'utf8');
  const spawnCall = main.slice(main.indexOf("spawn(binary, ['daemon']"), main.indexOf('child.on(\'error\''));
  assert.match(spawnCall, /stdio: 'ignore'/);
  assert.match(spawnCall, /cwd: app\.getPath\('home'\)/);
  assert.doesNotMatch(main, /daemon\.log/);
});

test('the desktop log goes where Report a problem reads it', () => {
  const main = require('node:fs').readFileSync(path.join(__dirname, '..', 'src', 'main.ts'), 'utf8');
  const start = main.indexOf('function desktopLog(');
  const logger = main.slice(start, main.indexOf('\n}', start));
  assert.match(logger, /createFileLogger\(path\.join\(dataHome\(\), 'logs'\)\)/);
});
