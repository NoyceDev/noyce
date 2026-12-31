// What Jake's screen shows and asks for. He is one thread and what is behind his name; both come
// from the desktop (`{"type":"jake"}`), which decides everything. Here it is only arranged.
import { useCallback, useEffect, useRef, useState } from 'react';
import { announceChange, useDataChanged } from './changes';
import { useKept } from './kept';
import type { Reply, Source } from './source';
import { useToldByJake } from './told-by-jake';
import { withAttachments } from '../ui/attachment-upload';
import type { WidgetJake } from '../../lib/widget-bridge';

export type JakeMood = 'watching' | 'working' | 'waiting' | 'done';

export type JakeMessage = {
  id: string; mine: boolean; text: string; at: string;
  about: string | null; task_id: string | null; /** The chat it is about, when it is about no task. */ chat_id?: string | null; /** The computer that chat is on, when it is not his. */ chat_on?: string | null; error: string | null;
  reply_to: JakeQuote | null; reactions: { mine: boolean; emoji: string }[]; starred: boolean;
  /** He speaks of several things at once, so no one link is meant. */
  several?: boolean;
  /** Files on their way: only in a message this window is sending. */
  files?: File[];
  /** It is in the account and no computer has it yet. */
  waits?: boolean;
};
export type JakeQuote = { id: string; mine: boolean; text: string };
/** The chat his files belong to. */
export const JAKE_CHAT = 'jake';
export type JakeDraft = {
  id: string; kind: string; target: string; body: string; external_ref: string | null; error: string | null;
  state: 'draft' | 'approved' | 'publishing' | 'published' | 'failed' | 'discarded';
};
/** A step of a task for several agents. `machine` is one of his other computers. */
export type JakeStep = {
  place: number; what: string; agent: string | null; who: string; on: string; machine: string | null; step: string | null; chat: string | null; round: number;
  how: 'next' | 'waits' | 'sending' | 'working' | 'back' | 'done' | 'changes' | 'asks' | 'stopped';
};
export type JakeTask = {
  /** Its steps, when the person asked for several. */
  rows?: JakeStep[];
  task: { id: string; source: string; ticket_key: string; title: string; status: string; url: string | null; wait: { reason: string } | null; updated_at: string; /** The ticket's own text. */ body?: string; /** Their words, and Jake's when they asked him to refine them. */ wanted?: { said?: string | null; refined?: string | null } | null };
  steps: { id: string; kind: string; agent: string | null; run_id: string | null; /** Where it runs and its chat there, when that is not his computer. */ machine_id?: string | null; chat?: string | null; finished_at: string | null; verdict: string | null }[];
  outbox: JakeDraft[];
  /** The person answered on this device, and no computer has the answer yet. */
  asked?: boolean;
};
export type JakeReminder = { id: number; text: string; repeat: string; act: boolean; due_at: string };
export type JakeListItem = { id: number; list: string; text: string; done_at: string | null };
export type JakeState = {
  mood: JakeMood; line: string; /** What he wears. An older desktop does not say. */ outfit?: string; chats: string[];
  settings: Record<string, unknown> & { met: boolean; enabled: boolean; paused: boolean; /** Offers to refine new work. An older desktop does not say. */ refines?: boolean };
  tasks: JakeTask[];
  brief: { id: number; kind: string; task_id: string | null; event: { url: string | null } }[];
  reminders: JakeReminder[]; lists: JakeListItem[];
  accounts?: JakeAccount[];
  machines?: JakeMachines;
  /** Over Remote this computer answers about him only to a device that has his key. An older desktop does not say. */
  keyed?: boolean;
  /** Why the computer he is on could not be asked. Then this is what was known here last. */
  away?: string;
  /** Null when only a computer could say. */
  usage_today: { input_tokens: number; output_tokens: number; cost_usd: number | null } | null;
  /** Read from the account: no computer that has him is connected here. `note`: what the person has to know of that. */
  account?: { note: string | null };
};
export type JakeThread = { messages: JakeMessage[]; typing: boolean; doing: string | null; earlier: boolean };

