#!/usr/bin/env node
// Updates a really installed desktop app and checks what the person ends up with:
//   1. a package that was changed is refused, and the app stays as it was;
//   2. a good update is installed and opens;
//   3. "Go back" returns to the version before, which then does not update by itself;
//   4. an update that does not start is replaced by the old version again;
//   5. quitting installs the waiting update without leaving Noyce open.
//
//   node scripts/smoke/update-smoke.mjs --kind mac|zip|deb|setup --old <package> --new <package>
//     --broken <package> --from 2.5.2 --to 2.5.3 --key <test-private-key.pem>
//
// The packages are built with the public half of --key (scripts/smoke/build-update-packages.mjs).
// Nothing outside this computer is contacted: the manifest comes from a server in this process.
import { execFileSync, spawn } from 'node:child_process';
import { createHash, createPrivateKey, sign } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

const arg = (name) => { const i = process.argv.indexOf(name); if (i < 0) throw new Error(`Missing ${name}`); return process.argv[i + 1]; };
const [kind, from, to] = [arg('--kind'), arg('--from'), arg('--to')];
const packages = { old: arg('--old'), new: arg('--new'), broken: arg('--broken') };
const key = createPrivateKey(readFileSync(arg('--key')));
const target = { mac: `darwin-${process.arch}`, zip: `linux-${process.arch}`, deb: `linux-${process.arch}-deb`, setup: `win32-${process.arch}` }[kind];
const work = realpathSync(mkdtempSync(path.join(os.tmpdir(), 'noyce-update-smoke-')));
const home = path.join(work, 'home');
mkdirSync(home);
const run = (cmd, args) => execFileSync(cmd, args, { stdio: ['ignore', 'pipe', 'inherit'], encoding: 'utf8' });
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const log = (line) => console.log(`${new Date().toISOString().slice(11, 19)} ${line}`);

// What the release page would serve; `offer` is the newest version.
const signed = (version, file, tamper = false) => {
  const bytes = readFileSync(file);
  const sha256 = createHash('sha256').update(bytes).digest('hex');
  const hex = (text) => sign(null, Buffer.from(text), key).toString('hex');
  const name = path.basename(file);
  return JSON.stringify({ version, version_signature: hex(`noyce-update-version:${version}`), platforms: { [target]: {
    url: `${origin}/${tamper ? 'tampered' : 'files'}/${version}/${file === packages.broken ? 'broken' : 'good'}/${name}`, file_name: name, sha256,
    signature: sign(null, bytes, key).toString('hex'), asset_signature: hex(`noyce-update-asset:v1\n${version}\n${target}\n${sha256}`) } } });
};
let origin = '';
let latest = '';
const server = http.createServer((req, res) => {
  const [, folder, , which] = req.url.split('/');
  if (req.url === '/latest.json') return res.end(latest);
  if (req.url === `/v${from}/latest.json`) return res.end(signed(from, packages.old));
  if (folder !== 'files' && folder !== 'tampered') { res.statusCode = 404; return res.end(); }
  const bytes = readFileSync(which === 'broken' ? packages.broken : req.url.includes(`/${from}/`) ? packages.old : packages.new);
  if (folder === 'tampered') bytes[bytes.length >> 1] ^= 1;
  res.end(bytes);
});
await new Promise((done) => server.listen(0, '127.0.0.1', done));
origin = `http://127.0.0.1:${server.address().port}`;

const app = { mac: '/Applications/Noyce.app', zip: path.join(work, 'apps', 'Noyce-linux-x64'), deb: '/usr/lib/noyce-desktop', setup: path.join(process.env.LOCALAPPDATA ?? '', 'Programs', 'Noyce') }[kind];
const program = kind === 'mac' ? path.join(app, 'Contents/MacOS/noyce-desktop') : path.join(app, kind === 'setup' ? 'noyce-desktop.exe' : 'noyce-desktop');
const binary = path.join(app, ...(kind === 'mac' ? ['Contents', 'Resources'] : ['resources']), 'bin', kind === 'setup' ? 'noyce.exe' : 'noyce');
const DEBUG_PORT = 9334;
// The test packages are development builds, which look for updates by themselves only when told to.
const env = { ...process.env, NOYCE_HOME: home, NOYCE_UPDATE_MANIFEST_URL: `${origin}/latest.json`, NOYCE_AUTO_UPDATE: '1' };
// Away from the agent logs of whoever runs this; macOS and Windows apps look elsewhere than HOME.
if (process.platform === 'linux') env.HOME = home;

