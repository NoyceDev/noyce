// Chats that were running when Noyce or the computer went down: what the line in the window says.

export interface ClosedChat {
  session_id: string;
  title?: string | null;
  agent: string;
  /** A worker that can go on with its task by itself. */
  worker?: boolean;
  /** Why it could not be reopened the last time. */
  reason?: string | null;
}

const chats = (n: number) => (n === 1 ? '1 chat' : `${n} chats`);

/** The line: what there is to reopen, how far it is, or what did not come back. */
export function reopenLine(list: ClosedChat[], opening: string[]): string {
  const left = list.filter((c) => opening.includes(c.session_id) && !c.reason).length;
  if (left) return `Reopening ${chats(opening.length)}: ${opening.length - left} done.`;
  const stuck = list.filter((c) => c.reason).length;
  if (stuck === list.length) return `${chats(stuck)} could not be reopened.`;
  return `${chats(list.length)} ${list.length === 1 ? 'was' : 'were'} running when Noyce closed.`;
}

/** Whether some of the chats asked for are still being opened. */
export function stillOpening(list: ClosedChat[], opening: string[]): boolean {
  return list.some((c) => opening.includes(c.session_id) && !c.reason);
}