/** Said on a phone or browser that has no key of his, while no computer answers. */
export const NOT_APPROVED = 'This device cannot read Jake by itself yet. When a computer that has him is on, open Jake\u2019s settings here, show a code under Computers and phones, and type it on that computer.';

/** Said along with these, so his reminders go by the clock of the person, not of the computer he runs on. */
const WITH_ZONE = ['say', 'settings', 'state'];
export const timeZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;

/** What he can be trusted to send by himself. */
export const SENDS: [id: string, name: string][] = [
  ['draft_pr_early', 'Open draft pull requests'], ['pr_ready', 'Open pull requests for review'], ['pr_comment', 'Comment on pull requests'], ['issue_comment', 'Comment on tickets'], ['event', 'Put things in my calendar'],
];

/**
 * What this window just changed of his settings. He may live on another computer: the one that is
 * asked then answers from its own copy, which hears of the change a little later. Until that copy
 * says the same, what was pressed is what shows. By computer, then by setting.
 */
type Pressed = Map<string, { to: unknown; at: number }>;
const pressed = new WeakMap<object, Map<string, Pressed>>();
/** The copy may still say what was there before two quick presses, so it counts only after this. */
const SETTLES = 5000;
/** A change that is not in the copy by now was not made. */
const GIVES_UP = 60_000;
const TRUST = 'trusted.';

function pressedOf(source: Source): Pressed {
  const all = pressed.get(source) ?? new Map<string, Pressed>();
  pressed.set(source, all);
  const computer = source.connection?.desktopId ?? '';
  const mine = all.get(computer) ?? new Map();
  all.set(computer, mine);
  return mine;
}

/** The settings a request changes. */
function changes(op: string, more: Record<string, unknown>): [string, unknown][] {
  if (op === 'settings') return Object.entries(more.settings as object);
  if (op !== 'trust') return [];
  const which = more.action === 'everything' ? SENDS.map(([id]) => id) : [String(more.action)];
  return which.map((id) => [TRUST + id, more.on === true]);
}

/** An answer about him, with what was just pressed in it. */
function asPressed<T>(source: Source, op: string, answer: T): T {
  const mine = pressedOf(source);
  const its = (answer as { settings?: Record<string, unknown> } | null)?.settings;
  if (!mine.size || !its) return answer;
  const settings = { ...its, ...(its.trusted ? { trusted: { ...its.trusted } } : {}) } as Record<string, unknown> & { trusted?: Record<string, unknown> };
  for (const [key, { to, at }] of mine) {
    const id = key.startsWith(TRUST) ? key.slice(TRUST.length) : null;
    const says = id === null ? its[key] : Boolean((its.trusted as Record<string, unknown> | undefined)?.[id]);
    const age = Date.now() - at;
    if (age > GIVES_UP || (op === 'state' && age > SETTLES && JSON.stringify(says) === JSON.stringify(to))) { mine.delete(key); continue; }
    if (id === null) settings[key] = to;
    else if (settings.trusted && says !== to) { if (to) settings.trusted[id] = new Date(at).toISOString(); else delete settings.trusted[id]; }
  }
  return { ...answer, settings };
}

/** Asks Jake for something. Throws what the desktop said when it could not. */
export async function askJake<T = JakeState>(source: Source, op: string, more: Record<string, unknown> = {}): Promise<T> {
  const change = changes(op, more);
  const at = Date.now();
  const mine = pressedOf(source);
  for (const [key, to] of change) mine.set(key, { to, at });
  try {
    const zone = WITH_ZONE.includes(op) && timeZone();
    return asPressed(source, op, await source.command({ type: 'jake', op, ...(zone && { zone }), ...more }, 'jake', op === 'approve' || op === 'connect' ? 120_000 : undefined) as unknown as T);
  } catch (error) {
    for (const [key] of change) if (mine.get(key)?.at === at) mine.delete(key);
    // What Noyce before 2.4.4 answers. The phone's own console is newer than the computer it shows.
    if (error instanceof Error && /unsupported remote command/i.test(error.message)) throw new Error('The Noyce on this computer is from before Jake. Update it there, then try again.');
    throw error;
  }
}

