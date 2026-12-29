// What a chat's record says now, as the daemon's `chat_state` answers it, and the words for it.
import type { Message, Source } from '../data/source';

type Origin = 'observed' | 'agent_declared' | 'user_pinned' | 'heuristic' | 'ai_summary';

export type ChatRequest = {
  id: string;
  kind: 'deferred' | 'added' | 'constraint';
  state: 'open' | 'possibly_done' | 'done' | 'withdrawn';
  text: string;
};
export type ChatTest = { command: string; at: string; state: 'passing' | 'failing' | 'unknown'; passed: number | null; failed: number | null; failing: string[]; changed_since: string[] };
export type ChatState = {
  topics: { id: string; label: string }[];
  current_topic: number;
  requests: ChatRequest[];
  tasks: { text: string; status: 'open' | 'in_progress' | 'done' | 'dropped' }[];
  tests: ChatTest[];
  failures: { command: string; at: string; error: string; resolved: boolean }[];
  decisions: { id: string; text: string; origin: Origin }[];
  files: { path: string; changes: number }[];
  recorded_since: string | null;
};
export type DeliveredHandoff = { from: string | null; to: string; at: string; tasks: number; requests: number; files: number; approx_tokens: number; brief: string };

/** Older handoff receipts have only a delivery time. Attach one only when its prompt is identifiable. */
export function handoffMessageId(handoff: Pick<DeliveredHandoff, 'at'> | null, messages: readonly Pick<Message, 'id' | 'role' | 'at'>[] | null): string | null {
  if (!handoff || !messages) return null;
  const deliveredAt = Date.parse(handoff.at);
  const matches = messages.filter((message) => message.role === 'user' && !message.id.startsWith('local-')
    && Math.abs(Date.parse(message.at) - deliveredAt) <= 5000);
  return matches.length === 1 ? matches[0].id : null;
}

/** Sent when a chat's record changed here, so an open State section reads it again. */
export const STATE_CHANGED = 'noyce:chat-state-changed';

export async function markState(source: Source, chatId: string, change: { action: string; event_id?: string; id?: string; text?: string }): Promise<void> {
  await source.command({ type: 'chat_state_mark', session_id: chatId, ...change }, 'chat_state_marked');
  window.dispatchEvent(new Event(STATE_CHANGED));
}

export const count = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`;

/** Counts are read from the runner's own output, so they are said to be about right. */
export function testWords(test: ChatTest): string {
  const counts = [test.failed ? `${test.failed} failed` : '', test.passed ? `${test.passed} passed` : ''].filter(Boolean).join(', ');
  const result = counts ? `about ${counts}` : test.state === 'passing' ? 'passed' : test.state === 'failing' ? 'failed' : 'result not reported';
  const since = test.changed_since.length;
  return since ? `${result}; ${count(since, 'file')} changed since` : result;
}

export function originWords(origin: Origin): string {
  if (origin === 'user_pinned') return 'Marked by you';
  if (origin === 'agent_declared') return 'Recorded by the agent';
  return 'Found in the chat';
}

/** "Continued from Claude Code: 2 tasks, 1 request and 5 files carried over." */
export function handoffWords(handoff: DeliveredHandoff): string {
  const parts = [
    handoff.tasks ? count(handoff.tasks, 'task') : '',
    handoff.requests ? count(handoff.requests, 'request') : '',
    handoff.files ? count(handoff.files, 'changed file') : '',
  ].filter(Boolean);
  const carried = parts.length > 1 ? `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}` : parts[0];
  const from = handoff.from ? `Continued from ${handoff.from}` : `Handed to ${handoff.to}`;
  return carried ? `${from}: ${carried} carried over.` : `${from}.`;
}
