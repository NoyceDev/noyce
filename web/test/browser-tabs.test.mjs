import assert from 'node:assert/strict';
import test from 'node:test';
import { browserAddress, moveBrowserTab, restoreBrowserTabs } from '../app-ui/ui/browser-tabs.mjs';

test('address bar resolves loopback, domains and search and rejects unsafe URLs', () => {
  assert.equal(browserAddress('localhost:5173/hello'), 'http://localhost:5173/hello');
  assert.equal(browserAddress('[::1]:3000'), 'http://[::1]:3000/');
  assert.equal(browserAddress('example.com/docs'), 'https://example.com/docs');
  assert.equal(browserAddress('react input'), 'https://www.google.com/search?q=react+input');
  for (const address of ['file:///tmp/test', 'javascript:alert(1)', 'https://a:b@site.test']) {
    assert.throws(() => browserAddress(address));
  }
});

test('restore filters invalid tabs and retains the active tab and reordered IDs', () => {
  const tabs = [{ id: 'a', url: 'http://localhost:3000' }, { id: 'b', url: '' }];
  const reordered = moveBrowserTab(tabs, 'b', -1);
  assert.deepEqual(restoreBrowserTabs({ tabs: [...reordered, tabs[0], { id: 'bad', url: 'file:///tmp' }], active: 'a' }), {
    tabs: reordered, active: 'a',
  });
});

import { clearCutoff, formatBytes, downloadStatus, groupHistory, siteLabel, suggestAddresses, bookmarkFor } from '../app-ui/ui/browser-tabs.mjs';

test('clear browsing data ranges map to a cutoff and all time clears everything', () => {
  const now = Date.UTC(2026, 11, 3, 12);
  assert.equal(clearCutoff('hour', now), now - 3_600_000);
  assert.equal(clearCutoff('day', now), now - 86_400_000);
  assert.equal(clearCutoff('week', now), now - 7 * 86_400_000);
  assert.equal(clearCutoff('all', now), 0);
  assert.throws(() => clearCutoff('year', now), /time range/);
});

test('address suggestions put bookmarks first, drop duplicates and unsafe entries', () => {
  const bookmarks = [{ url: 'https://docs.test/', title: 'Docs', favicon: '', time: 1 }];
  const history = [
    { id: '1', url: 'https://docs.test/', title: 'Docs', favicon: '', time: 9 },
    { id: '2', url: 'https://docs.test/guide', title: 'Guide', favicon: '', time: 8 },
    { id: '3', url: 'javascript:alert(1)', title: 'docs', favicon: '', time: 7 },
    { id: '4', url: 'https://other.test/', title: 'Other', favicon: '', time: 6 },
  ];
  assert.deepEqual(suggestAddresses('DOCS', history, bookmarks).map(({ url, kind }) => [url, kind]), [
    ['https://docs.test/', 'bookmark'], ['https://docs.test/guide', 'history'],
  ]);
  assert.deepEqual(suggestAddresses('  ', history, bookmarks), []);
  assert.equal(suggestAddresses('t', history, bookmarks, 2).length, 2);
});

test('history groups by day with Today and Yesterday labels', () => {
  const now = new Date(2026, 11, 3, 15).getTime();
  const entries = [
    { id: 'a', url: 'https://a.test/', title: 'A', favicon: '', time: new Date(2026, 11, 3, 9).getTime() },
    { id: 'b', url: 'https://b.test/', title: 'B', favicon: '', time: new Date(2026, 11, 2, 23).getTime() },
    { id: 'c', url: 'https://c.test/', title: 'C', favicon: '', time: new Date(2026, 10, 20, 8).getTime() },
  ];
  const groups = groupHistory(entries, now);
  assert.deepEqual(groups.map((group) => [group.label, group.entries.length]), [['Today', 1], ['Yesterday', 1], [groups[2].label, 1]]);
  assert.match(groups[2].label, /20/);
});

test('download progress and sizes read plainly', () => {
  assert.equal(formatBytes(512), '512 B');
  assert.equal(formatBytes(1536), '1.5 KB');
  assert.equal(formatBytes(5 * 1024 * 1024), '5.0 MB');
  assert.equal(downloadStatus({ state: 'progressing', received: 50, total: 200 }), '25% of 200 B');
  assert.equal(downloadStatus({ state: 'progressing', received: 2048, total: 0 }), '2.0 KB downloaded');
  assert.equal(downloadStatus({ state: 'completed', received: 2048, total: 2048 }), 'Done, 2.0 KB');
  assert.match(downloadStatus({ state: 'interrupted', received: 1, total: 2 }), /Failed.*Retry the download from the page/);
  assert.equal(downloadStatus({ state: 'cancelled', received: 1, total: 2 }), 'Cancelled');
});

test('site labels and bookmark records are built from a tab', () => {
  assert.equal(siteLabel('https://www.docs.test/a'), 'www.docs.test');
  assert.equal(siteLabel(''), 'New tab');
  assert.deepEqual(bookmarkFor({ url: 'https://a.test/', title: '', favicon: 'https://a.test/i.png' }, 5), { url: 'https://a.test/', title: 'a.test', favicon: 'https://a.test/i.png', time: 5 });
  assert.equal(bookmarkFor({ url: 'file:///x', title: 'x', favicon: '' }, 5), null);
});
