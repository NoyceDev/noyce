// What the composer's "/" menu lists: Noyce's quick actions, then the selected agent's own skills
// and commands (found by the daemon), narrowed by what follows the "/".

export type QuickAction = { id: string; label: string; prompt: string };

/** How a command runs in this chat (decided in Rust, `core::slash_commands`). */
export type CommandRun = 'prompt' | 'terminal' | 'limits';

/** One skill or command as the daemon's `agent_commands` reply lists it. */
export type AgentCommand = { kind: 'skill' | 'command'; name: string; insert: string; description: string; source: string; hint?: string; run?: CommandRun };

/** How the chat's agent is hosted: its own terminal app, or Noyce's protocol host. */
export type CommandHost = 'terminal' | 'protocol' | null;

export interface SlashGroups { actions: QuickAction[]; skills: AgentCommand[]; commands: AgentCommand[] }

/** The text after "/" while the box holds only "/word", else null (menu closed). */
export function slashQuery(text: string): string | null {
  const m = /^\/(\S*)$/.exec(text);
  return m ? m[1] : null;
}

/** Entries whose name contains the query, names that start with it first; order is otherwise kept. */
export function filterSlash(query: string, actions: QuickAction[] | null, commands: AgentCommand[] | null): SlashGroups {
  const q = query.toLowerCase();
  const shown = (commands || []).filter((c) => c.name.toLowerCase().includes(q));
  const starts = (c: AgentCommand) => {
    const name = c.name.toLowerCase();
    return name.startsWith(q) || name.slice(name.lastIndexOf(':') + 1).startsWith(q) ? 0 : 1;
  };
  const ranked = shown.map((c, i) => ({ c, i })).sort((a, b) => starts(a.c) - starts(b.c) || a.i - b.i).map((x) => x.c);
  return {
    actions: (actions || []).filter((a) => a.label.toLowerCase().includes(q)),
    skills: ranked.filter((c) => c.kind === 'skill'),
    commands: ranked.filter((c) => c.kind !== 'skill'),
  };
}

/** The text each option puts in the box, in the order the menu shows them (for arrow keys). */
export function slashOptions(groups: SlashGroups): string[] {
  return [...groups.actions.map((a) => a.prompt), ...groups.skills.map((c) => c.insert), ...groups.commands.map((c) => c.insert)];
}

/** How to recover when the list could not load. The daemon's own messages already say what to do. */
export function commandsRecovery(reason: string): string {
  if (/unsupported remote command/i.test(reason)) return 'Update Noyce on the computer that runs the agent, then retry';
  if (/retry|try again/i.test(reason)) return '';
  return 'Quick actions still work. Check that Noyce is running, then retry';
}

/** The listed command a sent message starts with ("/name" or "/name args"), else null. */
export function commandFor(text: string, commands: AgentCommand[] | null): AgentCommand | null {
  const m = /^\s*\/(\S+)(?:\s|$)/.exec(text);
  if (!m || !commands) return null;
  return commands.find((c) => c.insert.startsWith('/') && c.name === m[1]) || null;
}

/**
 * What the composer does with a sent command: send it, send it and open the agent terminal
 * (where its output appears), or keep it and explain. Never drops a command silently.
 */
export type CommandPlan =
  | { action: 'send' }
  | { action: 'send-and-open-terminal'; notice: string }
  | { action: 'show-limits'; notice: string }
  | { action: 'explain'; notice: string };

export function planCommand(command: AgentCommand | null, host: CommandHost): CommandPlan {
  if (!command || !command.run || command.run === 'prompt') return { action: 'send' };
  const name = `/${command.name}`;
  if (command.run === 'limits') return { action: 'show-limits', notice: `${name} shows usage in the agent's own screen. Noyce has the same limits, shown below.` };
  if (host === 'protocol') {
    return { action: 'explain', notice: `This command runs in the agent's terminal. This chat talks to the agent without one, so ${name} was not sent. Reopen in terminal continues this conversation in the agent's terminal and runs it there.` };
  }
  return { action: 'send-and-open-terminal', notice: `This command runs in the agent's terminal. Its output shows there, not in the chat.` };
}

/** The text after "!" while the box starts with "!", else null. */
export function shellQuery(text: string): string | null {
  const m = /^\s*!([\s\S]*)$/.exec(text);
  return m ? m[1].trimStart() : null;
}

/** The shell command in "!<command>", or null when empty or not in shell mode. */
export function shellCommand(text: string): string | null {
  const q = shellQuery(text);
  if (q === null) return null;
  const cmd = q.trim();
  return cmd ? cmd : null;
}

/** True when the computer can run shell mode: the local daemon always can; a remote one must report `shell_mode`. */
export function shellModeSupported(connection?: { capabilities?: { features?: Record<string, boolean> } | null } | null): boolean {
  if (!connection) return true;
  return connection.capabilities?.features?.shell_mode === true;
}

/**
 * Routes "!<command>". The text is never sent raw: an agent's own terminal would run it with no
 * sandbox and no approval. It goes as the bare command with a shell flag, and the daemon turns it
 * into a prompt the agent runs through its own shell tool. A computer too old to know the flag
 * gets nothing, with a way out.
 */
export function planShell(text: string, _host: CommandHost, supported: boolean): CommandPlan | { action: 'send-shell'; command: string } {
  const command = shellCommand(text);
  if (!command) return { action: 'send' };
  if (!supported) {
    return { action: 'explain', notice: `This computer's Noyce is too old for ! shell commands, so nothing was sent. Update Noyce on it, or ask the agent to run the command in words.` };
  }
  return { action: 'send-shell', command };
}
