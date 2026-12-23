import assert from 'node:assert/strict';
import test from 'node:test';
import { aboveNotices, browserAddress, hideBrowserView, moveBrowserTab, paneCovered, restoreBrowserTabs, showBrowserView } from '../app-ui/ui/browser-tabs.mjs';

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

/** A stand-in DOM element: a box, whether a closed <details> holds it, and whether it is drawn. */
const box = (x, y, width, height, { closed = false, drawn = true, inline = false } = {}) => ({
  getBoundingClientRect: () => ({ x, y, width, height, right: x + width, bottom: y + height }),
  closest: (selector) => (selector === 'details:not([open])' && closed ? {} : null),
  checkVisibility: () => drawn,
  parentElement: { matches: (selector) => inline && selector === 'details' },
});
const page = box(300, 300, 900, 400);
const under = (...elements) => paneCovered(page, { querySelectorAll: () => elements }, () => ({ visibility: 'visible', position: 'absolute' }));

test('the page view stays visible beside closed menus and hides under open ones', () => {
  // The sidebar chat rows keep their closed action menus laid out over the left edge of the page.
  assert.equal(under(box(246, 323, 300, 127, { closed: true }), box(249, 598, 294, 162, { closed: true })), false);
  assert.equal(under(box(246, 323, 300, 127, { drawn: false })), false);
  assert.equal(under(box(246, 323, 300, 127)), true);
  assert.equal(under(box(10, 10, 100, 100)), false);
  assert.equal(under(box(0, 0, 0, 0)), false);
});

test('the page ends above a notice that lies over it', () => {
  const area = { x: 300, y: 300, width: 900, height: 400 };
  const notes = (...elements) => aboveNotices(area, { querySelectorAll: () => elements });
  assert.equal(notes(), area);
  assert.equal(notes(box(10, 600, 100, 60)), area);
  assert.deepEqual(notes(box(900, 640.5, 280, 40), box(900, 660, 280, 40)), { ...area, height: 340 });
  assert.equal(notes(box(300, 290, 900, 40)).height, 0);
});

test('Close preview hides the browser pane and opening it again keeps the same pane and tabs', () => {
  const opened = showBrowserView([], undefined, 'pane-1');
  assert.deepEqual(opened, [{ id: 'pane-1', url: '' }]);
  const closed = hideBrowserView(opened, 'pane-1');
  // The pane (and so its saved tabs, which are keyed by pane id) is still there, only hidden.
  assert.deepEqual(closed, [{ id: 'pane-1', url: '', hidden: true }]);
  assert.deepEqual(showBrowserView(closed, undefined, 'unused'), [{ id: 'pane-1', url: '', hidden: false }]);
  // Opening a link while closed shows the same pane and asks it to open the address.
  assert.deepEqual(showBrowserView(closed, 'https://example.com/', 'unused'), [{ id: 'pane-1', url: 'https://example.com/', request: 1 }]);
  assert.equal(hideBrowserView(closed, 'pane-1')[0], closed[0]);
});

test('Browser preview reuses the chosen pane, and a fresh request adds another', () => {
  const two = [{ id: 'pane-1', url: 'https://a.test/' }, { id: 'pane-2', url: 'https://b.test/' }];
  // The pane in use (not always the first) gets the address.
  assert.deepEqual(showBrowserView(two, 'https://c.test/', 'pane-2'), [two[0], { id: 'pane-2', url: 'https://c.test/', request: 1 }]);
  assert.deepEqual(showBrowserView(two, undefined, 'pane-3', true), [...two, { id: 'pane-3', url: '' }]);
});

import { AGENT_GRACE_MS, AGENT_STRIP_PX, browserViewBounds, classifyBrowserError, dedupeRecentSites, reorderBrowserTab, shouldKeepAgentToast } from '../app-ui/ui/browser-tabs.mjs';

test('browser view bounds reserve a constant strip while the agent indicator is active and never shift between actions', () => {
  const host = { x: 100, y: 80, width: 600, height: 500 };
  assert.deepEqual(browserViewBounds(host, false), { x: 100, y: 80, width: 600, height: 500 });
  const active = browserViewBounds(host, true);
  assert.deepEqual(active, { x: 100, y: 80, width: 600, height: 500 - AGENT_STRIP_PX });
  assert.deepEqual(browserViewBounds({ x: 0, y: 0, width: 100, height: 10 }, true), { x: 0, y: 0, width: 100, height: 0 });
});

test('agent indicator enters a 5s grace window only after a successful action while the chat is still running', () => {
  assert.equal(AGENT_GRACE_MS, 5000);
  assert.equal(shouldKeepAgentToast({ result: { ok: true } }, 'running'), true);
  assert.equal(shouldKeepAgentToast({ result: { ok: true } }, 'idle'), false);
  assert.equal(shouldKeepAgentToast({ stopped: true }, 'running'), false);
  assert.equal(shouldKeepAgentToast({ error: 'failed' }, 'running'), false);
});

test('drag reorder moves tabs by id and ignores invalid ids', () => {
  const tabs = [{ id: 'a', url: '' }, { id: 'b', url: '' }, { id: 'c', url: '' }];
  assert.deepEqual(reorderBrowserTab(tabs, 'c', 'a').map((t) => t.id), ['c', 'a', 'b']);
  assert.deepEqual(reorderBrowserTab(tabs, 'a', 'c').map((t) => t.id), ['b', 'c', 'a']);
  assert.equal(reorderBrowserTab(tabs, 'missing', 'a'), tabs);
  assert.equal(reorderBrowserTab(tabs, 'a', 'a'), tabs);
});

test('classifyBrowserError distinguishes offline, refused, dns, ssl, and timeout errors', () => {
  assert.equal(classifyBrowserError('net::ERR_INTERNET_DISCONNECTED').category, 'offline');
  assert.equal(classifyBrowserError('Could not load the page because nothing is listening at this address.').autoRetrySec, 5);
  assert.equal(classifyBrowserError('', 'dns', 'ERR_NAME_NOT_RESOLVED').category, 'dns');
  assert.equal(classifyBrowserError('ERR_CERT_AUTHORITY_INVALID').category, 'ssl');
  assert.equal(classifyBrowserError('ERR_TIMED_OUT').category, 'timeout');
});

test('dedupeRecentSites orders newest first and deduplicates by origin and pathname', () => {
  const visits = [
    { id: '1', url: 'https://a.test/docs?v=1', title: 'Old', favicon: '', time: 10 },
    { id: '2', url: 'https://a.test/docs?v=2', title: 'New', favicon: '', time: 30 },
    { id: '3', url: 'https://b.test/', title: 'B', favicon: '', time: 20 },
    { id: '4', url: 'javascript:alert(1)', title: 'Bad', favicon: '', time: 40 },
  ];
  assert.deepEqual(dedupeRecentSites(visits).map((v) => v.title), ['New', 'B']);
});
