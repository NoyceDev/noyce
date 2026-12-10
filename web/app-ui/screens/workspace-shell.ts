/** What choosing "Workspace terminal" should do, given the shells already running for the chat. */
export type ShellPlan = { kind: 'show'; ids: string[]; hidden: number } | { kind: 'start' };

/** Shows the shells that are running (as many as there is room for), else starts one. */
export function planWorkspaceShells(running: string[], room: number): ShellPlan {
  if (!running.length) return { kind: 'start' };
  const fit = Math.max(1, room);
  return { kind: 'show', ids: running.slice(0, fit), hidden: Math.max(0, running.length - fit) };
}

/**
 * The words for a workspace terminal that did not open. Shown as a toast: on a phone the chat is
 * behind the Overview, so an inline error is never seen and the tap seems to do nothing.
 */
export function workspaceShellFailure(error: unknown): string {
  const message = error instanceof Error ? error.message : String(error || '');
  if (/Choose another shell|No shell was found/.test(message)) return message;
  const why = /timed out|did not answer|no answer|not connected/i.test(message) ? 'your computer did not answer in time' : message.replace(/[.\s]+$/, '') || 'no answer';
  return `Could not open a workspace terminal: ${why}. Check that Noyce is running on your computer, then tap Workspace terminal again.`;
}
