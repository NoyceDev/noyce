// What a chat's record says now, as the daemon's `chat_state` answers it, and the words for it.
import type { Source } from '../data/source';

type Origin = 'observed' | 'agent_declared' | 'user_pinned' | 'heuristic' | 'ai_summary';

export type ChatRequest = {
  id: string;
  kind: 'deferred' | 'added' | 'constraint';
  state: 'open' | 'possibly_done' | 'done' | 'withdrawn';
  text: string;
};
export type ChatTest = { command: string; state: 'passing' | 'failing' | 'unknown'; passed: number | null; failed: number | null; failing: string[]; changed_since: string[] };
export type ChatState = {
  topics: { id: string; label: string }[];
  current_topic: number;
  requests: ChatRequest[];
  tasks: { text: string; status: 'open' | 'in_progress' | 'done' | 'dropped' }[];
  tests: ChatTest[];
  failures: { command: string; error: string; resolved: boolean }[];
  decisions: { id: string; text: string; origin: Origin }[];
  files: { path: string; changes: number }[];
  recorded_since: string | null;
};
/** The project's code map; null when this computer cannot make one here. */
export type CodeMap = { state: 'none' | 'indexing' | 'ready' | 'too_large' | 'failed' | 'off'; files: number | null } | null;
export type DeliveredHandoff = { from: string | null; to: string; at: string; tasks: number; requests: number; files: number; approx_tokens: number; brief: string };

/** Sent when a chat's record changed here, so an open State section reads it again. */
export const STATE_CHANGED = 'noyce:chat-state-changed';

export async function setCodeMap(source: Source, chatId: string, on: boolean): Promise<void> {
  await source.command({ type: 'chat_state_mark', session_id: chatId, code_map: on }, 'chat_state_marked');
  window.dispatchEvent(new Event(STATE_CHANGED));
}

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

/** How the code map stands, and what its button does. */
export function mapWords(map: NonNullable<CodeMap>): { text: string; action: string; on: boolean } {
  const off = { action: 'Turn off for this project', on: false };
  if (map.state === 'ready') return { text: `Agents can look things up in ${count(map.files ?? 0, 'file')}.`, ...off };
  if (map.state === 'indexing') return { text: 'Being made now. Agents work without it until it is ready.', ...off };
  if (map.state === 'too_large') return { text: `This project has ${(map.files ?? 0).toLocaleString('en')} files, so Noyce asks first. The map can take several minutes and some disk space.`, action: 'Map it anyway', on: true };
  if (map.state === 'failed') return { text: 'It could not be made. Noyce tries again when the next chat starts here.', ...off };
  if (map.state === 'off') return { text: 'Off for this project.', action: 'Turn on', on: true };
  return { text: 'It is made when the next chat starts here.', ...off };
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