function install() {
  if (kind === 'mac') { rmSync(app, { recursive: true, force: true }); run('ditto', ['-x', '-k', packages.old, '/Applications']); }
  if (kind === 'zip') { rmSync(app, { recursive: true, force: true }); mkdirSync(path.dirname(app), { recursive: true }); run('unzip', ['-q', packages.old, '-d', path.dirname(app)]); writeFileSync(path.join(app, 'my-notes.txt'), 'mine'); }
  if (kind === 'deb') run('sudo', ['apt-get', 'install', '-y', '--allow-downgrades', packages.old]);
  if (kind === 'setup') run(packages.old, ['/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART']);
}

// Stands in for the person who types their password: this account may run dpkg through pkexec.
function allowPassword() {
  const rule = path.join(work, 'noyce-test.pkla');
  writeFileSync(rule, `[Noyce update test]\nIdentity=unix-user:${os.userInfo().username}\nAction=org.freedesktop.policykit.exec\nResultAny=yes\nResultInactive=yes\nResultActive=yes\n`);
  run('sudo', ['cp', rule, '/etc/polkit-1/localauthority/50-local.d/noyce-test.pkla']);
}

const installed = () => run(binary, ['--version']).trim().replace('noyce ', '');

async function daemon(method, route, body) {
  const { port, token } = JSON.parse(readFileSync(path.join(home, 'daemon.json'), 'utf8'));
  const answer = await fetch(`http://127.0.0.1:${port}/api/v1/${route}`, { method, headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' }, body: body && JSON.stringify(body) });
  const said = await answer.json();
  if (!answer.ok) throw new Error(`${route}: ${JSON.stringify(said)}`);
  return said;
}

async function until(what, check, seconds = 120) {
  const end = Date.now() + seconds * 1000;
  let last;
  while (Date.now() < end) {
    try { last = await check(); if (last) return last; } catch (error) { last = error.message; }
    await sleep(500);
  }
  const open = process.platform === 'win32' ? '' : run('ps', ['-axo', 'pid=,stat=,etime=,args=']).split('\n').filter((line) => /noyce/i.test(line)).map((line) => line.slice(0, 200)).join('\n');
  throw new Error(`Timed out: ${what} (last: ${JSON.stringify(last)})\n${open}`);
}

const status = () => daemon('GET', 'update/status');
const ready = (version) => until(`${version} is downloaded`, async () => { const it = await status(); return it.state === 'ready' && it.available_version === version && it; });
const runs = (version) => until(`Noyce ${version} runs`, async () => (await status()).current_version === version && existsSync(path.join(home, 'updates', 'started.json'))
  && JSON.parse(readFileSync(path.join(home, 'updates', 'started.json'))).version === version, 240);

function open() {
  if (kind === 'mac') run('open', ['-n', '--env', `NOYCE_HOME=${home}`, '--env', `NOYCE_UPDATE_MANIFEST_URL=${env.NOYCE_UPDATE_MANIFEST_URL}`, '--env', `NOYCE_AUTO_UPDATE=${env.NOYCE_AUTO_UPDATE}`, app, '--args', `--remote-debugging-port=${DEBUG_PORT}`]);
  else spawn(program, [`--remote-debugging-port=${DEBUG_PORT}`, ...(process.env.CI && process.platform === 'linux' ? ['--no-sandbox'] : [])], { env, stdio: 'ignore', detached: true }).unref();
}

/** Runs `code` in the app's own window, as its buttons do. */
async function inWindow(code) {
  const page = await until('the window is open', async () => (await (await fetch(`http://127.0.0.1:${DEBUG_PORT}/json`)).json()).find((it) => it.type === 'page' && it.url.includes('127.0.0.1')));
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((done, fail) => { socket.onopen = done; socket.onerror = fail; });
  socket.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression: code } }));
  await sleep(500);
  socket.close();
}

const appIsOpen = () => {
  const list = process.platform === 'win32' ? run('tasklist', ['/FI', 'IMAGENAME eq noyce-desktop.exe']) : run('ps', ['-axo', 'args=']);
  return process.platform === 'win32' ? list.includes('noyce-desktop.exe') : list.split('\n').some((line) => line.startsWith(program));
};
function close() {
  try {
    if (process.platform === 'win32') run('taskkill', ['/F', '/T', '/IM', 'noyce-desktop.exe']);
    else run('pkill', ['-f', `^${program}`]);
  } catch { /* it is not open */ }
}
const quit = () => run('pkill', ['-TERM', '-o', '-f', `^${program}`]);

