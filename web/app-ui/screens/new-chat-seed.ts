import type { Message } from '../data/source';

/** Prompt and timestamp passed from Home when launching a new chat, so Chat renders it immediately. */
export type InitialLaunch = {
  chatId: string;
  prompt: string;
  sentAt: number;
};

const NOT_FOUND_HOLD_MS = 5000;

/**
 * Seeds the initial pending user message and `sentAt` timestamp when opening a newly launched chat
 * whose transcript has not been flushed by the agent yet.
 */
export function seedInitialLaunch(
  chat: { id: string; hostedId?: string },
  initialLaunch: InitialLaunch | null | undefined,
): { pending: Message[]; sentAt: number | null } {
  if (!initialLaunch || !initialLaunch.prompt) return { pending: [], sentAt: null };
  if (chat.id !== initialLaunch.chatId && chat.hostedId !== initialLaunch.chatId) {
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
