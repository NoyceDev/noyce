#!/usr/bin/env node
// Builds the packages update-smoke.mjs installs: this version, the next one, and a next one that
// does not start. They trust a key made here, never the release key, and are never shipped.
//
//   node scripts/smoke/build-update-packages.mjs --kind mac|zip|deb|setup --out <folder>
import { execFileSync } from 'node:child_process';
import { generateKeyPairSync } from 'node:crypto';
import { chmodSync, copyFileSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const arg = (name) => { const i = process.argv.indexOf(name); if (i < 0) throw new Error(`Missing ${name}`); return process.argv[i + 1]; };
const kind = arg('--kind');
const out = path.resolve(arg('--out'));
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const desktop = path.join(root, 'apps/desktop');
const win = process.platform === 'win32';
const exe = win ? '.exe' : '';
const target = process.env.CARGO_TARGET_DIR ?? path.join(root, 'target');
const run = (cmd, args, options = {}) => execFileSync(cmd, args, { stdio: 'inherit', cwd: root, shell: win && cmd.startsWith('np'), ...options });

const { publicKey, privateKey } = generateKeyPairSync('ed25519');
const env = { ...process.env, NOYCE_UPDATE_PUBLIC_KEY: publicKey.export({ format: 'der', type: 'spki' }).subarray(-32).toString('hex') };
mkdirSync(out, { recursive: true });
writeFileSync(path.join(out, 'test-key.pem'), privateKey.export({ format: 'pem', type: 'pkcs8' }), { mode: 0o600 });

const kept = ['Cargo.toml', 'Cargo.lock', 'apps/desktop/package.json'].map((file) => [path.join(root, file), readFileSync(path.join(root, file))]);
const from = JSON.parse(kept[2][1]).version;
const to = from.replace(/\d+$/, (patch) => Number(patch) + 1);
const maker = { mac: '@electron-forge/maker-zip', zip: '@electron-forge/maker-zip', deb: '@electron-forge/maker-deb', setup: 'inno' }[kind];
const ending = { mac: '.zip', zip: '.zip', deb: '.deb', setup: '.exe' }[kind];

function make(name) {
  rmSync(path.join(desktop, 'out', 'make'), { recursive: true, force: true });
  run('npx', ['electron-forge', 'make', '--targets', maker], { cwd: desktop, env });
  const made = readdirSync(path.join(desktop, 'out', 'make'), { recursive: true }).find((file) => String(file).endsWith(ending));
  renameSync(path.join(desktop, 'out', 'make', String(made)), path.join(out, `${name}${ending}`));
}

function build(version) {
  for (const [file, bytes] of kept) if (!file.endsWith('Cargo.lock')) writeFileSync(file, bytes.toString('utf8').replaceAll(`version = "${from}"`, `version = "${version}"`).replace(`"version": "${from}"`, `"version": "${version}"`));
  run('cargo', ['build', '-p', 'noyce'], { env });
  mkdirSync(path.join(desktop, 'staging', 'bin'), { recursive: true });
  for (const name of win ? ['noyce', 'noyce-hook', 'gnomcode', 'gnomcode-hook'] : ['noyce']) {
    const staged = path.join(desktop, 'staging', 'bin', name + exe);
    copyFileSync(path.join(target, 'debug', name + exe), staged);
    chmodSync(staged, 0o755);
    if (process.platform === 'linux') run('strip', [staged]);
  }
  run('npm', ['run', 'build'], { cwd: desktop });
}

try {
  copyFileSync(path.join(root, 'LICENSE'), path.join(desktop, 'staging', 'LICENSE'));
} catch { mkdirSync(path.join(desktop, 'staging'), { recursive: true }); copyFileSync(path.join(root, 'LICENSE'), path.join(desktop, 'staging', 'LICENSE')); }
copyFileSync(path.join(root, 'web/public/downloads/THIRD_PARTY_NOTICES.html'), path.join(desktop, 'staging', 'THIRD_PARTY_NOTICES.html'));
// Electron downloads itself the first time it is asked for.
run('node', ['-e', "require('electron')"], { cwd: desktop });
run('node', ['desktop-notices.cjs'], { cwd: desktop });
const main = path.join(desktop, 'dist', 'main.js');
try {
  build(from);
  make('old');
  build(to);
  make('new');
  // The same version, with an app that closes before it opens a window.
  writeFileSync(main, "require('electron').app.exit(1);\n");
  make('broken');
} finally {
  for (const [file, bytes] of kept) writeFileSync(file, bytes);
  rmSync(path.join(desktop, 'dist'), { recursive: true, force: true });
}
console.log(`${from} -> ${to}: ${readdirSync(out).join(', ')}`);
