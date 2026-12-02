import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  EMPTY_SLACK_SETTINGS,
  filterSlackChannels,
  formatSlackStatusLabel,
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