async function restartTo(version) {
  rmSync(path.join(home, 'updates', 'started.json'), { force: true });
  await inWindow('window.noyceDesktop.restartToUpdate()');
  await runs(version);
}

async function reopen(version) {
  close();
  await until('Noyce has closed', () => !appIsOpen(), 60);
  await sleep(2000);
  open();
  await runs(version);
}

let failed = '';
try {
  install();
  if (installed() !== from) throw new Error(`Installed ${installed()}, expected ${from}`);

  latest = signed(to, packages.new, true);
  open();
  await runs(from);
  const refused = await until('the changed package is refused', async () => { const it = await status(); return it.state === 'error' && it; });
  if (!/verification failed/.test(refused.last_error) || installed() !== from) throw new Error(`Not refused: ${JSON.stringify(refused)}`);
  log('PASS a changed package is refused and nothing is installed');

  latest = signed(to, packages.new);
  await daemon('POST', 'update/check');
  await ready(to);
  if (kind === 'deb') {
    // Nobody can answer a password box here: the app must stay as it is, open.
    await inWindow('window.noyceDesktop.restartToUpdate()');
    await sleep(15_000);
    if (installed() !== from || (await status()).current_version !== from || !appIsOpen()) throw new Error('A refused password changed something');
    log('PASS without the password nothing changes and Noyce stays open');
    allowPassword();
  }
  await restartTo(to);
  if (installed() !== to) throw new Error(`On disk: ${installed()}`);
  if (kind === 'zip' && readFileSync(path.join(app, 'my-notes.txt'), 'utf8') !== 'mine') throw new Error("The person's own file is gone");
  log(`PASS ${from} updates itself to ${to} and opens again`);

  await reopen(to);
  const { back_to: before } = await status();
  if (before !== from) throw new Error(`Offers to go back to ${before}`);
  await daemon('POST', 'update/back');
  await restartTo(from);
  const held = await until('the newer version waits', async () => { const it = await daemon('POST', 'update/check'); return it.held && it; });
  if (held.state !== 'available' || held.held.version !== to || held.held.failed || installed() !== from) throw new Error(JSON.stringify(held));
  log(`PASS going back returns to ${from}, and ${to} waits until the person asks for it`);

  latest = signed(to, packages.broken);
  rmSync(path.join(home, 'updates', `v${to}`), { recursive: true, force: true });
  await daemon('POST', 'update/allow');
  await ready(to);
  await reopen(from);
  await ready(to);
  await restartTo(from);
  const back = await until('the failed version is noted', async () => { const it = await daemon('POST', 'update/check'); return it.held?.failed && it; });
  if (installed() !== from) throw new Error(`On disk: ${installed()}`);
  log(`PASS an update that does not start is replaced by ${from} again (${back.held.failed})`);

  if (kind === 'mac' || kind === 'zip') {
    latest = signed(to, packages.new);
    rmSync(path.join(home, 'updates', `v${to}`), { recursive: true, force: true });
    await reopen(from);
    await daemon('POST', 'update/allow');
    await ready(to);
    // The app reads the status every so often, and needs it to know that an update waits.
    await sleep(35_000);
    quit();
    await until('the update is installed on quit', () => installed() === to, 120);
    await until('Noyce stays closed', () => !appIsOpen(), 90);
    await until('nothing of Noyce runs on', () => !run('ps', ['-axo', 'args=']).split('\n').some((line) => line.startsWith(`${binary} daemon`)), 30);
// The helper keeps the old version until it has seen the new one start.
    await until('the old version is removed', () => !existsSync(path.join(kind === 'mac' ? path.dirname(app) : app, '.noyce-update')), 90);
    log('PASS quitting installs the waiting update and leaves Noyce closed');
  }
} catch (error) {
  failed = error.stack;
} finally {
  if (failed) {
    console.error(`FAIL ${failed}`);
    for (const file of ['updates/state.json', 'updates/started.json']) if (existsSync(path.join(home, file))) console.error(`${file}: ${readFileSync(path.join(home, file), 'utf8')}`);
    if (process.env.SMOKE_OUT && existsSync(path.join(home, 'logs'))) cpSync(path.join(home, 'logs'), process.env.SMOKE_OUT, { recursive: true, force: true });
  }
  close();
  server.close();
  await sleep(1000);
  try { rmSync(work, { recursive: true, force: true }); } catch { /* a file is still open */ }
}
process.exit(failed ? 1 : 0);
