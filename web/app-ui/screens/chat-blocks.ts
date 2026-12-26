// The messages of a chat as the transcript shows them.
import type { Message } from '../data/source';

export type Step = { id?: string; tool: string; text: string };
type ToolBlock = { kind: 'tools'; key: string; steps: Step[]; images: { id: string; count: number }[] };
export type Block =
  | { kind: 'message'; key: string; m: Message }
  | { kind: 'thought'; key: string; m: Message }
  | ToolBlock;

/**
 * Tool steps between two messages collapse into one quiet group (with any screenshots they
 * returned); what the agent said while thinking shows as its own quieter paragraph. A group keeps
 * its key while steps join it at either end, so an opened one stays open: `keys` remembers, for
 * one chat, which group each step was seen in.
 */
export function blocks(messages: Message[], keys = new Map<string, string>()): Block[] {
  const out: Block[] = [];
  for (const m of messages) {
    if (m.role === 'system' || (!m.text.trim() && m.role !== 'tool')) continue;
    if (m.role === 'tool') {
      let group = out[out.length - 1];
      if (group?.kind !== 'tools') { group = { kind: 'tools', key: '', steps: [], images: [] }; out.push(group); }
      if (m.tool === 'image') group.images.push({ id: m.id, count: Math.max(1, m.text.split('[Image]').length - 1) });
      else group.steps.push({ id: m.id, tool: m.tool || 'Tool', text: m.text.trim() });
    } else out.push({ kind: m.thought ? 'thought' : 'message', key: m.id, m });
  }
  const taken = new Set<string>();
  for (const group of out) {
    if (group.kind !== 'tools') continue;
    const ids = [...group.steps, ...group.images].map((it) => it.id as string);
    group.key = [...ids.flatMap((id) => keys.get(id) ?? []), ...ids.map((id) => `t-${id}`)].find((key) => !taken.has(key)) as string;
    taken.add(group.key);
    for (const id of ids) keys.set(id, group.key);
  }
  return out;
}