/** What the person calls a task. */
export const taskName = ({ task }: JakeTask) => (task.source === 'local' ? task.title : `${task.ticket_key}: ${task.title}`);

/** The tasks he is still busy with. One that was sent, stopped, thrown away or failed is over. */
export const openTasks = (tasks: JakeTask[]) => tasks.filter(({ task }) => !['published', 'discarded', 'cancelled', 'failed'].includes(task.status));

/** Where a task stands, in words. */
export function taskWords({ task }: JakeTask): string {
  const why: Record<string, string> = {
    quota: 'Waiting for an agent\u2019s limit to come back', memory: 'Waiting for free memory', disk: 'Waiting for free disk space',
    answers: 'Next, once you answered other tasks',
    user_active: 'Waiting until you are done here', concurrency: 'Next in line', budget: 'Today\u2019s token cap is reached',
    approval: 'Needs you', machine: 'Another computer has it',
  };
  const words: Record<string, string> = {
    proposed: 'Offered', queued: 'Starting', running: 'Working on it', drafted: 'Ready for you', publishing: 'Sending',
    published: 'Sent', discarded: 'Thrown away', cancelled: 'Stopped', failed: 'Did not work out',
  };
  if (task.status === 'waiting') return why[task.wait?.reason ?? ''] ?? 'Waiting';
  return words[task.status] ?? task.status;
}

/** One of the computers he may run on. `away`: why it does not have his latest. `remote`: what a phone knows it by. */
export type JakeComputer = { id: string; name: string; away?: string | null; remote?: string | null };
/** Where he can run. With only this computer there is no `list`. */
export type JakeMachines = {
  me?: string; on?: string | null; arriving?: boolean; /** Let in, and nothing has arrived yet. */ joining?: boolean; trouble?: string | null;
  /** Two of him met, or this one is an older copy. */ choose?: 'which' | 'copy' | null; /** Another device took this computer off: what he had here stays until the person decides. */ taken_off?: boolean; /** While many things move into the account. */ progress?: { done: number; of: number } | null;
  list?: JakeComputer[]; waiting?: JakeComputer[]; asks?: (JakeComputer & { code: string }) | null;
};

/** The other computer he is on now. */
export function elsewhere({ machines }: JakeState): JakeComputer | null {
  if (!machines?.on || machines.on === machines.me) return null;
  return machines.list?.find((it) => it.id === machines.on) ?? null;
}

/** A calendar or mailbox he looks after. */
export type JakeAccount = { id: string; name: string; mail: boolean; calendars: string[]; read_only: boolean };

export type JakeReply = 'start' | 'start-mine' | 'refine' | 'later' | 'send' | 'discard' | 'open-chat' | 'open-link' | 'settings' | 'again';

/** The step whose chat a task's Open button means: the newest that has one. The same place its card opens. */
export function stepToOpen(task: JakeTask, machines?: JakeMachines): Pick<JakeStep, 'chat' | 'machine' | 'step'> | null {
  if (task.rows?.length) return task.rows.findLast((it) => it.chat && it.step) ?? null;
  const step = task.steps.findLast((it) => it.chat || it.run_id);
  if (!step) return null;
  const machine = machines?.list?.some((it) => it.id === step.machine_id) ? step.machine_id! : null;
  return { chat: step.chat ?? step.run_id, machine, step: step.id };
}

