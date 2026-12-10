type TerminalChat = { managed?: boolean; hostedId?: string; canContinueHere?: boolean };

/** True when the chat's own terminal can be shown: Noyce started it, or ownership is not known yet. */
export function agentTerminalAvailable(chat: TerminalChat): boolean {
  return Boolean(chat.hostedId) || chat.managed !== false;
}

/** The line under a terminal pane's title. Only a chat known to run outside Noyce is called external. */
export function terminalNote(chat: TerminalChat, workspace: boolean): string {
  if (workspace) return 'Workspace shell · Separate from the agent. Hide keeps it running; End shell stops it.';
  if (agentTerminalAvailable(chat)) return 'Agent terminal · Hiding this pane keeps the agent running. Use Stop in chat to end it.';
  return chat.canContinueHere === false
    ? 'External session · Its terminal belongs to the app that started it. Use Workspace terminal for your own shell.'
    : 'External session · Raw agent terminal is unavailable here. Use Workspace terminal or Continue in Noyce.';
}
