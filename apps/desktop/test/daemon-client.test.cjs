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

test('daemonProcessAlive reads the PID and start time in daemon.json', async () => {
  const { daemonProcessAlive } = require('../dist/daemon-client.js');
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'noyce-daemon-alive-'));
  try {
    const bootedAt = Date.parse('2026-01-01T00:00:00Z');
    const write = info => fs.writeFile(path.join(dir, 'daemon.json'), JSON.stringify({ port: 1, token: 'a'.repeat(64), ...info }));
    assert.equal(await daemonProcessAlive(dir, () => true, bootedAt), false, 'no daemon.json');
    await write({ pid: process.pid, started_at: '2026-01-02T00:00:00Z' });
    assert.equal(await daemonProcessAlive(dir, undefined, bootedAt), true, 'this process is alive');
    assert.equal(await daemonProcessAlive(dir, () => false, bootedAt), false, 'exited daemon');
    await write({ pid: process.pid, started_at: '2025-12-31T00:00:00Z' });
    assert.equal(await daemonProcessAlive(dir, () => true, bootedAt), false, 'PID from before this boot');
    await write({ pid: 0, started_at: '2026-01-02T00:00:00Z' });
    assert.equal(await daemonProcessAlive(dir, () => true, bootedAt), false, 'invalid PID');
  } finally { await fs.rm(dir, { recursive: true, force: true }); }
});

test('a stale daemon.json naming a live, unrelated PID does not stop the daemon from starting', async () => {
  const { daemonProcessAlive, readDaemon, startDaemon } = require('../dist/daemon-client.js');
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'noyce-daemon-stale-'));
  const token = 'd'.repeat(64);
  const server = http.createServer((request, response) => { response.writeHead(request.headers.authorization === `Bearer ${token}` ? 200 : 401); response.end(); });
  try {
    // Left by a daemon killed with taskkill /F; its PID now belongs to this test process.
    await fs.writeFile(path.join(dir, 'daemon.json'), JSON.stringify({ pid: process.pid, port: 1, token: 'e'.repeat(64), started_at: new Date().toISOString() }));
    assert.equal(await daemonProcessAlive(dir), true);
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

test('only bounded plain-text notice bodies are shown', () => {
  const { noticeBodies } = require('../dist/daemon-client.js');
  assert.deepEqual(noticeBodies(null), []);
  assert.deepEqual(noticeBodies({ messages: 'x' }), []);
  assert.deepEqual(noticeBodies({ messages: ['Turn finished', 42, '', 'a\nb\u0007c', 'x'.repeat(600)] }), ['Turn finished', 'a b c', 'x'.repeat(512)]);
  assert.equal(noticeBodies({ messages: Array(9).fill('n') }).length, 5);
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
