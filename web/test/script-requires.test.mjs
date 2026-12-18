// Scripts under scripts/ and .agents/skills/*/scripts have no node_modules of their own. A package
// they load must come from a folder that has it (web/package.json as the require base), or the script
// fails with "Cannot find module" wherever it is run from (#698).
import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { builtinModules, createRequire } from 'node:module';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');

// Installed next to the script by the job that runs it, so it is not resolvable in a plain checkout.
const INSTALLED_BY_CI = new Map([
  ['scripts/smoke/desktop-mac-smoke.mjs', new Set(['playwright-core'])], // ci.yml: npm i --prefix scripts/smoke
]);

const builtins = new Set(builtinModules);
const isBare = (spec) => !/^(\.|\/|node:|[a-zA-Z]:\\)/.test(spec) && !builtins.has(spec) && !builtins.has(spec.split('/')[0]);
const packageName = (spec) => (spec.startsWith('@') ? spec.split('/').slice(0, 2) : spec.split('/').slice(0, 1)).join('/');

function scriptFiles(dir, out = []) {
  if (!existsSync(dir)) return out;
  for (const name of readdirSync(dir)) {
    if (name === 'node_modules' || name.startsWith('.')) continue;
    const full = join(dir, name);
    if (statSync(full).isDirectory()) scriptFiles(full, out);
    else if (/\.(mjs|cjs|js)$/.test(name)) out.push(full);
  }
  return out;
}

function files() {
  const out = scriptFiles(join(repo, 'scripts'));
  const skills = join(repo, '.agents', 'skills');
  for (const skill of existsSync(skills) ? readdirSync(skills) : []) scriptFiles(join(skills, skill, 'scripts'), out);
  return out;
}

// Same lookup Node does for a bare specifier: node_modules/<package> in the folder or any parent.
function resolvableFrom(dir, pkg) {
  for (let at = dir; ; at = dirname(at)) {
    if (existsSync(join(at, 'node_modules', pkg))) return true;
    if (dirname(at) === at) return false;
  }
}

export function findProblems(file, source) {
  const rel = relative(repo, file).split(sep).join('/');
  const problems = [];
  // createRequire(import.meta.url)('pkg'), or a require made that way and later called with 'pkg'.
  for (const m of source.matchAll(/createRequire\(\s*import\.meta\.url\s*\)\(\s*['"]([^'"]+)['"]/g)) {
    if (isBare(m[1])) problems.push(`${rel}: createRequire(import.meta.url) loads '${m[1]}'; use new URL('../web/package.json', import.meta.url) as the base`);
  }
  for (const m of source.matchAll(/(?:const|let|var)\s+(\w+)\s*=\s*createRequire\(\s*import\.meta\.url\s*\)/g)) {
    for (const call of source.matchAll(new RegExp(`\\b${m[1]}\\(\\s*['"]([^'"]+)['"]`, 'g'))) {
      if (isBare(call[1])) problems.push(`${rel}: ${m[1]} from createRequire(import.meta.url) loads '${call[1]}'`);
    }
  }
  // Static and literal dynamic imports resolve from the script's own folder.
  const imports = [
    ...source.matchAll(/^\s*import\s[^'"]*?from\s*['"]([^'"]+)['"]/gm),
    ...source.matchAll(/^\s*import\s*['"]([^'"]+)['"]/gm),
    ...source.matchAll(/\bimport\(\s*['"]([^'"]+)['"]\s*\)/g),
  ];
  for (const m of imports) {
    if (!isBare(m[1])) continue;
    const pkg = packageName(m[1]);
    if (INSTALLED_BY_CI.get(rel)?.has(pkg)) continue;
    if (!resolvableFrom(dirname(file), pkg)) problems.push(`${rel}: imports '${m[1]}', which cannot be found from ${relative(repo, dirname(file)) || '.'}`);
  }
  return problems;
}

test('scripts load packages from a folder that has them', () => {
  const problems = files().flatMap((file) => findProblems(file, readFileSync(file, 'utf8')));
  assert.deepEqual(problems, []);
});

test('scripts that use web/package.json as the require base load packages web installs', () => {
  const web = createRequire(join(repo, 'web', 'package.json'));
  const missing = [];
  for (const file of files()) {
    const source = readFileSync(file, 'utf8');
    for (const m of source.matchAll(/createRequire\(\s*new URL\(\s*['"]([^'"]*web\/package\.json)['"]\s*,\s*import\.meta\.url\s*\)\s*\)\(\s*['"]([^'"]+)['"]/g)) {
      if (resolve(dirname(file), m[1]) !== join(repo, 'web', 'package.json')) missing.push(`${relative(repo, file)}: ${m[1]} is not web/package.json`);
      try { web.resolve(m[2]); } catch { missing.push(`${relative(repo, file)}: '${m[2]}' is not installed in web/`); }
    }
  }
  assert.deepEqual(missing, []);
});

test('the guard catches each way a script can load a package from the wrong folder', () => {
  const file = join(repo, 'scripts', 'example.mjs');
  assert.equal(findProblems(file, "const { chromium } = createRequire(import.meta.url)('playwright');").length, 1);
  assert.equal(findProblems(file, "const require = createRequire(import.meta.url);\nconst sharp = require('sharp');").length, 1);
  assert.equal(findProblems(file, "import { chromium } from 'playwright-core';").length, 1);
  assert.equal(findProblems(file, "const m = await import('playwright');").length, 1);
  assert.deepEqual(findProblems(file, [
    "import fs from 'fs';",
    "import path from 'node:path';",
    "import { x } from '../web/lib/remote-crypto.mjs';",
    "const require = createRequire(import.meta.url);\nrequire(path.join(root, 'web/node_modules/next'));",
    "const { chromium } = createRequire(new URL('../web/package.json', import.meta.url))('playwright');",
  ].join('\n')), []);
});