/** The quick replies under a message. Only the newest message about a task has them. */
export function repliesTo(message: JakeMessage, thread: JakeMessage[], state: JakeState | null): JakeReply[] {
  if (message.mine) return message.error ? ['again'] : [];
  // Chats and what goes on in them are on his computers.
  if (message.chat_id) return state?.account ? [] : ['open-chat'];
  if (!message.about || !state) return [];
  const item = state.brief.find((it) => `news-${it.id}` === message.id);
  const link: JakeReply[] = item?.event.url && !message.several ? ['open-link'] : [];
  // Answered once the project is chosen: then the item is gone.
  if (message.about === 'unmapped') return item ? [...(state.account ? [] : ['settings' as const]), ...link] : [];
  if (!message.task_id) return link;
  if (state.account && message.about === 'working') return [];
  if (message.about === 'working') return state.tasks.some((it) => it.task.id === message.task_id && it.rows?.length) ? [] : state.tasks.some((it) => it.task.id === message.task_id && stepToOpen(it)) ? ['open-chat'] : [];
  if (thread.findLast((it) => it.task_id === message.task_id)?.id !== message.id) return [];
  const about = state.tasks.find((it) => it.task.id === message.task_id);
  if (!about || about.asked) return [];
  const { status, wait } = about.task;
  if (status === 'drafted') return ['send', 'discard'];
  if (status === 'waiting' && wait?.reason === 'approval') return about.outbox.some((it) => it.state === 'draft' || it.state === 'failed') ? ['send', 'discard'] : state.account || !stepToOpen(about) ? [] : ['open-chat'];
  if (status === 'proposed') {
    if (about.task.wanted?.refined) return ['start', 'start-mine', 'later'];
    if (message.about === 'review_requested') return item?.event.url ? ['start', 'open-link', 'later'] : ['start', 'later'];
    // Only when they turned it on, and without a computer nobody could write it.
    return state.account || !state.settings.refines ? ['start', 'later'] : ['start', 'refine', 'later'];
  }
  return [];
}

const DAY = 86_400_000;
const startOfDay = (at: Date) => new Date(at.getFullYear(), at.getMonth(), at.getDate()).getTime();

/** "Today", "Yesterday", "Monday", then the date. */
export function dayName(at: Date, now = new Date()): string {
  const days = Math.round((startOfDay(now) - startOfDay(at)) / DAY);
  if (days === 0) return 'Today';
  if (days === 1) return 'Yesterday';
  if (days > 1 && days < 7) return at.toLocaleDateString(undefined, { weekday: 'long' });
  return at.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'long', ...(at.getFullYear() === now.getFullYear() ? {} : { year: 'numeric' }) });
}

/** "in 4 min", "today at 17:00", "Friday at 17:00". */
export function dueWords(iso: string, now = new Date()): string {
  const at = new Date(iso);
  const minutes = Math.ceil((at.getTime() - now.getTime()) / 60_000);
  if (minutes <= 0) return 'now';
  if (minutes < 60) return `in ${minutes} min`;
  const time = at.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });
  const days = Math.round((startOfDay(at) - startOfDay(now)) / DAY);
  if (days === 0) return `today at ${time}`;
  if (days === 1) return `tomorrow at ${time}`;
  return `${days < 7 ? at.toLocaleDateString(undefined, { weekday: 'long' }) : at.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'long' })} at ${time}`;
}

export type JakeRow = { message: JakeMessage; day: string | null; first: boolean; last: boolean };

/** The thread as it is drawn: a day line where the day changes, and messages close together as one group. */
export function rowsOf(messages: JakeMessage[], now = new Date()): JakeRow[] {
  const near = (a?: JakeMessage, b?: JakeMessage) => Boolean(a && b && a.mine === b.mine
    && dayName(new Date(a.at), now) === dayName(new Date(b.at), now) && Math.abs(Date.parse(b.at) - Date.parse(a.at)) < 5 * 60_000);
  return messages.map((message, i) => {
    const day = dayName(new Date(message.at), now);
    const before = messages[i - 1];
    return {
      message, day: before && dayName(new Date(before.at), now) === day ? null : day,
      first: !near(before, message), last: !near(message, messages[i + 1]),
    };
  });
}

