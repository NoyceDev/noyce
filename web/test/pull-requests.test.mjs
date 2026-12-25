import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);

const { badges, draftFor, isWhose, matching, numberOf, problems, projectsOf, startText } = await import('../app-ui/data/pull-requests.ts');

const pr = (more = {}) => ({
  provider: 'github', repo: 'acme/app', number: 7, title: 'Fix the login page', url: 'https://github.com/acme/app/pull/7', draft: false, author: 'ada', mine: false, review_requested: false,
  created_at: '2026-12-01T10:00:00Z', updated_at: '2026-12-02T10:00:00Z', checks: 'passing', review: 'approved', conflicts: false, source_branch: 'fix/login', target_branch: 'main', fork: false,
  projects: [{ id: 'p1', name: 'app', folder: '/w/app' }], chat_id: null, ...more,
});
const host = (more = {}) => ({ id: 'default|github|github.com', provider: 'github', name: 'GitHub', host: 'github.com', profile: null, projects: 2, left_out: 0, reading: false, read_at: null, next_read_in: 0, error: null, unseen: [], asleep: [], more: [], ...more });
const page = (more = {}) => ({ reading: false, pull_requests: [], hosts: [], machines: [], elsewhere: [], without: [], ...more });

test('the filters keep what they name', () => {
  assert.ok(isWhose(pr({ mine: true }), 'mine') && !isWhose(pr(), 'mine'));
  assert.ok(isWhose(pr({ review_requested: true }), 'review') && !isWhose(pr(), 'review'));
  assert.ok(isWhose(pr({ chat_id: 'c' }), 'noyce') && isWhose(pr({ chat_hidden: true }), 'noyce') && !isWhose(pr(), 'noyce'));
  const all = [pr(), pr({ number: 8, title: 'Docs', checks: 'failing', review: 'changes_requested', conflicts: true, projects: [{ id: 'p2', name: 'site', folder: '/w/site' }] }), pr({ number: 9, draft: true })];
  const numbers = (filter) => matching(all, { project: '', state: '', query: '', ...filter }).map((it) => it.number);
  assert.deepEqual(numbers({}), [7, 8, 9]);
  assert.deepEqual(numbers({ state: 'ready' }), [7], 'a draft is not ready');
  assert.deepEqual(numbers({ state: 'failing' }), [8]);
  assert.deepEqual(numbers({ state: 'changes' }), [8]);
  assert.deepEqual(numbers({ state: 'conflicts' }), [8]);
  assert.deepEqual(numbers({ state: 'draft' }), [9]);
  assert.deepEqual(numbers({ project: 'p2' }), [8]);
  assert.deepEqual(numbers({ query: 'LOGIN ada #7' }), [7]);
  assert.deepEqual(numbers({ query: 'site' }), [8]);
  assert.deepEqual(projectsOf(all), [{ id: 'p1', name: 'app' }, { id: 'p2', name: 'site' }]);
});

test('what a host does not say is never shown as good news', () => {
  const words = (more) => badges(pr(more)).map(([, text]) => text);
  assert.deepEqual(words({ checks: 'unknown', review: 'none', conflicts: null }), ['Checks not read']);
  assert.deepEqual(words({ checks: 'none', review: 'none' }), []);
  assert.deepEqual(words({ draft: true, conflicts: true, checks: 'failing', review: 'waiting' }), ['Draft', 'Conflicts', 'Checks fail', 'Waits for review']);
});

test('the first message names the request and its branch and forbids merging', () => {
  const text = startText(pr());
  for (const part of ['pull request #7 of acme/app', 'https://github.com/acme/app/pull/7', 'fix/login', 'main', 'Do not merge it.']) assert.ok(text.includes(part), part);
  assert.match(startText(pr({ provider: 'gitlab' })), /merge request !7/);
  assert.match(startText(pr({ fork: true })), /comes from a fork/);
  assert.equal(numberOf(pr({ provider: 'bitbucket' })), '#7');
});

test('typed text survives, an earlier unsent start does not', () => {
  assert.equal(draftFor('B', '', ''), 'B');
  assert.equal(draftFor('B', 'my note', ''), 'B\n\nmy note');
  assert.equal(draftFor('B', 'A', 'A'), 'B');
  assert.equal(draftFor('B', 'A\n\nmy note', 'A'), 'B\n\nmy note');
});

test('each thing missing says what and where to fix it', () => {
  const list = problems(page({
    hosts: [
      host({ error: { code: 'sign_in', message: 'Sign in.' } }),
      host({ id: 'l', provider: 'gitlab', name: 'GitLab', read_at: '2026-12-02T10:00:00Z', error: { code: 'rate_limited', message: 'Slow down.' }, unseen: ['a/b'], more: [{ repo: 'c/d', total: 90 }], left_out: 3 }),
    ],
    machines: [{ name: 'vm', reading: false, error: 'No answer.' }, { name: 'ok', reading: true, error: null }],
    elsewhere: [{ host: 'git.acme.com', projects: ['one', 'two', 'three', 'four'] }],
    without: ['notes'],
  }));
  assert.deepEqual(list.map((it) => it.settings ?? null), ['GitHub', null, 'GitLab', null, null, null, 'GitLab', null]);
  assert.match(list[1].text, /What was read last is still shown/);
  assert.match(list[3].text, /c\/d has 90 open/);
  assert.match(list[6].text, /one, two, three and 1 more: Noyce does not know git\.acme\.com/);
  assert.equal(new Set(list.map((it) => it.key)).size, list.length);
  assert.deepEqual(problems(page({ hosts: [host()] })), []);
  assert.match(problems(page({ hosts: [host({ asleep: ['Ubuntu'] })] }))[0].text, /^Projects in Ubuntu are not read .* while it is stopped/);
});
