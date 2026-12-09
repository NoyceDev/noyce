import test from 'node:test';
import assert from 'node:assert/strict';
import { applyOptimisticMedia, nextRepeat } from '../app-ui/shell/media-state.ts';

const sample = {
  supported: true,
  players: [{ id: 'Spotify.exe', name: 'Spotify' }],
  now: {
    player: 'Spotify.exe',
    player_name: 'Spotify',
    title: 'Song',
    artist: 'Band',
    album: 'LP',
    playing: true,
    position: 10,
    duration: 200,
    shuffle: false,
    repeat: 'off',
    art: null,
    can_seek: true,
    can_play_pause: true,
    can_previous: true,
    can_next: true,
  },
};

test('applyOptimisticMedia updates play_pause, shuffle, repeat, and seek immediately', () => {
  const paused = applyOptimisticMedia(sample, { action: 'play_pause' }, 2000, 0);
  assert.equal(paused.now.playing, false);
  assert.equal(paused.now.position, 12);

  const shuffled = applyOptimisticMedia(paused, { action: 'shuffle', on: true }, 2000, 2000);
  assert.equal(shuffled.now.shuffle, true);

  const repeated = applyOptimisticMedia(shuffled, { action: 'repeat', mode: nextRepeat('off') }, 2000, 2000);
  assert.equal(repeated.now.repeat, 'list');

  const sought = applyOptimisticMedia(repeated, { action: 'seek', position: 42 }, 2000, 2000);
  assert.equal(sought.now.position, 42);
});
