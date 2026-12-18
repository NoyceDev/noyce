import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// One set of download and platform facts: web/platforms.json holds them, the downloads page and
// the docs site read them, and the markdown repeats them. Any page that disagrees fails here.
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const read = (relative) => readFileSync(path.join(root, relative), 'utf8');
const facts = JSON.parse(read('web/platforms.json'));
const list = (...paths) => execFileSync('git', ['ls-files', ...paths], { cwd: root, encoding: 'utf8' }).split('\n').filter(Boolean);
const translations = list('docs/readme/README.*.md');
const site = list('web/app/docs', 'web/app/downloads', 'web/lib/*.ts', 'web/public/llms*.txt').filter((file) => /\.(tsx?|txt)$/.test(file));
const english = ['docs/PLATFORMS.md', 'README.md', 'docs/NPM_RELEASE.md'];
// Markdown writes a versioned name with <version>; the site with ${version} or ${unix}.
const named = (installer, file) => file.endsWith('.md')
  ? installer.replace('{version}', '<version>')
  : new RegExp(installer.replace(/[.]/g, '\\.').replace('{version}', '\\$\\{(version|unix)\\}'));
const has = (source, installer, file) => {
  const name = named(installer, file);
  return typeof name === 'string' ? source.includes(name) : name.test(source);
};

test('markdown repeats each fact word for word', () => {
  for (const file of ['docs/PLATFORMS.md', 'README.md']) {
    for (const [key, sentence] of Object.entries(facts.facts)) assert.ok(read(file).includes(sentence), `${file} does not say the ${key} fact: "${sentence}"`);
  }
});

test('the downloads page and docs pages read the facts from platforms.json', () => {
  const uses = { 'web/app/downloads/PlatformDownloads.tsx': ['arm64', 'updates', 'signing'], 'web/app/docs/updates/page.tsx': ['updates'], 'web/app/docs/getting-started/page.tsx': ['arm64', 'signing'], 'web/app/docs/install-unsigned/page.tsx': ['signing'] };
  for (const [file, keys] of Object.entries(uses)) {
    const source = read(file);
    assert.match(source, /platforms\.json/, `${file} does not import web/platforms.json`);
    for (const key of keys) assert.ok(source.includes(`facts.${key}`), `${file} does not show facts.${key}`);
  }
});

test('every desktop installer is named and served', () => {
  for (const file of ['docs/PLATFORMS.md', 'README.md', ...translations, 'web/app/downloads/PlatformDownloads.tsx', 'web/app/downloads/[asset]/route.ts']) {
    const source = read(file);
    for (const { platform, installer } of facts.desktop) assert.ok(has(source, installer, file), `${file} does not name the ${platform} installer ${installer}`);
  }
  for (const file of translations) assert.doesNotMatch(read(file), /SignPath/, `${file} still promises SignPath signing, which was declined`);
});

test('platform table rows match: desktop rows name their installer, CLI-only rows name none', () => {
  for (const file of ['README.md', ...translations]) {
    const rows = read(file).split('\n').filter((line) => line.startsWith('| **'));
    const row = (platform) => rows.find((line) => line.toLowerCase().startsWith(`| **${platform.toLowerCase()}**`));
    for (const { platform, installer } of facts.desktop) {
      const line = row(platform);
      if (line) assert.ok(has(line, installer, file), `${file}: the ${platform} row does not name ${installer}`);
    }
    for (const platform of facts.cliOnly) {
      const line = row(platform);
      if (line) for (const { installer } of facts.desktop) assert.ok(!has(line, installer, file), `${file}: the CLI-only ${platform} row names ${installer}`);
    }
  }
});

test('no page calls a desktop platform CLI only or leaves Windows on ARM out', () => {
  const hits = [];
  for (const file of [...english, ...translations, ...site]) {
    read(file).split('\n').forEach((line, index) => {
      const where = `${file}:${index + 1}`;
      for (const { platform } of facts.desktop) {
        if (line.toLowerCase().includes(platform.toLowerCase()) && /CLI[- ]only|no desktop|targets x64/i.test(line)) hits.push(`${where} calls ${platform} CLI only`);
      }
      // "plus an ARM64 CLI" or "Windows arm64 (CLI)"; a CLI download button or file name is fine.
      for (const match of line.matchAll(/(?<!Download Windows )\barm64\W*\(?CLI\)?(?![-.]?zip)/gi)) {
        if (/windows/i.test(line.slice(0, match.index))) hits.push(`${where} offers Windows ARM64 as CLI only`);
      }
      // A prose line that names Windows x64 alone is the old "only x64 has a desktop app or updates" claim.
      if (!line.trimStart().startsWith('|') && /Windows x64/.test(line) && !/ARM64/i.test(line)) hits.push(`${where} names Windows x64 without ARM64`);
    });
  }
  assert.deepEqual(hits, []);
});
