import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  branchNameForIssue,
  initialPromptForIssue,
  jiraSearchRequest,
  isValidJiraSiteUrl,
  formatJiraError,
  isValidJiraProjectKey,
  jiraErrorCode,
  jiraErrorNeedsSettings,
} from '../app-ui/ui/jira.ts';

test('branchNameForIssue normalizes Jira keys into clean git branch names', () => {
  assert.equal(branchNameForIssue('ENG-42'), 'eng-42');
  assert.equal(branchNameForIssue('  OPS_108  '), 'ops-108');
  assert.equal(branchNameForIssue(''), 'jira-issue');
});

test('initialPromptForIssue combines key, summary, and optional description', () => {
  assert.equal(
    initialPromptForIssue({ key: 'ENG-42', summary: 'Fix login timeout', description: 'Retry after 30s.' }),
    'ENG-42: Fix login timeout\n\nRetry after 30s.',
  );
  assert.equal(
    initialPromptForIssue({ key: 'ENG-42', summary: 'Fix login timeout', description: '   ' }),
    'ENG-42: Fix login timeout',
  );
});

test('jiraSearchRequest prefers explicit JQL and otherwise sends the simple filter', () => {
  assert.deepEqual(
    jiraSearchRequest({ jql: ' project = ENG ORDER BY updated DESC ', q: 'ignored', mine: false }),
    { type: 'jira_issues', jql: 'project = ENG ORDER BY updated DESC' },
  );
  assert.deepEqual(jiraSearchRequest({ q: ' timeout ', mine: true }), { type: 'jira_issues', mine: true, q: 'timeout' });
  assert.deepEqual(jiraSearchRequest({ mine: false }), { type: 'jira_issues', mine: false });
  assert.deepEqual(jiraSearchRequest({}), { type: 'jira_issues', mine: true });
});

test('isValidJiraSiteUrl accepts https and local mock URLs only', () => {
  assert.equal(isValidJiraSiteUrl('https://acme.atlassian.net'), true);
  assert.equal(isValidJiraSiteUrl('http://127.0.0.1:4100'), true);
  assert.equal(isValidJiraSiteUrl('http://example.com'), false);
  assert.equal(isValidJiraSiteUrl(''), false);
});

test('formatJiraError preserves server error copy and falls back cleanly', () => {
  assert.equal(
    formatJiraError(new Error('Jira rejected your email or API token.'), 'Could not connect.'),
    'Jira rejected your email or API token.',
  );
  assert.equal(formatJiraError(null, 'Could not connect.'), 'Could not connect.');
});

test('isValidJiraSiteUrl rejects look-alike local hosts and embedded credentials', () => {
  assert.equal(isValidJiraSiteUrl('http://localhost.evil.com'), false);
  assert.equal(isValidJiraSiteUrl('http://127.0.0.1.evil.com'), false);
  assert.equal(isValidJiraSiteUrl('http://localhost@evil.com'), false);
  assert.equal(isValidJiraSiteUrl('http://localhost:8080'), true);
});

test('isValidJiraProjectKey needs capitals and digits starting with a letter', () => {
  assert.equal(isValidJiraProjectKey('ENG'), true);
  assert.equal(isValidJiraProjectKey('eng2'), true);
  assert.equal(isValidJiraProjectKey('Done'), true);
  assert.equal(isValidJiraProjectKey('2ENG'), false);
  assert.equal(isValidJiraProjectKey('E'), false);
  assert.equal(isValidJiraProjectKey('EN G'), false);
});

test('error codes decide when the settings shortcut shows', () => {
  const err = Object.assign(new Error('x'), { code: 'jira_not_configured' });
  assert.equal(jiraErrorCode(err), 'jira_not_configured');
  assert.equal(jiraErrorCode(new Error('x')), '');
  // A refused command (from the computer or a phone) carries the code in its reply.
  assert.equal(jiraErrorCode(Object.assign(new Error('x'), { reply: { type: 'error', code: 'jira_bad_token' } })), 'jira_bad_token');
  assert.equal(jiraErrorNeedsSettings('jira_bad_token'), true);
  assert.equal(jiraErrorNeedsSettings('jira_not_found'), false);
});

const readUi = (file) => readFileSync(new URL(`../${file}`, import.meta.url), 'utf8');

test('Jira CSS uses valid theme tokens and compact status badge', () => {
  const css = readUi('app-ui/app.css');
  const jiraSection = css.slice(css.indexOf('/* Jira integration:'), css.indexOf('/* Browser pane:'));
  assert.doesNotMatch(jiraSection, /var\(--(border|r|surface)\)/, 'undefined tokens removed from Jira CSS');
  assert.match(css, /\.jira-status-badge\s*\{/, 'compact jira-status-badge defined');
  assert.match(jiraSection, /\.jira-issue-row\s*\{[^}]*white-space:\s*normal/, 'jira-issue-row allows text wrapping');
  assert.match(jiraSection, /\.jira-picker\s*\{[^}]*height:/, 'jira-picker has stabilized height');
  assert.match(jiraSection, /\.jira-picker-footer\s*>\s*\.jira-actions\s*\{[^}]*justify-content:\s*flex-end/, 'jira-picker-footer actions right-aligned');
  assert.match(css, /\.jira-unlink-btn::after/, 'jira-unlink-btn expands touch target');
});

test('JiraPicker and SessionToolbar wire compact badge, JQL inside form, and settings callback', () => {
  const picker = readUi('app-ui/shell/JiraPicker.tsx');
  const toolbar = readUi('app-ui/shell/SessionToolbar.tsx');
  const settings = readUi('app-ui/screens/Settings.tsx');
  assert.match(picker, /<StatusBadge tone=\{jiraStatusTone/);
  assert.doesNotMatch(picker, /<span className="pill">\{issue\.status\}<\/span>/);
  assert.match(toolbar, /className="jira-status-badge"/);
  assert.doesNotMatch(toolbar, /<span className="pill">\{jiraLink\.status\}<\/span>/);
  const formStart = picker.indexOf('<form');
  const formEnd = picker.indexOf('</form>');
  const jqlRow = picker.indexOf('className="jira-jql-row"');
  assert.ok(formStart !== -1 && formEnd !== -1 && jqlRow > formStart && jqlRow < formEnd, 'jira-jql-row is inside <form>');
  assert.match(toolbar, /onOpenSettings\?:/, 'SessionToolbar accepts onOpenSettings');
  assert.match(toolbar, /onOpenSettings=\{onOpenSettings\}/, 'SessionToolbar forwards onOpenSettings to JiraPicker');
  const jiraSettings = settings.slice(settings.indexOf('function JiraSettings'));
  assert.match(jiraSettings, /<AskButton className="btn danger[^>]*onConfirm=\{disconnect\}/, 'Disconnect uses danger button styling');
  assert.match(jiraSettings, /<FormResult/, 'JiraSettings uses shared FormResult');
  assert.match(picker, /id="jira-model-select"/, 'JiraPicker exposes model selector alongside agent');
  assert.match(picker, /source\.launch\(agent,\s*targetFolder,\s*pickedModel \|\| undefined/, 'JiraPicker passes picked model to launch');
});
