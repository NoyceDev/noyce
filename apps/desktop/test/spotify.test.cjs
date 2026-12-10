'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const { isAllowedSpotifyUri, isOpenableLink } = require('../dist/security.js');

test('isAllowedSpotifyUri allows only safe spotify URIs and leaves isOpenableLink unchanged', () => {
  assert.equal(isAllowedSpotifyUri('spotify:'), true);
  assert.equal(isAllowedSpotifyUri('spotify:track:4uLU6hMCjMI75M1A2tKUQC'), true);
  assert.equal(isAllowedSpotifyUri('spotify:playlist:37i9dQZF1DXcBWIGoYBM5M'), true);

  assert.equal(isAllowedSpotifyUri('spotify:user:123'), false);
  assert.equal(isAllowedSpotifyUri('spotify://open'), false);
  assert.equal(isAllowedSpotifyUri('https://open.spotify.com'), false);
  assert.equal(isAllowedSpotifyUri('javascript:alert(1)'), false);
  assert.equal(isAllowedSpotifyUri('spotify:track:4uLU6hMCjMI75M1A2tKUQC\n'), false);
  assert.equal(isAllowedSpotifyUri('spotify:track:'), false);
  assert.equal(isAllowedSpotifyUri('spotify:playlist:'), false);
  assert.equal(isAllowedSpotifyUri(123), false);

  assert.equal(isOpenableLink('spotify:'), false);
  assert.equal(isOpenableLink('https://accounts.spotify.com/authorize'), true);
});
