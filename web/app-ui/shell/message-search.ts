// Pure helpers for full-text message search: snippet highlight parsing,
// grouping hits by chat, date-range chip bounds, and actionable error copy.
import type { MessageSearchHit } from '../data/source';

export type DatePreset = 'all' | '24h' | '7d' | '30d';

export interface SnippetPart {
  text: string;
  mark: boolean;
}

export interface ChatHitGroup {
  chatId: string;
  title: string;
  project: string;
  agent: string;
  hits: MessageSearchHit[];
}

function decodeHtmlEntities(raw: string): string {
  return raw
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&amp;/g, '&');
}

/** Splits an FTS5 `<mark>...</mark>` snippet into safe text and highlight segments. */
export function parseSnippetParts(snippet: string): SnippetPart[] {
  if (!snippet) return [];
  const parts: SnippetPart[] = [];
  const regex = /<mark>([\s\S]*?)<\/mark>/g;
  let last = 0;
  let match: RegExpExecArray | null;
  while ((match = regex.exec(snippet)) !== null) {
    if (match.index > last) {
      parts.push({ text: decodeHtmlEntities(snippet.slice(last, match.index)), mark: false });
    }
    if (match[1]) {
      parts.push({ text: decodeHtmlEntities(match[1]), mark: true });
    }
    last = match.index + match[0].length;
  }
  if (last < snippet.length) {
    parts.push({ text: decodeHtmlEntities(snippet.slice(last)), mark: false });
  }
  return parts;
}

/** Groups flat message hits by chat while preserving server recency order. */
export function groupHitsByChat(hits: MessageSearchHit[]): ChatHitGroup[] {
  const byChat = new Map<string, ChatHitGroup>();
  const groups: ChatHitGroup[] = [];
  for (const hit of hits) {
    let group = byChat.get(hit.chat_id);
    if (!group) {
      group = {
        chatId: hit.chat_id,
        title: hit.title || 'Untitled chat',
        project: hit.project || 'No project',
        agent: hit.agent,
        hits: [],
      };
      byChat.set(hit.chat_id, group);
      groups.push(group);
    }
    group.hits.push(hit);
  }
  return groups;
}

/** Converts a date-range chip preset into an ISO lower bound for the search API. */
export function dateRangeToBounds(preset: DatePreset, now = new Date()): { from?: string } {
  if (preset === 'all') return {};
  const ms =
    preset === '24h' ? 24 * 60 * 60 * 1000
    : preset === '7d' ? 7 * 24 * 60 * 60 * 1000
    : 30 * 24 * 60 * 60 * 1000;
  return { from: new Date(now.getTime() - ms).toISOString() };
}

/** Turns a search failure into a plain-English message with a recovery step. */
export function formatSearchError(err: unknown): string {
  const detail = err instanceof Error ? err.message.trim() : '';
  if (detail && /Enter at least|too long|Unknown agent|Invalid date|start date/i.test(detail)) {
    return detail;
  }
  if (detail) {
    return `Could not search messages: ${detail}. Check that Gnomcode is running, then try again.`;
  }
  return 'Could not search messages because the local daemon did not respond. Check that Gnomcode is running, then try again.';
}

/** One plain-text snippet per chat for the sidebar filter (no highlight tags). */
export function sidebarChatHits(hits: { chat_id: string; snippet: string }[]): { id: string; snippet: string }[] {
  const seen = new Set<string>();
  const out: { id: string; snippet: string }[] = [];
  for (const h of hits) {
    if (seen.has(h.chat_id)) continue;
    seen.add(h.chat_id);
    out.push({ id: h.chat_id, snippet: parseSnippetParts(h.snippet).map((p) => p.text).join('') });
  }
  return out;
}
