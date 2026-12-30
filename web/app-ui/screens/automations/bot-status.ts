// What a bot is doing, in plain words. Every state the desktop sends (`bot_inbound.rs`) is here.

export const BOT_NAMES = { slack: 'Slack', discord: 'Discord', github: 'GitHub', linear: 'Linear' } as const;

export type BotStatus = { state?: string; detail?: string; poll_seconds?: number; last_event_at?: string; last_check_at?: string; last_error?: string; recovery?: string; note?: string; catch_up_note?: string };

export function botStatusWords(bot: { kind: keyof typeof BOT_NAMES; intake?: boolean; poll_seconds?: number }, status: BotStatus | undefined): { text: string; tone: 'ok' | 'off' | 'error' | 'busy'; fix?: string } {
  if (!bot.intake) return { text: 'Off. Nobody can ask this bot right now.', tone: 'off' };
  if (!status?.state || status.state === 'off') return { text: 'Starting', tone: 'busy' };
  if (status.state === 'error') return { text: `Can't connect: ${status.last_error ?? 'unknown problem'}`, tone: 'error', fix: status.recovery };
  if (status.state === 'connecting') return { text: `Connecting to ${BOT_NAMES[bot.kind]}`, tone: 'busy' };
  if (status.state === 'connected') return { text: status.detail || 'Connected', tone: 'ok' };
  // Another computer runs this account's bots, or none does: this one answers nobody.
  if (status.state === 'standby') return { text: status.last_error || status.detail || 'Another computer runs this bot', tone: 'off', fix: status.recovery };
  return { text: `Checking ${BOT_NAMES[bot.kind]} every ${status.poll_seconds ?? bot.poll_seconds ?? 60} s`, tone: 'ok' };
}
