import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  EMPTY_SLACK_SETTINGS,
  filterSlackChannels,
  formatSlackStatusLabel,
  manifestFromSlackUrl,
  slackManifestUrl,
  validateSlackAppToken,
  validateSlackBotToken,
  validateSlackCredentialInput,
} from '../app-ui/ui/slack-helpers.ts';

test('filterSlackChannels matches by name, leading hash, and channel ID', () => {
  const channels = [
    { id: 'C100', name: 'eng-alerts', is_private: true, is_member: true },
    { id: 'C200', name: 'general', is_private: false, is_member: true },
    { id: 'C300', name: 'deploys', is_private: false, is_member: false },
  ];
  assert.equal(filterSlackChannels(channels, '').length, 3);
  assert.deepEqual(
    filterSlackChannels(channels, '#alert').map((c) => c.id),
    ['C100'],
  );
  assert.deepEqual(
    filterSlackChannels(channels, 'c300').map((c) => c.name),
    ['deploys'],
  );
});

test('validateSlackCredentialInput validates bot tokens and webhook URLs', () => {
  assert.ok(validateSlackCredentialInput('bot_token', '', false));
  assert.equal(validateSlackCredentialInput('bot_token', '', true), null);
  assert.ok(validateSlackCredentialInput('bot_token', 'xoxp-wrong-prefix', false));
  assert.equal(validateSlackCredentialInput('bot_token', 'xoxb-1234-valid', false), null);

  assert.ok(validateSlackCredentialInput('webhook', 'https://example.com/hook', false));
  assert.equal(
    validateSlackCredentialInput('webhook', 'https://hooks.slack.com/services/T0/B0/XX', false),
    null,
  );
});

test('formatSlackStatusLabel reflects connection state and mode', () => {
  assert.equal(formatSlackStatusLabel(EMPTY_SLACK_SETTINGS), 'Not connected');
  assert.equal(
    formatSlackStatusLabel({
      ...EMPTY_SLACK_SETTINGS,
      has_secret: true,
      mode: 'bot_token',
      workspace_name: 'Acme Eng',
    }),
    'Connected to Acme Eng',
  );
  assert.equal(
    formatSlackStatusLabel({
      ...EMPTY_SLACK_SETTINGS,
      has_secret: true,
      mode: 'webhook',
    }),
    'Connected via incoming webhook',
  );
});

test('slackManifestUrl opens Slack new-app with the manifest, and it round-trips', () => {
  const manifest = {
    display_information: { name: 'Noyce', description: 'Ask your agents & more: 100% "local" #1?' },
    oauth_config: { scopes: { bot: ['app_mentions:read', 'chat:write'] } },
    settings: { event_subscriptions: { bot_events: ['app_mention', 'message.im'] }, socket_mode_enabled: true },
  };
  const url = slackManifestUrl(manifest);
  assert.ok(url.startsWith('https://api.slack.com/apps?new_app=1&manifest_json='));
  const encoded = url.slice('https://api.slack.com/apps?new_app=1&manifest_json='.length);
  assert.doesNotMatch(encoded, /[&#"{} ]/, 'every reserved character is escaped');
  assert.deepEqual(manifestFromSlackUrl(url), manifest);
  assert.equal(new URL(url).searchParams.get('new_app'), '1');
  assert.equal(manifestFromSlackUrl('https://api.slack.com/apps?new_app=1'), null);
});

test('Slack token checks say which token goes where', () => {
  assert.equal(validateSlackBotToken(' xoxb-1-2-abc '), null);
  assert.match(validateSlackBotToken(''), /xoxb-/);
  assert.match(validateSlackBotToken('xapp-1-A-1-abc'), /step 3/);
  assert.match(validateSlackBotToken('xoxp-123'), /user token/);
  assert.match(validateSlackBotToken('hello'), /OAuth & Permissions/);
  assert.equal(validateSlackAppToken('xapp-1-A-1-abc'), null);
  assert.match(validateSlackAppToken(''), /xapp-/);
  assert.match(validateSlackAppToken('xoxb-1-2'), /step 2/);
  assert.match(validateSlackAppToken('nope'), /connections:write/);
});
