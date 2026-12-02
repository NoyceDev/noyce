// Pure helpers for Settings > Slack (unit-tested directly by node --test).

export type SlackMode = 'bot_token' | 'webhook';

export interface SlackChannelRef {
  id: string;
  name: string;
}

export interface SlackChannel extends SlackChannelRef {
  is_private: boolean;
  is_member: boolean;
}

export interface SlackEvents {
  agent_finished: boolean;
  agent_needs_input: boolean;
  agent_errored: boolean;
  pr_activity: boolean;
}

export interface SlackSettingsState {
  enabled: boolean;
  mode: SlackMode;
  workspace_name: string | null;
  bot_user: string | null;
  default_channel: SlackChannelRef | null;
  project_channels: Record<string, SlackChannelRef>;
  events: SlackEvents;
  has_secret: boolean;
}

export const DEFAULT_SLACK_EVENTS: SlackEvents = {
  agent_finished: true,
  agent_needs_input: true,
  agent_errored: true,
  pr_activity: true,
};

export const EMPTY_SLACK_SETTINGS: SlackSettingsState = {
  enabled: false,
  mode: 'bot_token',
  workspace_name: null,
  bot_user: null,
  default_channel: null,
  project_channels: {},
  events: DEFAULT_SLACK_EVENTS,
  has_secret: false,
};

/** Filters Slack channels by name or ID (case-insensitive, leading `#` ignored). */
export function filterSlackChannels(channels: SlackChannel[], query: string): SlackChannel[] {
  const q = query.trim().replace(/^#/, '').toLowerCase();
  if (!q) return channels;
  return channels.filter(
    (ch) => ch.name.toLowerCase().includes(q) || ch.id.toLowerCase().includes(q),
  );
}

/** Validates a Slack credential before sending to the daemon. Returns an error string or null. */
export function validateSlackCredentialInput(
  mode: SlackMode,
  secret: string,
  hasStored: boolean,
): string | null {
  const trimmed = secret.trim();
  if (!trimmed) {
    return hasStored
      ? null
      : mode === 'bot_token'
        ? 'Enter a Slack Bot User OAuth Token (xoxb-...) from your Slack app settings.'
        : 'Enter a Slack Incoming Webhook URL starting with https://hooks.slack.com/services/.';
  }
  if (mode === 'bot_token' && !trimmed.startsWith('xoxb-')) {
    return 'Slack bot tokens start with xoxb-. Open your Slack app -> OAuth & Permissions -> Bot User OAuth Token.';
  }
  if (mode === 'webhook' && !trimmed.startsWith('https://hooks.slack.com/services/')) {
    return 'Incoming webhook URLs start with https://hooks.slack.com/services/. Copy the full URL from Incoming Webhooks.';
  }
  return null;
}

/** Formats a concise connection status label for the Slack settings header. */
export function formatSlackStatusLabel(settings: SlackSettingsState): string {
  if (!settings.has_secret) return 'Not connected';
  if (settings.mode === 'webhook') return 'Connected via incoming webhook';
  if (settings.workspace_name) return `Connected to ${settings.workspace_name}`;
  return 'Connected via bot token';
}