/** His state for places that only show how he is. Nothing is asked while the desktop has no Jake. */
export function useJakeState(source: Source, enabled = true) {
  const [state, setState] = useKept<JakeState | null>(source, 'jake state', null);
  const [error, setError] = useState('');
  const load = useCallback(() => askJake(source, 'state').then((it) => { setState(it); setError(''); }, (e: Error) => setError(e.message)), [source, setState]);
  useEffect(() => { if (enabled) void load(); }, [enabled, load]);
  useDataChanged(enabled ? source : null, ['jake'], () => void load(), 250);
  return { state, error, setState, load };
}

/** How he looks in the navigation: as in the tray, he shows what goes on in all of Noyce. */
export function moodOfAll(jake: JakeState | null, chats: { state?: string }[] | null): JakeMood {
  if (jake?.mood === 'waiting' || chats?.some((it) => it.state === 'waiting')) return 'waiting';
  return jake?.mood === 'working' || chats?.some((it) => it.state === 'running') ? 'working' : 'watching';
}

/** What his home-screen widget shows: how many, never what they are called. */
export function widgetJake(jake: JakeState | null): WidgetJake | null {
  // An answer can come without his settings; every page reads this, so it must not throw.
  if (!jake?.settings?.enabled) return null;
  const count = (...at: string[]) => jake.tasks.filter((it) => at.includes(it.task.status)).length;
  return {
    mood: jake.mood, outfit: jake.outfit ?? 'plain', working: count('running', 'publishing'), waiting: count('drafted') + jake.tasks.filter((it) => it.task.status === 'waiting' && it.task.wait?.reason === 'approval').length,
    next_reminder: jake.reminders.map((it) => it.due_at).filter((at) => Date.parse(at) > Date.now()).sort((a, b) => Date.parse(a) - Date.parse(b))[0] ?? null,
  };
}

/** What he wears: himself when the desktop does not say, nothing yet while it has not answered. */
export const outfitOf = (jake: JakeState | null) => (jake ? jake.outfit ?? 'plain' : undefined);

