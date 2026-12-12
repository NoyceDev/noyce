import test from 'node:test';
import assert from 'node:assert/strict';
import {
  chooseMediaSource,
  formatDurationMs,
  isValidSpotifyClientId,
  spotifyArtProxyPath,
} from '../app-ui/ui/spotify.ts';
import { ensurePanes } from '../app-ui/ui/workspace-layout.ts';
import { buildPaletteItems } from '../app-ui/shell/quick-open.ts';

test('isValidSpotifyClientId validates 16-64 alphanumeric IDs', () => {
  assert.equal(isValidSpotifyClientId('0123456789abcdef0123456789abcdef'), true);
  assert.equal(isValidSpotifyClientId('short'), false);
  assert.equal(isValidSpotifyClientId('0123456789abcdef 0123456789abcdef'), false);
});

test('spotifyArtProxyPath allows only official Spotify CDN hosts', () => {
  assert.equal(
    spotifyArtProxyPath('https://i.scdn.co/image/ab67616d0000b273'),
    'spotify/art?url=https%3A%2F%2Fi.scdn.co%2Fimage%2Fab67616d0000b273',
  );
  assert.equal(spotifyArtProxyPath('https://image-cdn-ak.spotifycdn.com/image/1'), 'spotify/art?url=https%3A%2F%2Fimage-cdn-ak.spotifycdn.com%2Fimage%2F1');
  assert.equal(spotifyArtProxyPath('http://i.scdn.co/image/1'), null);
  assert.equal(spotifyArtProxyPath('https://evil.example.com/1'), null);
});

test('chooseMediaSource prefers active Spotify, falls back to OS media when disconnected or idle', () => {
  const osActive = {
    supported: true,
    players: [{ id: 'vlc', name: 'VLC' }],
    now: {
      player: 'vlc',
      player_name: 'VLC',
      title: 'Local Track',
      artist: 'Artist',
      album: '',
      playing: true,
      position: 0,
      duration: 120,
      shuffle: null,
      repeat: null,
      art: null,
      can_seek: true,
      can_play_pause: true,
      can_previous: true,
      can_next: true,
    },
  };
  const spotifyActive = {
    is_playing: true,
    progress_ms: 1000,
    shuffle_state: false,
    repeat_state: 'off',
    track: {
      id: 't1',
      uri: 'spotify:track:t1',
      name: 'Spotify Song',
      artist: 'Artist',
      duration_ms: 180000,
    },
    device: null,
  };

  assert.equal(chooseMediaSource({ spotifyConnected: false, spotifyPlayback: null, osStatus: null }), 'none');
  assert.equal(chooseMediaSource({ spotifyConnected: false, spotifyPlayback: null, osStatus: osActive }), 'os');
  assert.equal(chooseMediaSource({ spotifyConnected: true, spotifyPlayback: null, osStatus: osActive }), 'os');
  assert.equal(chooseMediaSource({ spotifyConnected: true, spotifyPlayback: spotifyActive, osStatus: osActive }), 'spotify');
  assert.equal(chooseMediaSource({ spotifyConnected: true, spotifyPlayback: spotifyActive, osStatus: osActive, preferOs: true }), 'os');
  assert.equal(chooseMediaSource({ spotifyConnected: true, spotifyPlayback: null, osStatus: null }), 'spotify');
});

test('formatDurationMs formats mm:ss and workspace-layout accepts spotify pane', () => {
  assert.equal(formatDurationMs(125000), '2:05');
  assert.equal(formatDurationMs(null), '0:00');
  const layout = ensurePanes(
    {
      version: 4,
      tree: { axis: 'row', first: 'chat', second: 'overview', ratio: 0.7 },
      grid: { rowWeights: [1], rowColWeights: [[1]], cells: [{ row: 0, col: 0, rowSpan: 1, colSpan: 1, tabs: ['chat'] }] },
    },
    ['chat', 'spotify'],
  );
  assert.ok(layout.grid.cells.some((c) => c.tabs.includes('spotify')));
});

