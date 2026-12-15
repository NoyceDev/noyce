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

/** Where "Create from manifest" starts: Slack's new-app page with the manifest filled in. */
export const SLACK_NEW_APP_URL = 'https://api.slack.com/apps?new_app=1&manifest_json=';

/** The link that opens Slack's "Create an app" with Noyce's manifest already filled in. */
export function slackManifestUrl(manifest: unknown): string {
  return SLACK_NEW_APP_URL + encodeURIComponent(JSON.stringify(manifest));
}

/** Reads the manifest back out of a link made by `slackManifestUrl`, or null. */
export function manifestFromSlackUrl(url: string): unknown {
  const raw = new URL(url).searchParams.get('manifest_json');
  if (raw === null) return null;
  try { return JSON.parse(raw); } catch { return null; }
}

/** Checks a pasted bot token (step 2) before saving. Returns what is wrong and how to fix it, or null. */
export function validateSlackBotToken(value: string): string | null {
  const token = value.trim();
  if (!token) return 'Paste the Bot User OAuth Token first. It starts with xoxb-.';
  if (token.startsWith('xoxb-')) return null;
  if (token.startsWith('xapp-')) return 'That is the app-level token (xapp-). It goes in step 3. Here, paste the Bot User OAuth Token from OAuth & Permissions. It starts with xoxb-.';
  if (token.startsWith('xoxp-')) return 'That is a user token (xoxp-). Noyce needs the bot token: open OAuth & Permissions and copy the Bot User OAuth Token, which starts with xoxb-.';
  return 'Slack bot tokens start with xoxb-. Open your Slack app, choose OAuth & Permissions, and copy the Bot User OAuth Token.';
}

/** Checks a pasted app-level token (step 3) before saving. Returns what is wrong and how to fix it, or null. */
export function validateSlackAppToken(value: string): string | null {
  const token = value.trim();
  if (!token) return 'Paste the app-level token first. It starts with xapp-.';
  if (token.startsWith('xapp-')) return null;
  if (token.startsWith('xoxb-')) return 'That is the bot token (xoxb-). It goes in step 2. Here, paste the app-level token from Basic Information, App-Level Tokens. It starts with xapp-.';
  return 'App-level tokens start with xapp-. Open your Slack app, choose Basic Information, then under App-Level Tokens choose Generate Token and Scopes with the connections:write scope.';
}
