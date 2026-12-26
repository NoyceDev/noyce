// A chat on another of Jake's computers: of a step, or one of the person's he wrote in. It is the same chat screen as any other: what
// that asks goes over the line between the computers, the way a phone asks its computer.
import { useCallback, useEffect, useMemo, useState } from 'react';
import { AccountSource } from './account';
import { useDataChanged } from './changes';
import { askJake } from './jake';
import { chatFromRow, type RawSession } from './local';
import { RemoteLink } from './remote';
import type { Chat, Reply, Source } from './source';

const STEP = 'step:';
/** What the address of such a chat holds in place of a chat's id. */
export const stepChatId = (step: string) => STEP + step;
const FAR = 'on:';
/** The same for a chat of the person's on the computer `machine`. */
export const farChatId = (machine: string, chat: string) => `${STEP}${FAR}${machine}/${chat}`;
/** What names the chat in a request: its step, or its computer and id. */
export function chatRef(step: string): Record<string, string> {
  const at = step.indexOf('/');
  return step.startsWith(FAR) && at > 0 ? { machine: step.slice(FAR.length, at), chat: step.slice(at + 1) } : { step };
}
export const stepOf = (chatId: string | null) => (chatId?.startsWith(STEP) ? chatId.slice(STEP.length) : null);

/** Another model and going on after a limit are for the computer the chat is on. */
const THERE: Record<string, Reply> = {
  models: { type: 'models', providers: [] },
  schedules: { type: 'schedules', schedules: [], resume: null, resume_supported: false },
};

class StepLink extends RemoteLink {
  private readonly here: Source;
  private readonly step: string;
  private open = 0;

  constructor(here: Source, step: string) {
    super();
    this.here = here;
    this.step = step;
    this.state = 'ready';
  }

  start() { /* The line is between the computers. */ }

  /** That computer tells of no changes, so it is asked again once it answered. */
  look() { if (!this.open) this.changeListeners.forEach((fn) => fn({ topics: ['chats', 'messages'], deleted: [] })); }

  reconnect() { /* Each request makes its own way. */ }

  protected async dispatch(request: Record<string, unknown>): Promise<Reply> {
    const there = THERE[String(request.type)];
    if (there) return there;
    this.open += 1;
    try { return (await askJake<{ reply: Reply }>(this.here, 'step_chat', { ...chatRef(this.step), request })).reply; } finally { this.open -= 1; }
  }
}

/** A step's chat and its data, for the chat screen; nothing when `step` is null. */
export function useStepChat(here: Source, step: string | null): { source: Source; chat: Chat | null; error: string } | null {
  const made = useMemo(() => {
    if (!step) return null;
    const link = new StepLink(here, step);
    return { link, source: new AccountSource(link) };
  }, [here, step]);
  const [chat, setChat] = useState<Chat | null>(null);
  const [error, setError] = useState('');
  const load = useCallback(() => { void made?.link.request({ type: 'sessions' }, 'sessions').then((it) => {
    const row = (it.sessions as RawSession[])[0];
    if (row) setChat({ ...chatFromRow(row), canSwitchModel: false });
    setError(row ? '' : 'The agent has not written anything yet.');
  }, (e: Error) => setError(e.message)); }, [made]);
  useDataChanged(made?.source, ['chats'], load);
  useEffect(() => {
    setChat(null); setError('');
    if (!made) return;
    load();
    const timer = window.setInterval(() => { if (!document.hidden) made.link.look(); }, 4000);
    return () => window.clearInterval(timer);
  }, [made, load]);
  return made && { source: made.source, chat, error };
}
