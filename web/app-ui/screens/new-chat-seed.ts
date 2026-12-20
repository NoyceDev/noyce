import { chatMatches } from '../data/snapshot-chats';
import type { Message } from '../data/source';

/** Prompt and timestamp passed from Home when launching a new chat, so Chat renders it immediately. */
export type InitialLaunch = {
  chatId: string;
  prompt: string;
  sentAt: number;
};

export type SeedInitialLaunchOptions = {
  /** True when the chat already has saved messages. */
  hasMessages?: boolean;
  /** True when this launch has already been seeded once. */
  alreadySeeded?: boolean;
};

const NOT_FOUND_HOLD_MS = 5000;
const SEEDED_LAUNCH_LIMIT = 200;
const seededLaunches = new Set<string>();

function launchKey(launch: InitialLaunch): string {
  return `${launch.chatId}:${launch.sentAt}`;
}

export function isInitialLaunchSeeded(launch: InitialLaunch | null | undefined): boolean {
  return Boolean(launch && seededLaunches.has(launchKey(launch)));
}

export function markInitialLaunchSeeded(launch: InitialLaunch | null | undefined): void {
  if (!launch) return;
  const key = launchKey(launch);
  if (seededLaunches.has(key)) return;
  seededLaunches.add(key);
  if (seededLaunches.size > SEEDED_LAUNCH_LIMIT) {
    const oldest = seededLaunches.values().next().value;
    if (oldest !== undefined) seededLaunches.delete(oldest);
  }
}

/**
 * Seeds the initial pending user message and `sentAt` timestamp when opening a newly launched chat
 * whose transcript has not been flushed by the agent yet.
 */
export function seedInitialLaunch(
  chat: { id: string; hostedId?: string; conversationId?: string; aliasIds?: string[] },
  initialLaunch: InitialLaunch | null | undefined,
  options?: SeedInitialLaunchOptions,
): { pending: Message[]; sentAt: number | null } {
  if (!initialLaunch || !initialLaunch.prompt) return { pending: [], sentAt: null };
  if (options?.hasMessages || options?.alreadySeeded) return { pending: [], sentAt: null };
  if (!chatMatches(chat, initialLaunch.chatId)) {
    return { pending: [], sentAt: null };
  }
  return {
    pending: [{
      id: `local-launch-${initialLaunch.sentAt}`,
      role: 'user',
      text: initialLaunch.prompt,
      tool: null,
      at: new Date(initialLaunch.sentAt).toISOString(),
    }],
    sentAt: initialLaunch.sentAt,
  };
}

/**
 * Keeps the loading skeleton up instead of flashing "This chat is not on this computer."
 * while the first `refresh()` after launching a new chat is still in flight.
 */
export function shouldHoldNotFound(
  routeChatId: string | null | undefined,
  initialLaunch: InitialLaunch | null | undefined,
  now = Date.now(),
): boolean {
  return Boolean(
    initialLaunch
    && routeChatId
    && initialLaunch.chatId === routeChatId
    && now - initialLaunch.sentAt < NOT_FOUND_HOLD_MS,
  );
}
