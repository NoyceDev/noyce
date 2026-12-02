import test from 'node:test';
import assert from 'node:assert/strict';
import {
  dateRangeToBounds,
  formatSearchError,
  groupHitsByChat,
  parseSnippetParts,
  sidebarChatHits,
} from '../app-ui/shell/message-search.ts';

test('parseSnippetParts splits <mark> segments and decodes HTML entities safely', () => {
  const parts = parseSnippetParts('Fix &lt;script&gt; <mark>oauth</mark> &amp; <mark>token</mark> flow');
  assert.deepEqual(parts, [
    { text: 'Fix <script> ', mark: false },
    { text: 'oauth', mark: true },
    { text: ' & ', mark: false },
    { text: 'token', mark: true },
    { text: ' flow', mark: false },
  ]);
  assert.deepEqual(parseSnippetParts(''), []);
});

test('groupHitsByChat groups hits by chat_id while preserving recency order', () => {
  const groups = groupHitsByChat([
    {
      event_id: 'e1',
      chat_id: 'c1',
      title: 'Auth fix',
      project_id: 'p1',
      project: 'Alpha',
      agent: 'claude-code',
      role: 'user',
      timestamp: '2026-11-10T10:05:00Z',
      snippet: 'Fix <mark>oauth</mark>',
    },
    {
      event_id: 'e2',
      chat_id: 'c2',
      title: '',
      project_id: 'p2',
      project: 'Beta',
      agent: 'codex',
      role: 'tool',
      timestamp: '2026-11-10T10:04:00Z',
      snippet: 'cargo test <mark>oauth</mark>',
    },
    {
      event_id: 'e3',
      chat_id: 'c1',
      title: 'Auth fix',
      project_id: 'p1',
      project: 'Alpha',
      agent: 'claude-code',
      role: 'assistant',
      timestamp: '2026-11-10T10:03:00Z',
      snippet: 'Updated <mark>oauth</mark> callback',
    },
  ]);

  assert.equal(groups.length, 2);
  assert.equal(groups[0].chatId, 'c1');
  assert.equal(groups[0].hits.length, 2);
  assert.equal(groups[1].chatId, 'c2');
  assert.equal(groups[1].title, 'Untitled chat');
});

test('dateRangeToBounds computes expected ISO lower bounds', () => {
  const now = new Date('2026-11-15T12:00:00.000Z');
  assert.deepEqual(dateRangeToBounds('all', now), {});
  assert.equal(dateRangeToBounds('24h', now).from, '2026-11-14T12:00:00.000Z');
  assert.equal(dateRangeToBounds('7d', now).from, '2026-11-08T12:00:00.000Z');
  assert.equal(dateRangeToBounds('30d', now).from, '2026-10-16T12:00:00.000Z');
});

test('formatSearchError returns actionable plain-English copy', () => {
  assert.match(
    formatSearchError(new Error('Enter at least one search term to search messages.')),
    /Enter at least one search term/,
  );
  assert.match(
    formatSearchError(new Error('network timeout')),
    /Could not search messages: network timeout.*try again\./,
  );
  assert.match(
    formatSearchError(null),
    /Could not search messages because the local daemon did not respond/,
  );
});

test('sidebarChatHits reads chat_id, dedupes per chat and strips highlight tags', () => {
  const hits = sidebarChatHits([
    { chat_id: 'c1', snippet: 'please <mark>retry</mark> the &lt;job&gt;' },
    { chat_id: 'c1', snippet: 'retry again' },
    { chat_id: 'c2', snippet: '<mark>retry</mark>' },
  ]);
  assert.deepEqual(hits, [
    { id: 'c1', snippet: 'please retry the <job>' },
    { id: 'c2', snippet: 'retry' },
  ]);
  assert.deepEqual(sidebarChatHits([]), []);
});
