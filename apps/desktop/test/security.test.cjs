const test = require('node:test');
const assert = require('node:assert/strict');
const { daemonUrl, isDaemonNavigation } = require('../dist/security.js');

test('accepts only valid daemon metadata and generates a loopback URL', () => {
  assert.equal(daemonUrl({ port: 41738, token: 'a'.repeat(64) }), `http://127.0.0.1:41738/?token=${'a'.repeat(64)}`);
  for (const value of [null, {}, {port: 0, token: 'a'.repeat(64)}, {port: 65536, token: 'a'.repeat(64)}, {port: 41738, token: 'bad'}, {port: '41738', token: 'a'.repeat(64)}]) {
    assert.equal(daemonUrl(value), null);
  }
});

test('navigation cannot escape the selected loopback daemon', () => {
  assert.equal(isDaemonNavigation('http://127.0.0.1:41738/#sessions', 41738), true);
  for (const url of ['https://127.0.0.1:41738/', 'http://localhost:41738/', 'http://127.0.0.1:1234/', 'https://example.com/', 'javascript:alert(1)', 'http://user@127.0.0.1:41738/']) {
    assert.equal(isDaemonNavigation(url, 41738), false);
  }
});

test('daemon inherits its environment', () => {
  const { daemonEnvironment } = require('../dist/security.js');
  assert.deepEqual(daemonEnvironment({ NOYCE_HOME: '/test/new', OTHER: 'kept' }), { NOYCE_HOME: '/test/new', OTHER: 'kept' });
});

test('tray status shows daemon-provided ongoing counts and handles malformed data', () => {
  const { trayTooltip } = require('../dist/security.js');
  assert.equal(trayTooltip({ ongoing_count: 0 }), 'No ongoing sessions (estimated)');
  assert.equal(trayTooltip({ ongoing_count: 1 }), '1 ongoing session (estimated)');
  assert.equal(trayTooltip({ ongoing_count: 3 }), '3 ongoing sessions (estimated)');
  // awaiting_approval_count and worker_count surfaced in tooltip
  assert.equal(trayTooltip({ ongoing_count: 2, awaiting_approval_count: 1 }), '2 ongoing sessions · 1 awaiting approval (estimated)');
  assert.equal(trayTooltip({ ongoing_count: 1, awaiting_approval_count: 0 }), '1 ongoing session (estimated)');
  assert.equal(trayTooltip({ ongoing_count: 1, worker_count: 9 }), '1 ongoing session, 9 workers (estimated)');
  assert.equal(trayTooltip({ ongoing_count: 0, worker_count: 9 }), 'No ongoing sessions, 9 workers (estimated)');
  assert.equal(trayTooltip({ ongoing_count: 2, worker_count: 9, awaiting_approval_count: 1 }), '2 ongoing sessions, 9 workers · 1 awaiting approval (estimated)');
  for (const value of [null, {}, {ongoing_count: -1}, {ongoing_count: 1.5}, {ongoing_count: '3'}]) {
    assert.equal(trayTooltip(value), 'Noyce: daemon unavailable');
  }
});

test('tray count selects a numbered icon only for ongoing sessions', () => {
  const { trayBadgeName } = require('../dist/security.js');
  assert.equal(trayBadgeName({ ongoing_count: 0 }), 'noyce-tray.ico');
  assert.equal(trayBadgeName({ ongoing_count: 3 }), 'noyce-tray-3.png');
  assert.equal(trayBadgeName({ ongoing_count: 27 }), 'noyce-tray-9plus.png');
  assert.equal(trayBadgeName({ ongoing_count: '3' }), 'noyce-tray.ico');
});

test('renderer requests are limited to local daemon resources and local generated blobs', () => {
  const { isAllowedResource } = require('../dist/security.js');
  assert.equal(isAllowedResource('http://127.0.0.1:41738/noyce-tokens.css', 41738), true);
  assert.equal(isAllowedResource('blob:http://127.0.0.1:41738/123', 41738), true);
  assert.equal(isAllowedResource('data:image/png;base64,AA==', 41738), true);
  for (const url of ['https://example.com/a', 'http://localhost:41738/', 'blob:https://example.com/id', 'file:///etc/passwd', 'javascript:alert(1)']) {
    assert.equal(isAllowedResource(url, 41738), false);
  }
});

test('default HTTP port is treated as port 80 for local navigation', () => {
  assert.equal(isDaemonNavigation('http://127.0.0.1:80/health', 80), true);
});

test('terminal resources allow only the daemon PTY WebSocket while navigation stays HTTP-only', () => {
  const { isAllowedResource } = require('../dist/security.js');
  const terminal = 'ws://127.0.0.1:41738/api/v1/sessions/codex-host/pty?token=test';
  assert.equal(isAllowedResource(terminal, 41738), true);
  assert.equal(isDaemonNavigation(terminal, 41738), false);
  for (const url of [
    terminal.replace('41738', '1234'), terminal.replace('127.0.0.1', 'localhost'),
    terminal.replace('127.0.0.1', 'example.com'), terminal.replace('ws:', 'wss:'),
    terminal.replace('/pty?', '/stop?'), terminal.replace('/api/v1/sessions/codex-host/pty', '/other'),
    terminal.replace('127.0.0.1', 'user@127.0.0.1'), `${terminal}#fragment`,
  ]) assert.equal(isAllowedResource(url, 41738), false, url);
});

