// Jake as his items in the account tell him: the same conversation and the same state a computer
// answers (crates/daemon/src/jake, `chat::show` and `control::state`), put together from the rows
// it wrote. What takes a rule or his words comes ready in the items (jake/phone.rs), so it is
// decided once, in Rust. Here it is only arranged.
import type { JakeDraft, JakeListItem, JakeMessage, JakeReminder, JakeState, JakeStep, JakeTask, JakeThread } from './jake';

/** What he is made of, by the plain name of each item. */
export type JakeItems = ReadonlyMap<string, unknown>;
/** Something for him that waits in the account: words, or an answer to something of his. */
export type JakeWaits = { id: string; at: string; error?: string } & ({ kind: 'say'; text: string; /** The message it answers. */ reply_to?: string; /** The time zone it was written in. */ zone?: string } | { kind: 'do'; request: Record<string, unknown> & { op: string } });

type Row = Record<string, unknown>;
const DAY = 86_400_000;
/** Shown at first; more comes when the person goes back. */
const THREAD_DAYS = 14;
/** How long a task that ended is still listed. */
const LISTED = 7 * DAY;
const OVER = ['published', 'discarded', 'cancelled', 'failed'];

const text = (it: unknown) => (typeof it === 'string' ? it : null);
/** A time as the database of a computer writes it, as every browser reads it. */
export const iso = (it: unknown) => String(it ?? '').replace(' ', 'T').replace(/(\.\d{3})\d+/, '$1');
const time = (it: unknown) => Date.parse(iso(it));
const json = (it: unknown) => { try { return typeof it === 'string' ? JSON.parse(it) : it; } catch { return null; } };

function rows(items: JakeItems, table: string): Row[] {
  const all: Row[] = [];
  for (const [name, value] of items) if (name.startsWith(`row/${table}/`) && value && typeof value === 'object') all.push(value as Row);
  return all;
}

/** Every message, oldest first, with what waits for him at the end. */
function messagesOf(items: JakeItems, waiting: JakeWaits[]): JakeMessage[] {
  const plain = { about: null, task_id: null, error: null, reply_to: null, starred: false };
  const all = new Map<string, JakeMessage>();
  for (const it of rows(items, 'jake_message')) {
    const id = String(it.id);
    // `about` is `said` for what he said on a computer that does not have him any more.
    const his = it.about === 'said';
    if (it.shown === false || (his && items.has(`said/${id}`))) continue;
    all.set(id, { ...plain, reactions: [], id, mine: !it.about, text: String(it.text ?? ''), at: iso(it.created_at), about: his ? null : text(it.about), error: text(it.error) });
  }
  for (const [name, value] of items) {
    if (!name.startsWith('said/')) continue;
    const it = value as { text: string; at: string };
    // What he answers when there is nothing to say (QUIET in crates/core/src/jake/chat.rs).
    if (it.text.trim() === '[quiet]') continue;
    all.set(name.slice(5), { ...plain, reactions: [], id: name.slice(5), mine: false, text: it.text, at: iso(it.at) });
  }
  const events = new Map(rows(items, 'jake_event').map((it) => [String(it.id), it]));
  for (const it of rows(items, 'jake_brief_item')) {
    // Several he learned at once are one message: the others carry none.
    if (it.said === null) continue;
    const said = it.said as Partial<JakeMessage> | undefined;
    const id = `news-${it.id}`;
    // Written by a computer that does not say it in his words yet.
    const title = String(events.get(String(it.event_id))?.title ?? '');
    if (said || title) all.set(id, { ...plain, text: title, about: text(it.kind), task_id: text(it.task_id), ...said, id, mine: false, at: iso(said?.at ?? it.created_at), reactions: [], starred: false });
  }
  for (const it of waiting) {
    if (it.kind === 'say' && !all.has(it.id)) all.set(it.id, { ...plain, reactions: [], id: it.id, mine: true, text: it.text, at: it.at, error: it.error ?? null, waits: !it.error });
  }
  for (const it of rows(items, 'jake_reply')) {
    const on = all.get(String(it.message_id));
    if (on) on.reply_to = { id: String(it.to_id), mine: Boolean(it.to_mine), text: String(it.quote) };
  }
  for (const it of waiting) {
    const [on, to] = it.kind === 'say' ? [all.get(it.id), all.get(it.reply_to ?? '')] : [];
    if (on && to && !on.reply_to) on.reply_to = { id: to.id, mine: to.mine, text: to.text.slice(0, 160) };
  }
  for (const it of rows(items, 'jake_reaction')) all.get(String(it.message_id))?.reactions.push({ mine: Boolean(it.mine), emoji: String(it.emoji) });
  for (const it of rows(items, 'jake_star')) { const on = all.get(String(it.message_id)); if (on) on.starred = true; }
  for (const it of waiting) {
    if (it.kind !== 'do' || it.error) continue;
    const on = all.get(String(it.request.id));
    if (on && it.request.op === 'star') on.starred = it.request.on === true;
    if (on && it.request.op === 'react') on.reactions = [...(it.request.emoji ? [{ mine: true, emoji: String(it.request.emoji) }] : []), ...on.reactions.filter((r) => !r.mine)];
  }
  for (const it of all.values()) it.reactions.sort((a, b) => Number(b.mine) - Number(a.mine));
  return [...all.values()].sort((a, b) => Date.parse(a.at) - Date.parse(b.at) || a.id.localeCompare(b.id));
}

