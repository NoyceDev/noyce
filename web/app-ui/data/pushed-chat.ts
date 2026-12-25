// Puts what a notification was about at the end of the saved chat, where the page shows it before
// the link to the computer is up. The computer's own copy takes its place once it answers.
import { dropPushed, openPushed, type Pushed } from '../../lib/pushed';
import { offlineChatStore } from './offline-history';
import { chatMatches } from './snapshot-chats';
import type { Agent, Chat, Message } from './source';

/** Jake has no saved chat: his messages wait for his own screen. */
const HIS = 'jake';

/** Answers the chat when it was not in the list yet: it is now, with this message alone. */
async function save(owner: string, { desktop, chat: about, title, message }: Pushed): Promise<Chat | null> {
  const scope = { owner, desktopId: desktop };
  const at = Date.parse(message.at);
  if (!Number.isFinite(at)) return null;
  const list = await offlineChatStore.getTopic<Chat[]>(scope, 'sessions');
  const known = list?.data.flatMap((c) => [c, ...(c.subagents ?? [])]).find((c) => chatMatches(c, about));
  const saved = await offlineChatStore.getChat(scope, known?.id ?? about);
  const last = saved?.messages.at(-1);
  // The copy has it, or the chat went on since.
  if (saved?.messages.some((m) => m.id === message.id) || (last && Date.parse(last.at) > at)) return null;
  const chat: Chat = known ?? saved?.chat ?? { id: about, title, agent: message.agent as Agent, project: '', state: 'idle', lastAt: message.at, subagents: [] };
  const said: Message = { id: message.id, role: 'assistant', text: message.text, tool: null, at: message.at, pushed: true, ...(message.cut ? { cut: true } : {}) };
  // As old as before, so the next look at the computer still reads the chat.
  await offlineChatStore.saveChat(scope, chat, [...(saved?.messages ?? []), said], saved?.hasMoreOnDesktop ?? true, saved?.cursor, saved?.lastTurn, saved?.lastSeq, saved?.pinned, saved ? Date.parse(saved.savedAt) : at - 1);
  if (known) return null;
  // Without the place in the list where the last read ended: the next one reads all of it.
  await offlineChatStore.saveTopic(scope, 'sessions', [chat, ...(list?.data ?? [])], undefined, list ? Date.parse(list.savedAt) : at - 1);
  return chat;
}

/** Takes in everything that came since; answers the chats that were not listed for `desktopId`. */
export async function takePushed(owner: string, desktopId: string): Promise<Chat[]> {
  const added: Chat[] = [];
  for (const { sealed, it } of await openPushed(owner)) {
    if (it.chat === HIS) continue;
    const chat = await save(owner, it);
    if (chat && it.desktop === desktopId) added.push(chat);
    await dropPushed(sealed);
  }
  return added;
}

/** Jake's last message, from its notification. */
export async function pushedByJake(owner: string): Promise<{ sealed: string; it: Pushed } | null> {
  return (await openPushed(owner)).find(({ it }) => it.chat === HIS) ?? null;
}
