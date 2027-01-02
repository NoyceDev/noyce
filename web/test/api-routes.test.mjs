// The site's API handlers: every one that changes state refuses another site's browser first, and a
// desktop's repeated reset schedule costs no call to the account service.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { crossOrigin } from '../lib/same-origin.ts';
import { SAME_SCHEDULE_MS, forgetSchedules, rememberSchedule, scheduleStored } from '../lib/push-schedule.ts';

const app = fileURLToPath(new URL('../app/', import.meta.url));
const routes = readdirSync(app, { recursive: true }).map(String).filter((file) => /(^|[\\/])route\.tsx?$/.test(file));
const GUARD = 'const refused=crossOrigin(request);if(refused)return refused;';

test('every handler that changes state starts with the cross-origin check', () => {
  const changing = [];
  for (const file of routes) {
    const source = readFileSync(`${app}/${file}`, 'utf8');
    // Any way to export a handler: a function, a const, or a re-export.
    for (const [, method] of source.matchAll(/export\s+(?:async\s+)?(?:function|const|let|var)\s+(POST|PUT|PATCH|DELETE)\b/g)) {
      const start = new RegExp(`export async function ${method}\\(request:\\s?Request[^\\n]*\\)\\s?\\{\\r?\\n\\s*${GUARD.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`);
      assert.match(source, start, `${file} ${method}: the first line of the handler must be \`${GUARD}\` (lib/same-origin.ts)`);
      changing.push(`${file.replaceAll('\\', '/')} ${method}`);
    }
    assert.doesNotMatch(source, /export\s*\{[^}]*\b(POST|PUT|PATCH|DELETE)\b/, `${file}: export the handler as a function, so this test can read it`);
  }
  assert.deepEqual(changing.sort(), [
    'api/account/delete/route.ts POST',
    'api/oauth/[provider]/begin/route.ts POST',
    'api/oauth/[provider]/refresh/route.ts POST',
    'api/oauth/[provider]/revoke/route.ts POST',
    'api/oauth/[provider]/token/route.ts POST',
    'api/push/schedule/route.ts POST',
    'api/push/send/route.ts POST',
    'api/push/subscription/route.ts DELETE',
    'api/push/subscription/route.ts POST',
    'api/report/route.ts POST',
  ]);
});

const post = (headers) => new Request('https://noyce.dev/api/report', { method: 'POST', headers, body: '{}' });

test('a browser on another site is refused; this site, native callers and bearer tokens go on', async () => {
  const refused = crossOrigin(post({ origin: 'https://evil.example' }));
  assert.equal(refused.status, 403);
  assert.deepEqual(await refused.json(), { error: 'Cross-origin requests are not allowed.' });
  assert.equal(crossOrigin(post({ origin: 'http://noyce.dev' })).status, 403);
  assert.equal(crossOrigin(post({ origin: 'null' })).status, 403);
  assert.equal(crossOrigin(post({ origin: 'https://evil.example', authorization: 'Basic abc' })).status, 403);
  assert.equal(crossOrigin(post({ origin: 'https://noyce.dev' })), null);
  assert.equal(crossOrigin(post({})), null);
  assert.equal(crossOrigin(post({ origin: 'https://localhost', authorization: 'Bearer token' })), null);
  // A local server is told it is localhost whatever address the browser used: the Host header decides.
  const local = (headers) => new Request('http://localhost:3000/api/report', { method: 'POST', headers, body: '{}' });
  assert.equal(crossOrigin(local({ origin: 'http://127.0.0.1:3000', host: '127.0.0.1:3000' })), null);
  assert.equal(crossOrigin(local({ origin: 'http://localhost:3000', host: '127.0.0.1:3000' })), null);
  assert.equal(crossOrigin(local({ origin: 'http://evil.example', host: '127.0.0.1:3000' })).status, 403);
  assert.equal(crossOrigin(post({ origin: 'http://noyce.dev', host: 'noyce.dev' })).status, 403);
});

test('the same reset schedule from the same sign-in is stored once in five minutes', () => {
  forgetSchedules();
  const body = '{"schedules":[],"desktop_id":"0123456789abcdef0123456789abcdef"}';
  assert.equal(scheduleStored('Bearer one', body, 1000), false);
  rememberSchedule('Bearer one', body, 1000);
  assert.equal(scheduleStored('Bearer one', body, 6000), true);
  assert.equal(scheduleStored('Bearer one', body, 1000 + SAME_SCHEDULE_MS - 1), true);
  assert.equal(scheduleStored('Bearer one', body, 1000 + SAME_SCHEDULE_MS), false, 'stored again after five minutes');
  assert.equal(scheduleStored('Bearer two', body, 6000), false, 'another sign-in is checked by the account service');
  assert.equal(scheduleStored('Bearer one', body.replace('[]', '[{}]'), 6000), false, 'a changed schedule is stored');
});

test('a schedule that went back to an earlier one is stored again', () => {
  forgetSchedules();
  rememberSchedule('Bearer one', 'with a reset', 1000);
  rememberSchedule('Bearer one', 'without', 2000);
  assert.equal(scheduleStored('Bearer one', 'with a reset', 3000), false);
  assert.equal(scheduleStored('Bearer one', 'without', 3000), true);
});

test('the schedule handler looks for a repeat before it asks the account service, and remembers only what was stored', () => {
  const source = readFileSync(`${app}/api/push/schedule/route.ts`, 'utf8');
  const at = (text) => { const index = source.indexOf(text); assert.notEqual(index, -1, text); return index; };
  assert.ok(at('scheduleStored(') < at('pushAccount(request)'));
  assert.ok(at("rpc('replace_reset_schedules'") < at("if(error)return") && at('if(error)return') < at('rememberSchedule('));
});
