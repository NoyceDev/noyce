import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const css = readFileSync(new URL('../app-ui/app.css', import.meta.url), 'utf8');
const primitives = readFileSync(new URL('../app-ui/ui/Primitives.tsx', import.meta.url), 'utf8');

test('a clickable list row has a visible focus ring and no inline style reset', () => {
  assert.match(css, /\.list-row-main:focus-visible\s*\{[^}]*outline:\s*2px solid/);
  assert.doesNotMatch(primitives, /all:\s*'?unset/);
});
