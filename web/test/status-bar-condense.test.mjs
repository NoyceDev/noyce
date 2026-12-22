import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { usedTone } from '../app-ui/ui/format.ts';
import { condenseUsage, FOOTER_MAX_CHIPS, leftWithWindow, windowTipLabel } from '../app-ui/ui/status-usage.ts';

const row = (provider, left) => ({ provider, headline: { leftPct: left }, windows: [] });

test('the footer keeps up to four accounts as they are', () => {
  const usage = [row('claude-code', 10), row('codex', 50), row('claude-code', 80), row('antigravity', 30)];
  assert.equal(FOOTER_MAX_CHIPS, 4);
  assert.deepEqual(condenseUsage(usage), { shown: usage, more: 0 });
});

test('past four accounts the footer shows the one closest to its limit per agent, plus the rest as +N', () => {
  const usage = [
    row('claude-code', 60), row('claude-code', 5), row('codex', 40), row('codex', 70),
    row('antigravity', null), row('claude-code', 90), row('codex', 20), row('antigravity', 30),
  ];
  const { shown, more } = condenseUsage(usage);
  assert.deepEqual(new Set(shown.map((p) => `${p.provider}:${p.headline.leftPct}`)), new Set(['claude-code:5', 'codex:20', 'antigravity:30']));
  assert.equal(more, 5);
});

test('windowTipLabel deduplicates repeated window suffixes', () => {
  assert.equal(windowTipLabel('Weekly', 'Weekly'), 'Weekly');
  assert.equal(windowTipLabel('Weekly', 'weekly'), 'Weekly');
  assert.equal(windowTipLabel('Weekly', 'All models Weekly'), 'All models Weekly');
  assert.equal(windowTipLabel('Weekly', '7d'), 'Weekly (7d)');
  assert.equal(windowTipLabel('Session', '5h'), 'Session (5h)');
});

test('status-tip CSS prevents horizontal overflow inside nowrap .status-usage', () => {
  const css = readFileSync(new URL('../app-ui/app.css', import.meta.url), 'utf8');
  assert.match(css, /\.status-tip\s*\{[^}]*white-space:\s*normal/);
  assert.match(css, /\.status-tip-row\s*\{[^}]*grid-template-columns:\s*minmax\(0,\s*1fr\)\s+auto/);
  assert.match(css, /\.status-tip-val\s*\{[^}]*white-space:\s*nowrap/);
});

test('every limit number is "left" and names its window', () => {
  assert.equal(leftWithWindow('Weekly', 24.6), 'Weekly 25% left');
  assert.equal(leftWithWindow('Session', 86), 'Session 86% left');
  assert.equal(leftWithWindow('', 40), '40% left');
});

// Issue: the status bar printed "73%" left beside a bar filled to 73%, and a filling bar reads as
// "used", so people read the number as used too. A meter now says what is used, number and bar alike.
test('limit meters show what is used, number and bar alike', () => {
  for (const file of ['../app-ui/shell/StatusBar.tsx', '../app-ui/screens/Insights.tsx']) {
    const src = readFileSync(new URL(file, import.meta.url), 'utf8');
    assert.doesNotMatch(src, /% left|limit left/, file);
    assert.match(src, /% used/, file);
  }
});

test('limit meters turn yellow past half, orange past 85% and red when used up', () => {
  assert.deepEqual([null, 0, 50, 51, 85, 86, 99, 100].map(usedTone), ['', '', '', 'warn', 'warn', 'high', 'high', 'danger']);
});

test('condenseUsage handles expired providers with no windows alongside active accounts', () => {
  const expired = { provider: 'claude-code', headline: null, windows: [] };
  const usage = [expired, row('codex', 40), row('antigravity', 60), row('claude-code', 15), row('codex', 80)];
  const { shown, more } = condenseUsage(usage);
  assert.equal(shown.length, 3);
  assert.equal(more, 2);
});

test('Insights contains no double-encoded UTF-8 mojibake', () => {
  const insights = readFileSync(new URL('../app-ui/screens/Insights.tsx', import.meta.url), 'utf8');
  assert.ok(!insights.includes('Â·'), 'Insights.tsx must not contain Â· mojibake');
});

test('a nearly used limit has its own orange, never the accent, which can be grey', async () => {
  const { readFile } = await import('node:fs/promises');
  const css = await readFile(new URL('../app-ui/app.css', import.meta.url), 'utf8');
  for (const rule of ['.meter > span.high', '.limit-line .left.high', '.status-agent.high .status-meter > span']) {
    const body = css.split(`${rule} {`)[1]?.split('}')[0];
    assert.match(body || '', /var\(--high\)/, rule);
  }
  assert.equal(css.match(/--high:/g).length, css.match(/--danger:/g).length, 'every theme that sets --danger sets --high');
  assert.equal(css.split('.meter > span.warn {').length, 2, 'one colour for the yellow band');
});
