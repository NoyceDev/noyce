const test = require('node:test'), assert = require('node:assert/strict'), fs = require('node:fs'), path = require('node:path');
const { SCENES, trayMood, trayPlayer } = require('../dist/tray-jake');

test('the tray icon says what the agents are doing, whether Jake is on or not', () => {
  assert.equal(trayMood(null, null), 'watching');
  assert.equal(trayMood({ ongoing_count: 0, worker_count: 0, awaiting_approval_count: 0 }, null), 'watching');
  assert.equal(trayMood({ ongoing_count: 2 }, null), 'working');
  assert.equal(trayMood({ ongoing_count: 0, worker_count: 1 }, null), 'working');
  assert.equal(trayMood({ ongoing_count: 2, awaiting_approval_count: 1 }, 'working'), 'waiting');
  assert.equal(trayMood({ ongoing_count: 1 }, 'waiting'), 'waiting');
  assert.equal(trayMood({ ongoing_count: '3' }, 'watching'), 'watching');
});

test('every picture that plays is there for each system', () => {
  for (const [mood, scene] of Object.entries(SCENES)) for (const [frame] of scene) for (const kind of ['', 'Template', 'Template@2x'])
    assert.ok(fs.existsSync(path.join(__dirname, '../../../scripts/jake-tray', `${mood}-${frame}${kind}.png`)), `${mood}-${frame}${kind}`);
});

test('he moves while agents work, is happy for a moment when they finish, then rests', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  const shown = [];
  let still = false;
  const play = trayPlayer((name) => shown.push(name), () => still);
  play('watching');
  assert.deepEqual(shown, ['watching-0']);
  play('working');
  for (let i = 0; i < 3; i += 1) { t.mock.timers.tick(220); play('working'); }
  assert.deepEqual(shown.slice(1), ['working-0', 'working-1', 'working-2', 'working-3']);
  play('watching');
  assert.equal(shown.at(-1), 'done-0');
  play('watching');
  for (let i = 0; i < 40; i += 1) t.mock.timers.tick(100);
  assert.equal(shown.at(-1), 'watching-0');
  // A daemon that stopped answering is no finished work.
  play('working');
  play('watching', false);
  assert.equal(shown.at(-1), 'watching-0');
  // Without motion there is one picture for each mood.
  still = true;
  play('working');
  const before = shown.length;
  for (let i = 0; i < 40; i += 1) t.mock.timers.tick(100);
  assert.equal(shown.length, before);
  assert.equal(shown.at(-1), 'working-0');
});
