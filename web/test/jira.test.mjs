import test from 'node:test';
import assert from 'node:assert/strict';
import {
  branchNameForIssue,
  initialPromptForIssue,
  buildJiraSearchParams,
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

test('buildJiraSearchParams prefers explicit JQL and otherwise encodes simple filter', () => {
  assert.equal(
    buildJiraSearchParams({ jql: 'project = ENG ORDER BY updated DESC', q: 'ignored', mine: false }),
    'jql=project+%3D+ENG+ORDER+BY+updated+DESC',
  );
  assert.equal(
    buildJiraSearchParams({ q: 'timeout', mine: true }),
    'mine=true&q=timeout',
  );
  assert.equal(
    buildJiraSearchParams({ mine: false }),
    'mine=false',
  );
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
  assert.equal(jiraErrorNeedsSettings('jira_bad_token'), true);
  assert.equal(jiraErrorNeedsSettings('jira_not_found'), false);
});