test('buildPaletteItems surfaces Spotify commands in commands mode', () => {
  const items = buildPaletteItems({
    query: 'Spotify',
    mode: 'commands',
    commands: [
      { id: 'spotify-play-pause', title: 'Spotify: Play / Pause', detail: 'Spotify', activate: () => {} },
      { id: 'spotify-open-pane', title: 'Spotify: Open library and player', detail: 'Spotify', activate: () => {} },
    ],
  });
  assert.equal(items.length, 2);
  assert.equal(items[0].title, 'Spotify: Play / Pause');
});

test('playOnThisComputer starts the Spotify app only when no device here can play', async () => {
  const { playOnThisComputer } = await import('../app-ui/ui/spotify.ts');
  const calls = [];
  const opened = [];
  const replies = [{ type: 'spotify', needs_launch: true }, { type: 'spotify', ok: true }];
  const source = { command: async (req) => { calls.push(req); return replies.shift(); } };
  globalThis.window = { noyceDesktop: { openSpotify: async (uri) => { opened.push(uri); return true; } } };
  try {
    assert.equal(await playOnThisComputer(source, { uri: 'spotify:track:abc' }), null);
    assert.deepEqual(opened, ['spotify:']);
    assert.equal(calls.length, 2);
    assert.equal(calls[0].action, 'play_here');
    assert.equal(calls[0].uri, 'spotify:track:abc');
    assert.equal(calls[1].wait_ms, 20000);

    replies.push({ type: 'spotify', ok: true });
    opened.length = 0;
    assert.equal(await playOnThisComputer(source), null);
    assert.deepEqual(opened, [], 'Spotify already running here: no launch');

    replies.push({ type: 'spotify', needs_launch: true }, { type: 'spotify', needs_launch: true });
    assert.match(await playOnThisComputer(source), /did not start/);
  } finally {
    delete globalThis.window;
  }
});

test('the demo Spotify plays, pauses, skips and queues like the desktop answers', async () => {
  const { DemoSpotify } = await import('../app-ui/data/demoSpotify.ts');
  const s = new DemoSpotify();
  assert.equal(s.command({ action: 'status' }).playback, null, 'nothing plays until asked');
  s.command({ action: 'play_here' });
  const first = s.command({ action: 'status' }).playback;
  assert.equal(first.is_playing, true);
  assert.equal(first.device.id, 'demo-desktop');
  s.command({ action: 'pause' });
  assert.equal(s.command({ action: 'status' }).playback.is_playing, false);
  s.command({ action: 'queue_add', uri: 'spotify:track:demo8' });
  s.command({ action: 'next' });
  assert.equal(s.command({ action: 'status' }).playback.track.uri, 'spotify:track:demo8');
  const list = s.command({ action: 'playlists' }).playlists;
  assert.ok(list.length > 0 && !('tracks' in list[0]));
  s.command({ action: 'play', context_uri: list[1].uri });
  assert.equal(s.command({ action: 'status' }).playback.track.uri, 'spotify:track:demo2');
  assert.ok(s.command({ action: 'search', query: 'harbor' }).results.tracks.length >= 1);
  assert.match(first.track.art_url, /^data:image\/svg\+xml,/);
});

test('SpotifyPane adapts across docked pane widths without horizontal scrolling', async () => {
  const { readFileSync } = await import('node:fs');
  const css = readFileSync(new URL('../app-ui/app.css', import.meta.url), 'utf8');
  const pane = readFileSync(new URL('../app-ui/screens/SpotifyPane.tsx', import.meta.url), 'utf8');
  assert.match(css, /\.sp-pane \.sp-body\s*\{[^}]*overflow-x:\s*hidden/);
  assert.match(css, /@container \(max-width:\s*400px\)\s*\{[\s\S]*\.sp-now:not\(\.is-compact\)\s*>\s*:not\(\.sp-art\):not\(\.sp-meta\)\s*\{\s*grid-column:\s*1\s*\/\s*-1;/);
  assert.match(css, /@container \(max-width:\s*260px\)\s*\{[\s\S]*\.sp-now:not\(\.is-compact\) \.media-btn/);
  assert.match(css, /\.sp-device\s*>\s*\.sub,\s*\.sp-device \.control-select\s*\{[^}]*min-width:\s*0/);
  assert.match(pane, /<span className="ellipsis">\{openList\.name\}<\/span>/);
});
