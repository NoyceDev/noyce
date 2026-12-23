import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// What noyce.dev/jake promises is listed in claims.json, each with the tests that prove it.
const web = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const read = (file) => readFileSync(path.join(web, file), 'utf8').replaceAll('&apos;', "'");
const claims = JSON.parse(read('components/jake/claims.json'));
const page = ['app/jake/JakeClient.tsx', ...['Wall', 'Door', 'Ask', 'Crew'].map((it) => `components/jake/Jake${it}.tsx`), 'components/jake/crew.ts'].map(read);
const [client, wall, door, ask, crew] = page;
const between = (text, from) => text.slice(text.indexOf(from), text.indexOf('\n];', text.indexOf(from)));
const strings = (text) => [...text.matchAll(/"([^"]+)"/g)].map((it) => it[1]);
const titles = (text) => [...text.matchAll(/(?:title|label): "([^"]+)"/g)].map((it) => it[1]);

const asked = (text) => [...text.matchAll(/you: "([^"]+)"/g)].map((it) => it[1]);

test('every promise on the page is a listed claim, and every listed claim is on the page', () => {
  const shown = [...strings(between(client, 'const NEVER')), ...titles(between(wall, 'const TILES')), ...titles(between(door, 'const KINDS')), ...asked(between(ask, 'const ASKS')), ...asked(between(crew, 'const JOBS'))];
  assert.ok(shown.length >= 20, `found only ${shown.length} promises`);
  const listed = claims.flatMap((it) => it.says);
  assert.deepEqual(shown.filter((it) => !listed.includes(it)), []);
  assert.deepEqual(listed.filter((it) => !page.some((text) => text.includes(it))), []);
});

test('every claim names tests that exist', () => {
  const names = execFileSync('git', ['grep', '-hE', '-B3', "^\\s*(async )?fn [a-z0-9_]+\\(|^\\s*test\\('", '--', 'crates', 'web/e2e'], { cwd: path.dirname(web), encoding: 'utf8', maxBuffer: 1 << 26 });
  for (const { id, tests } of claims) {
    assert.ok(tests.length, `${id} has no test`);
    for (const name of tests) assert.ok(names.includes(`fn ${name}(`) || names.includes(`test('${name}'`), `${id}: no test called ${name}`);
    // One that is skipped proves nothing.
    for (const name of tests) assert.doesNotMatch(names, new RegExp(`#\\[ignore[^\\n]*\\n[^}]*fn ${name}\\(`), `${id}: ${name} is skipped`);
  }
});