/** The thread, and saying something in it. */
export function useJakeThread(source: Source) {
  const [thread, setThread] = useKept<JakeThread | null>(source, 'jake thread', null);
  const [error, setError] = useState('');
  // Shown at once; dropped when the desktop has it too.
  const [sent, setSent] = useState<JakeMessage[]>([]);
  const files = useRef(new Map<string, File[]>());
  // One after the other, so a short message does not overtake one with a large file.
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const since = useRef<string | undefined>(undefined);
  const turn = useRef(0);
  const take = useCallback((mine: number, next: JakeThread) => {
    if (mine < turn.current) return;
    turn.current = mine;
    setThread(next); setError('');
    setSent((all) => all.filter((it) => !next.messages.some((m) => m.id === it.id)));
  }, [setThread]);
  const asked = useRef(0);
  const answered = useRef(0);
  const load = useCallback(async () => {
    const mine = ++asked.current;
    try { take(mine, await askJake<JakeThread>(source, 'thread', { since: since.current })); } catch (e) { setError((e as Error).message); }
    answered.current = Math.max(answered.current, mine);
  }, [source, take]);
  useEffect(() => { void load(); }, [load]);
  useDataChanged(source, ['jake', 'messages'], () => void load(), 120);
  const typing = Boolean(thread?.typing);
  useEffect(() => {
    // What he is doing shows as it happens; otherwise the change feed is enough.
    if (!typing) return undefined;
    const timer = window.setInterval(() => { if (!document.hidden && answered.current === asked.current) void load(); }, 1200);
    return () => window.clearInterval(timer);
  }, [typing, load]);
  // What was read needs no notification, on any device.
  const newest = thread?.messages.findLast((it) => !it.mine)?.at;
  const read = useRef('');
  useEffect(() => {
    const seen = () => {
      if (!newest || read.current === newest || document.visibilityState !== 'visible' || !document.hasFocus()) return;
      read.current = newest;
      askJake(source, 'seen', { at: newest }).catch(() => { read.current = ''; });
    };
    seen();
    window.addEventListener('focus', seen);
    document.addEventListener('visibilitychange', seen);
    return () => { window.removeEventListener('focus', seen); document.removeEventListener('visibilitychange', seen); };
  }, [source, newest]);
  const say = useCallback(async (text: string, more: { id?: string; files?: File[]; replyTo?: JakeQuote | null } = {}) => {
    const id = more.id ?? crypto.randomUUID();
    if (more.files?.length) files.current.set(id, more.files);
    const own = files.current.get(id) ?? [];
    const message: JakeMessage = { id, mine: true, text, at: new Date().toISOString(), about: null, task_id: null, error: null, reply_to: more.replyTo ?? null, reactions: [], starred: false, files: own };
    setSent((all) => [...all.filter((it) => it.id !== id), message]);
    const before = queue.current;
    let sentOff = () => {};
    queue.current = new Promise<void>((done) => { sentOff = done; });
    try {
      await before;
      const whole = await withAttachments(source, JAKE_CHAT, text, own);
      const mine = ++asked.current;
      const direct = () => askJake<Reply>(source, 'say', { id, text: whole, since: since.current, ...(more.replyTo ? { reply_to: more.replyTo.id } : {}) });
      // Files need the computer; words can wait here for it, and then answer nothing (data/outbox.ts).
      const reply = source.outbox && !own.length ? await source.outbox.send(JAKE_CHAT, whole, id, { title: 'Jake', replyTo: more.replyTo?.id, direct }) : await direct();
      if (reply.status === 'waiting') { setSent((all) => all.filter((it) => it.id !== id)); return; }
      take(mine, reply as unknown as JakeThread);
      files.current.delete(id);
      announceChange(source, ['jake']);
    } catch (e) {
      setSent((all) => all.map((it) => (it.id === id ? { ...it, error: (e as Error).message } : it)));
    } finally { sentOff(); }
  }, [source, take]);
  const react = useCallback(async (id: string, emoji: string | null) => {
    setThread((all) => all && { ...all, messages: all.messages.map((it) => (it.id === id ? { ...it, reactions: [...(emoji ? [{ mine: true, emoji }] : []), ...it.reactions.filter((r) => !r.mine)] } : it)) });
    const mine = ++asked.current;
    try { take(mine, await askJake<JakeThread>(source, 'react', { id, emoji, since: since.current })); } catch { void load(); }
  }, [source, take, load]);
  const star = useCallback(async (id: string, on: boolean) => {
    setThread((all) => all && { ...all, messages: all.messages.map((it) => (it.id === id ? { ...it, starred: on } : it)) });
    const mine = ++asked.current;
    try { take(mine, await askJake<JakeThread>(source, 'star', { id, on, since: since.current })); } catch { void load(); }
  }, [source, take, load]);
  /** Shows the thread from an earlier moment on; without one, four more weeks. */
  const back = useCallback((to?: string) => {
    const from = Date.parse(since.current ?? '') || Date.now() - 14 * DAY;
    since.current = new Date(to ? Math.min(Date.parse(to) - DAY, from) : from - 28 * DAY).toISOString();
    return load();
  }, [load]);
  const told = useToldByJake(source, thread);
  const known = [...(thread?.messages ?? []), ...told];
  const messages = [...known.filter((m) => !sent.some((it) => it.id === m.id)), ...sent];
  return { messages, typing: typing || sent.some((it) => !it.error), doing: thread?.doing ?? null, loaded: thread !== null, error, say, react, star, back, earlier: Boolean(thread?.earlier), load };
}
