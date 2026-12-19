import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const readUi = (file) => readFileSync(new URL(`../${file}`, import.meta.url), 'utf8');

test('Settings.tsx fixes About comment, 760px breakpoint, blank-pane guard, Advanced error, and nav ellipsis', () => {
  const settings = readUi('app-ui/screens/Settings.tsx');
  assert.doesNotMatch(settings, /^\s*\/\* External: a download page/m, 'no bare JS comment rendered in About JSX');
  assert.match(settings, /matchMedia\('\(max-width:\s*760px\)'\)/, 'phone() uses 760px breakpoint');
  assert.match(settings, /setSection\(\(curr\) => curr \?\? first\)/, 'blank-pane guard restores section when resizing to desktop');
  assert.match(settings, /className="grow ellipsis">\{s\}/, 'Integrations nav labels use .ellipsis');
  const advStart = settings.indexOf('function Advanced(');
  const advEnd = settings.indexOf('type LegacyFolder');
  const adv = settings.slice(advStart, advEnd);
  const userErrMatches = adv.match(/user\.error/g) ?? [];
  assert.equal(userErrMatches.length, 3, 'Advanced renders user.error once in JSX (plus LoadingState check)');
  assert.doesNotMatch(adv, /\{user\.error && <p className="error">/, 'duplicate user.error at bottom removed');
});

test('Settings CSS fixes sticky head, card overflow, form button selector, compact .btn.sm, accent row, and --mono', () => {
  const css = readUi('app-ui/app.css');
  assert.match(css, /\.set-head\s*\{[^}]*position:\s*sticky/, '.set-head is sticky');
  assert.doesNotMatch(css, /\.set-card\s*\{[^}]*overflow:\s*hidden/, '.set-card does not clip ChannelPicker or segmented');
  assert.match(css, /\.set-form\s*>\s*button\s*\{/, '.set-form > button targets direct children only');
  assert.doesNotMatch(css, /\.set-form\s+button\s*\{/, 'descendant .set-form button rule removed');
  assert.match(css, /\.btn\.sm\s*\{[^}]*height:\s*var\(--h-sm\)/, '.btn.sm keeps compact --h-sm height inside modals');
  assert.match(css, /\.accent-row\s*\{[^}]*border-bottom:\s*0/, 'accent-row removes misplaced divider');
  assert.doesNotMatch(css, /var\(--font-mono\)/, 'undefined --font-mono replaced with --mono');
});

test('GenericCliSettings, WorkersSettings, and DiscordSettings fix error class, units, and skeletons', () => {
  const cli = readUi('app-ui/screens/GenericCliSettings.tsx');
  const workers = readUi('app-ui/screens/WorkersSettings.tsx');
  const discord = readUi('app-ui/screens/DiscordSettings.tsx');
  assert.doesNotMatch(cli, /className="set-desc"\s+role="alert"/, 'GenericCliSettings uses .error for alert');
  assert.match(cli, /className="error"\s+role="alert"/);
  assert.match(workers, />%</, 'WorkersSettings shows % unit');
  assert.match(workers, />min</, 'WorkersSettings shows min unit');
  assert.match(workers, /SkRows/, 'WorkersSettings shows loading skeleton');
  assert.match(discord, /SkRows|SkSettings/, 'DiscordSettings shows loading skeleton');
});

test('the phone lists every connected integration, read from the desktop', () => {
  const settings = readUi('app-ui/screens/Settings.tsx');
  const phone = settings.match(/const ACCOUNT_SECTIONS: Section\[\] = \[([^\]]*)\]/)?.[1] ?? '';
  for (const name of ['GitHub', 'GitLab', 'Bitbucket', 'Jira', 'Linear', 'Slack', 'Discord']) assert.match(phone, new RegExp(`'${name}'`), name);
  assert.match(settings, /source\.command\(\{ type: 'integrations' \}, 'integrations'\)/);
});
