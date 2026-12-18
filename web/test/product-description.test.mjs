import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// One product description everywhere: web/branding.json holds it, and every package, store
// manifest, installer and page either repeats it word for word or reads it from branding.
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const read = (relative) => readFileSync(path.join(root, relative), 'utf8');
const branding = JSON.parse(read('web/branding.json'));

test('branding holds the one description', () => {
  assert.equal(branding.description, `${branding.productName}, the open-source Agentic Development Environment`);
  assert.equal(branding.formerName, undefined);
});

test('packages, store manifests and installers repeat the description word for word', () => {
  const files = [
    'README.md',
    'npm/noyce/README.md',
    'npm/noyce/package.json',
    'apps/desktop/package.json',
    'mobile/package.json',
    'crates/cli/Cargo.toml',
    'crates/cli/src/main.rs',
    'scripts/release/package-managers.mjs',
    'pkg/winget/noyce.yaml',
    'pkg/aur/PKGBUILD',
    'apps/desktop/installer/windows/noyce.iss',
    'web/public/manifest.webmanifest',
    'web/public/llms.txt',
    'web/public/.well-known/ai.txt',
  ];
  for (const file of files) assert.ok(read(file).includes(branding.description), `${file} does not contain "${branding.description}"`);
});

test('the Homebrew formula desc is the description without its leading name and article', () => {
  // Homebrew's audit rejects a desc that starts with the formula name or an article, so only "Noyce, the " is dropped.
  const desc = branding.description.replace(`${branding.productName}, the o`, 'O');
  assert.ok(read('scripts/release/package-managers.mjs').includes(`\n  desc "${desc}"\n`), `the Homebrew desc is not "${desc}"`);
});

test('site pages and machine-readable summaries read the description from branding', () => {
  const files = ['web/app/page.tsx', 'web/app/layout.tsx', 'web/app/LandingClient.tsx', 'web/components/SiteFooter.tsx', 'web/lib/seo.ts', 'web/app/ai/summary.json/route.ts'];
  for (const file of files) assert.match(read(file), /branding\.description/, `${file} does not use branding.description`);
});

test('public pages and package readmes do not mention the old name', () => {
  const tracked = execFileSync('git', ['ls-files', 'README.md', 'TRADEMARKS.md', 'CHANGELOG.md', 'web/app', 'web/components', 'web/lib', 'web/public/llms.txt', 'web/public/.well-known', 'pkg', 'npm/noyce/README.md'], { cwd: root, encoding: 'utf8' })
    .split('\n').filter(Boolean);
  const hits = tracked.filter((file) => /gnomcode/i.test(read(file)) && !/layout\.tsx$/.test(file) && !/AppUi\.tsx$/.test(file) && !/native-auth\.ts$/.test(file) && !/remote-device\.ts$/.test(file) && !/\/api\//.test(file));
  assert.deepEqual(hits, [], 'The old name must not appear on public pages');
});

test('no retired product descriptions or names in user-facing files', () => {
  const tracked = execFileSync('git', ['ls-files', 'README.md', 'docs', 'web/app', 'web/components', 'web/lib', 'web/content', 'web/public/llms.txt', 'web/public/.well-known', 'pkg', 'npm/noyce', 'apps/desktop/installer/windows/noyce.iss', 'scripts/tray.ps1', 'crates/cli/src', 'apps/desktop/src'], { cwd: root, encoding: 'utf8' })
    .split('\n').filter((file) => file && !file.endsWith('docs/noyce-cutover.md'));
  const retired = /\bNoyce (IDE|ADE)\b|mission control for AI coding agents|Live mission control/i;
  const hits = tracked.filter((file) => retired.test(read(file)));
  assert.deepEqual(hits, [], 'Use "Noyce" and branding.description instead');
});

test('packages and store manifests declare the Apache-2.0 license', () => {
  for (const file of ['npm/noyce/package.json', 'apps/desktop/forge.config.cjs', 'scripts/release/package-managers.mjs', 'pkg/winget/noyce.yaml', 'pkg/aur/PKGBUILD']) {
    assert.match(read(file), /license\W{1,5}Apache-2\.0/i, `${file} does not declare Apache-2.0`);
  }
  const tracked = execFileSync('git', ['ls-files', 'Cargo.toml', 'crates/*/Cargo.toml', 'pkg', 'npm', 'apps/desktop', 'mobile/package.json'], { cwd: root, encoding: 'utf8' }).split('\n').filter(Boolean);
  assert.deepEqual(tracked.filter((file) => /BUSL|Business Source License/i.test(read(file))), [], 'Noyce is Apache-2.0, not BUSL');
});