test('the Device pane video WebSocket is allowed, so live video is not cancelled into screenshots', () => {
  const { isAllowedResource } = require('../dist/security.js');
  const stream = 'ws://127.0.0.1:41738/api/v1/device/stream?serial=cd0e1313&token=test';
  assert.equal(isAllowedResource(stream, 41738), true);
  assert.equal(isDaemonNavigation(stream, 41738), false);
  for (const url of [
    stream.replace('41738', '1234'), stream.replace('127.0.0.1', 'localhost'),
    stream.replace('ws:', 'wss:'), stream.replace('/device/stream', '/device/streams'),
    stream.replace('127.0.0.1', 'user@127.0.0.1'), `${stream}#fragment`,
  ]) assert.equal(isAllowedResource(url, 41738), false, url);
});

test('external links open only approved product pages without embedded credentials or query data', () => {
  const { isAllowedExternalUrl } = require('../dist/security.js');
  assert.equal(isAllowedExternalUrl('https://noyce.dev/docs'), true);
  assert.equal(isAllowedExternalUrl('https://abc.supabase.co/auth/v1/authorize?provider=github&code_challenge=x'), true);
  assert.equal(isAllowedExternalUrl('https://abc.supabase.co/rest/v1/secrets?x=1'), false);
  assert.equal(isAllowedExternalUrl('https://evil.example/auth/v1/authorize?provider=github'), false);
  assert.equal(isAllowedExternalUrl('https://noyce.dev/pricing'), true);
  for (const value of ['https://evil.example/', 'http://noyce.dev/', 'https://user@noyce.dev/', 'https://noyce.dev/docs?token=secret', 'https://noyce.dev:444/']) {
    assert.equal(isAllowedExternalUrl(value), false);
  }
});

test('external links do not carry arbitrary fragments', () => {
  const { isAllowedExternalUrl } = require('../dist/security.js');
  assert.equal(isAllowedExternalUrl('https://noyce.dev/docs#privacy'), true);
  assert.equal(isAllowedExternalUrl('https://noyce.dev/docs#secret'), false);
});

test('desktop chrome uses themed native window controls on each platform', () => {
 const {windowChrome}=require('../dist/security.js');
 for (const platform of ['win32','linux']) {
  const dark=windowChrome(platform,true),light=windowChrome(platform,false);
  assert.equal(dark.titleBarStyle,'hidden');assert.equal(dark.titleBarOverlay.height,52,'window buttons are as tall as the top bar');
  assert.equal(dark.titleBarOverlay.color,'#00000000');
  assert.equal(light.titleBarOverlay.color,'#00000000');
  assert.notEqual(dark.titleBarOverlay.symbolColor,light.titleBarOverlay.symbolColor);
 }
 assert.equal(windowChrome('darwin',true).titleBarStyle,'hiddenInset');
});

test('workspace activation accepts only the local conversation route',()=>{
 const {workspaceLaunchHash}=require('../dist/security.js');
 assert.equal(workspaceLaunchHash(['app','--noyce-open-hash','#sessions?folder=C%3A%5Cproject']),'#sessions?folder=C%3A%5Cproject');
 for(const value of ['javascript:alert(1)','#auth','#sessions?token=secret','https://example.com'])assert.equal(workspaceLaunchHash(['app','--noyce-open-hash',value]),null);
});

test('second-instance activation uses original arguments rather than Chromium reordered switches',()=>{
 const {activationArguments,workspaceLaunchHash}=require('../dist/security.js');
 const original=['app','--noyce-open-hash','#sessions?folder=x'];
 const reordered=['app','--noyce-open-hash','--allow-file-access-from-files','#sessions?folder=x'];
 assert.equal(workspaceLaunchHash(activationArguments(reordered,{argv:original})),'#sessions?folder=x');
 assert.deepEqual(activationArguments(original,{argv:[42]}),original);
});

test('links clicked in a chat open in the system browser, and nothing but web addresses does', () => {
  const { isOpenableLink } = require('../dist/security.js');
  assert.equal(isOpenableLink('https://github.com/NoyceDev/noyce/releases/tag/v1.3.4'), true);
  assert.equal(isOpenableLink('http://localhost:3000/'), true);
  for (const bad of ['file:///C:/Windows/System32/cmd.exe', 'javascript:alert(1)', 'data:text/html,<script>1</script>', 'vscode://file/x', 'ms-msdt:/id', 'https://user:pass@example.com/', 'https:///', '', 'not a url', 'https://example.com/' + 'a'.repeat(2100)]) {
    assert.equal(isOpenableLink(bad), false, bad);
  }
  assert.equal(isOpenableLink(undefined), false);
});

