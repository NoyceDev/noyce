// What the composer's "/" menu lists: Noyce's quick actions, then the selected agent's own skills
// and commands (found by the daemon), narrowed by what follows the "/".

export type QuickAction = { id: string; label: string; prompt: string };

/** One skill or command as the daemon's `agent_commands` reply lists it. */
export type AgentCommand = { kind: 'skill' | 'command'; name: string; insert: string; description: string; source: string };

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