/** The conversation from `since` on, at least the last two weeks. */
export function threadOf(items: JakeItems, waiting: JakeWaits[], since?: string, now = Date.now()): JakeThread {
  const all = messagesOf(items, waiting);
  const from = Math.min(now - THREAD_DAYS * DAY, Date.parse(since ?? '') || Infinity);
  const messages = all.filter((it) => Date.parse(it.at) >= from || it.waits);
  return { messages, typing: false, doing: null, earlier: messages.length < all.length };
}

/** What waits, in the conversation a computer answered: it may not have taken it yet. */
export function withWaiting(thread: JakeThread, waiting: JakeWaits[]): JakeThread {
  const there = new Set(thread.messages.map((it) => it.id));
  const more = messagesOf(new Map(), waiting).filter((it) => !there.has(it.id));
  return more.length ? { ...thread, messages: [...thread.messages, ...more].sort((a, b) => Date.parse(a.at) - Date.parse(b.at)) } : thread;
}

/** Messages with these words, newest first, or only the important ones. */
export function searchIn(items: JakeItems, waiting: JakeWaits[], words: string, starred: boolean): JakeMessage[] {
  const wanted = words.trim().toLowerCase();
  return messagesOf(items, waiting).filter((it) => (it.starred || !starred) && it.text.toLowerCase().includes(wanted)).reverse().slice(0, 100);
}

function tasksOf(items: JakeItems, asked: Map<string, string>, now: number): JakeTask[] {
  const steps = rows(items, 'jake_step').sort((a, b) => Number(a.seq) - Number(b.seq));
  const drafts = rows(items, 'jake_outbox').sort((a, b) => Number(a.seq) - Number(b.seq));
  return rows(items, 'jake_task')
    .filter((it) => !OVER.includes(String(it.status)) || now - time(it.updated_at) <= LISTED)
    .sort((a, b) => time(b.created_at) - time(a.created_at))
    .map((it) => ({
      task: { ...it, wait: json(it.wait_json), updated_at: iso(it.updated_at) } as unknown as JakeTask['task'],
      ...(Array.isArray(it.rows) && { rows: it.rows as JakeStep[] }),
      steps: steps.filter((step) => step.task_id === it.id) as unknown as JakeTask['steps'],
      outbox: drafts.filter((draft) => draft.task_id === it.id).map((draft) => ({ ...draft, body: draft.body_redacted }) as unknown as JakeDraft),
      ...(asked.has(String(it.id)) && { asked: true }),
    }));
}

/** What his screen shows behind his name. What he is doing now is only a computer's to say. */
export function stateOf(items: JakeItems, waiting: JakeWaits[], now = Date.now()): JakeState {
  const said = waiting.flatMap((it) => (it.kind === 'do' && !it.error ? [it.request] : []));
  const ticked = new Map(said.filter((it) => it.op === 'tick').map((it) => [Number(it.id), it.done]));
  const cancelled = new Set(said.filter((it) => it.op === 'unremind').map((it) => Number(it.id)));
  const tasks = tasksOf(items, new Map(said.filter((it) => it.task).map((it) => [String(it.task), it.op])), now);
  const lists = rows(items, 'jake_list_item').map((it): JakeListItem => ({ id: Number(it.id), list: String(it.list), text: String(it.text), done_at: it.done_at ? iso(it.done_at) : null }))
    .filter((it) => !ticked.has(it.id) || ticked.get(it.id) !== undefined)
    .map((it) => (ticked.has(it.id) ? { ...it, done_at: ticked.get(it.id) ? new Date(now).toISOString() : null } : it))
    .sort((a, b) => a.list.localeCompare(b.list) || Number(Boolean(a.done_at)) - Number(Boolean(b.done_at)) || (Date.parse(b.done_at ?? '') || 0) - (Date.parse(a.done_at ?? '') || 0) || a.id - b.id);
  const reminders = rows(items, 'jake_reminder').filter((it) => !cancelled.has(Number(it.id)))
    .map((it): JakeReminder => ({ id: Number(it.id), text: String(it.text), repeat: String(it.repeat), act: Boolean(it.act), due_at: iso(it.due_at) }))
    .sort((a, b) => Date.parse(a.due_at) - Date.parse(b.due_at) || a.id - b.id);
  const events = new Map(rows(items, 'jake_event').map((it) => [String(it.id), it]));
  const needed = tasks.some((it) => !it.asked && (it.task.status === 'drafted' || it.task.wait?.reason === 'approval'));
  return {
    mood: needed ? 'waiting' : 'watching', line: needed ? 'needs you' : '', chats: [], tasks, lists, reminders,
    // He is in the account, so the person has met him.
    settings: { enabled: false, paused: false, ...(items.get('settings') as object | undefined), met: true },
    brief: rows(items, 'jake_brief_item').filter((it) => !it.dismissed_at)
      .map((it) => ({ id: Number(it.id), kind: String(it.kind), task_id: text(it.task_id), event: { url: text(events.get(String(it.event_id))?.url) } })),
    usage_today: null,
  };
}
