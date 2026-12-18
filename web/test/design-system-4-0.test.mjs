import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const readUi = (file) => readFileSync(new URL(`../${file}`, import.meta.url), 'utf8');

test('PR 4.0 SessionToolbar removes idle Jira button, hides 0/0 sync counts, and exposes renderTrailing', () => {
  const toolbar = readUi('app-ui/shell/SessionToolbar.tsx');
  assert.doesNotMatch(toolbar, /className="btn sm st-jira"/, 'idle Jira button removed from toolbar');
  assert.match(toolbar, /\{jiraLinked && \(/, 'Jira badge renders only when linked');
  assert.match(toolbar, /const hasSyncDelta = Boolean\(gitBranch && \(gitBranch\.behind > 0 \|\| gitBranch\.ahead > 0\)\)/, 'sync delta guard present');
  assert.match(toolbar, /\{hasSyncDelta && \(/, 'sync count label rendered only when ahead or behind is non-zero');
  assert.match(toolbar, /renderTrailing\?:\s*\(helpers:\s*\{\s*openJiraPicker:\s*\(\)\s*=>\s*void\s*\}\)\s*=>\s*ReactNode/, 'renderTrailing helper exposed');
});

test('PR 4.0 PreviewPorts hides itself unless worktree reserves ports or has active previews', () => {
  const ports = readUi('app-ui/ui/PreviewPorts.tsx');
  assert.match(ports, /if \(!probe \|\| \(probe\.range === null && probe\.previews\.length === 0\)\) return null;/, 'PreviewPorts stays hidden until reserved or active');
  assert.match(ports, /className="st-preview-dot"/, 'active listeners show compact indicator dot');
  assert.match(ports, /initialResult=\{probe\}/, 'PortSheet hydrates from probe without refetch flicker');
});

test('PR 4.0 Chat places PlanModeToggle inside Composer toolbar and exposes Jira in AddPaneMenu', () => {
  const chat = readUi('app-ui/screens/Chat.tsx');
  const composer = readUi('app-ui/shell/Composer.tsx');
  assert.match(chat, /planModeControl=\{!watchOnly && setup\?\.planMode != null \? \(\s*<PlanModeToggle/, 'PlanModeToggle passed into Composer');
  assert.doesNotMatch(chat, /<LiveActivityPill[^>]*\/>\s*\{!watchOnly && setup\?\.planMode != null && <PlanModeToggle/, 'PlanModeToggle removed above composer box');
  assert.match(chat, /renderTrailing=\{\(\{\s*openJiraPicker\s*\}\)/, 'Chat wires openJiraPicker into AddPaneMenu');
  assert.match(chat, /onClick=\{openJiraPicker\}>Link Jira issue/, 'AddPaneMenu retains Link Jira issue action');
  assert.match(composer, /planModeControl\?:\s*ReactNode;/, 'Composer accepts planModeControl prop');
  assert.match(composer, /\{planModeControl\}\s*<span className="grow" \/>/, 'Composer renders planModeControl inside bottom bar');
});

test('PR 4.0 app.css defines tonal hairlines, floating surface, composer gradient fade seam, and motion/contrast fallbacks', () => {
  const css = readUi('app-ui/app.css');
  assert.match(css, /--hairline:/, '--hairline token defined');
  assert.match(css, /--surface-floating:/, '--surface-floating token defined');
  assert.match(css, /\.chat-composer::before\s*\{[^}]*linear-gradient\(/, 'composer vertical gradient seam defined');
  assert.match(css, /\.composer \.plan-toggle\s*\{/, '.composer .plan-toggle styles defined');
  assert.match(css, /\.st-preview-dot\s*\{/, '.st-preview-dot styles defined');
  assert.match(css, /@media \(prefers-reduced-transparency: reduce\)/, 'reduced-transparency fallback preserved');
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/, 'reduced-motion fallback preserved');
  assert.match(css, /:root\[data-contrast='high'\]/, 'high-contrast rules preserved');
});

test('PR 4.0 Chat renders transient toast inside .chat-composer above the viewport-docked composer', () => {
  const chat = readUi('app-ui/screens/Chat.tsx');
  const css = readUi('app-ui/app.css');
  assert.match(chat, /<div className="chat-composer"[^\n]*\s*\{\/\*[\s\S]*?\*\/\}\s*\{error[^?\n]*\? <p className="chat-toast notice" role="alert">[^\n]*\n\s*: toast && <p className=\{`transient-notice chat-toast/, 'chat toast and errors stay pinned in .chat-composer');
  assert.match(css, /\.chat-composer > \.chat-toast\s*\{/, '.chat-toast spacing rule defined');
});
