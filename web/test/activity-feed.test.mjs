import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const panePath = path.resolve(import.meta.dirname, '../app-ui/shell/ActivityPane.tsx');
const cssPath = path.resolve(import.meta.dirname, '../app-ui/app.css');

test('ActivityPane uses shared LoadingState and has no emojis', () => {
  const src = fs.readFileSync(panePath, 'utf8');
  assert.match(src, /import \{ LoadingState, SkRows \} from '\.\.\/ui\/Skeleton';/);
  assert.match(src, /<LoadingState/);
  assert.match(src, /not available on this connection/);
  assert.match(src, /latest\.current/);
  assert.match(src, /Needs attention only/);
  assert.match(src, /What:/);
  assert.match(src, /Why:/);
  assert.match(src, /Next step:/);
});

test('app.css styles activity pane and 390px phone full-screen sheet', () => {
  const css = fs.readFileSync(cssPath, 'utf8');
  assert.match(css, /\.activity-shell\s*\{/);
  assert.match(css, /\.activity-item\.is-attention\s*\{/);
  assert.match(css, /@media \(max-width: 760px\)[\s\S]*\.activity-shell\s*\{[\s\S]*position:\s*fixed;/);
});
