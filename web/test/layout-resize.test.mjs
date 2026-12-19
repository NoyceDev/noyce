import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const css = readFileSync(new URL('../app-ui/app.css', import.meta.url), 'utf8');
const toolbar = readFileSync(new URL('../app-ui/shell/SessionToolbar.tsx', import.meta.url), 'utf8');

test('.btn keeps labels on a single line', () => {
  assert.match(css, /\.btn\s*\{[^}]*white-space:\s*nowrap/);
});

test('.session-toolbar sync button uses .st-label and .chat-export 44px target is scoped away from 761-899px desktop', () => {
  assert.match(toolbar, /className="tabular st-label"/);
  assert.doesNotMatch(css, /@media \(max-width: 899px\), \(pointer: coarse\)\s*\{\s*\.chat-export/);
  assert.match(css, /@media \(max-width: 760px\), \(pointer: coarse\)\s*\{\s*\.chat-export/);
});

test('worker chat pane collapses Open as main chat label at <= 480px', () => {
  assert.match(css, /@container \(max-width: 480px\)\s*\{\s*\.chat-pane-open-label\s*\{\s*display:\s*none;\s*\}/);
});

test('composer bar keeps right-alignment without dictate-btn, shrinks model-btn, and avoids 44px effort-btn inflation', () => {
  assert.doesNotMatch(css, /\.composer \.bar > \.grow\s*\{\s*display:\s*none;\s*\}/);
  // A narrow composer shortens the model name before anything wraps (e2e/narrow-chat-pane.spec.ts).
  assert.match(css, /\.composer \.bar > \.model-btn\[aria-haspopup='menu'\]\s*\{\s*flex:\s*1000 1 0;\s*min-width:\s*48px;\s*max-width:\s*max-content;/);
  assert.doesNotMatch(css, /\.composer \.bar > \.effort-btn\s*\{[^}]*44px/);
});

test('WorkersPane grids use minmax(0, 1fr) to prevent horizontal overflow', () => {
  assert.match(css, /\.wk-pane-body\s*\{[^}]*grid-template-columns:\s*minmax\(0,\s*1fr\)/);
  assert.match(css, /\.wk-card\s*\{[^}]*grid-template-columns:\s*minmax\(0,\s*1fr\)/);
  assert.match(css, /\.wk-group\s*\{[^}]*grid-template-columns:\s*minmax\(0,\s*1fr\)/);
  assert.match(css, /\.wk-plan-workers\s*\{[^}]*grid-template-columns:\s*minmax\(0,\s*1fr\)/);
});

test('global .app .row-actions > .btn { flex: 1 } is removed and .overview .ov-row > .grow can shrink', () => {
  assert.doesNotMatch(css, /\.app \.row-actions > \.btn\s*\{\s*flex:\s*1;/);
  assert.match(css, /\.overview \.ov-row > \.grow\s*\{\s*flex:\s*1 1 auto;\s*min-width:\s*0;/);
});

test('chat toast stays inside its pane: centred without a transform the .notice animation would override', () => {
  const rule = css.match(/\.chat-composer > \.chat-toast\s*\{([^}]*)\}/)?.[1] ?? '';
  assert.doesNotMatch(rule, /transform/);
  assert.match(rule, /left:\s*0;\s*right:\s*0;/);
  assert.match(rule, /margin:\s*0 auto/);
  assert.match(rule, /max-width:\s*min\(560px,\s*calc\(100% - 32px\)\)/);
});
