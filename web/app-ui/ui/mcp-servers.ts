// Shapes and plain-text helpers for Settings > MCP servers and a chat's MCP list. Values of
// environment variables and headers never reach the app: only which keys have one saved.

export type McpTransport =
  | { type: 'stdio'; command: string; args: string[]; env_keys: string[] }
  | { type: 'http'; url: string; header_keys: string[] }
  | { type: 'sse'; url: string; header_keys: string[] };

export interface McpServer {
  id: string;
  name: string;
  enabled: boolean;
  transport: McpTransport;
  /** Stored agent ids; null means every agent Noyce can add servers to. */
  agents: string[] | null;
  /** Project folders; null means every folder. */
  projects: string[] | null;
  imported_from?: string | null;
  /** Whether each key has a saved value; null when the secure storage could not be read. */
  has_value?: Record<string, boolean | null>;
}

export interface AgentChoice { id: string; label: string }

export interface McpList {
  servers: McpServer[];
  agents: AgentChoice[];
  projects: string[];
  noyce_tools: boolean;
  values_unreadable: boolean;
}

export interface FoundServer {
  key: string;
  agent: string;
  agent_label: string;
  origin: string;
  path: string;
  project: string | null;
  name: string;
  transport: McpTransport;
  disabled: boolean;
  noyce: boolean;
  notes: string[];
  managed_as: string | null;
}

export interface FoundProblem { agent: string; path: string; message: string }

export interface TestOutcome { ok: boolean; server: string | null; tools: string[]; message: string; details: string[] }

export interface ChatMcpRecord {
  agent: string;
  launched_at: string;
  noyce_tools: boolean;
  attached: { name: string; attached_as: string; transport: string; note?: string }[];
  skipped: { name: string; reason: string }[];
}

export type Kind = McpTransport['type'];

export interface KeyRow { key: string; value: string; saved: boolean }

/** What the editor holds. Values typed here are sent once on save and then forgotten. */
export interface Draft {
  id: string;
  name: string;
  enabled: boolean;
  kind: Kind;
  command: string;
  args: string;
  url: string;
  rows: KeyRow[];
  allAgents: boolean;
  agents: string[];
  allProjects: boolean;
  projects: string[];
  imported_from: string | null;
}

export const KIND_LABELS: [Kind, string][] = [['stdio', 'Command'], ['http', 'HTTP'], ['sse', 'SSE']];

export function emptyDraft(): Draft {
  return { id: '', name: '', enabled: true, kind: 'stdio', command: '', args: '', url: '', rows: [], allAgents: true, agents: [], allProjects: true, projects: [], imported_from: null };
}

export function keysOf(t: McpTransport): string[] {
  return t.type === 'stdio' ? t.env_keys : t.header_keys;
}

export function draftFromServer(s: McpServer): Draft {
  const t = s.transport;
  return {
    id: s.id,
    name: s.name,
    enabled: s.enabled,
    kind: t.type,
    command: t.type === 'stdio' ? t.command : '',
    args: t.type === 'stdio' ? t.args.join('\n') : '',
    url: t.type === 'stdio' ? '' : t.url,
    rows: keysOf(t).map((key) => ({ key, value: '', saved: s.has_value?.[key] !== false })),
    allAgents: s.agents === null,
    agents: s.agents ?? [],
    allProjects: s.projects === null,
    projects: s.projects ?? [],
    imported_from: s.imported_from ?? null,
  };
}

/** Arguments, one per line. Blank lines are dropped; spaces inside a line are kept. */
export function parseArgs(text: string): string[] {
  return text.split(/\r?\n/).filter((line) => line.trim() !== '');
}

/** The save (or test) request body for a draft. Empty values keep the saved ones. */
export function draftToRequest(d: Draft): { server: McpServer; values: { key: string; value: string | null }[] } {
  const transport: McpTransport = d.kind === 'stdio'
    ? { type: 'stdio', command: d.command.trim(), args: parseArgs(d.args), env_keys: [] }
    : { type: d.kind, url: d.url.trim(), header_keys: [] };
  return {
    server: {
      id: d.id,
      name: d.name.trim(),
      enabled: d.enabled,
      transport,
      agents: d.allAgents ? null : d.agents,
      projects: d.allProjects ? null : d.projects,
      imported_from: d.imported_from,
    },
    values: d.rows.filter((r) => r.key.trim() !== '').map((r) => ({ key: r.key.trim(), value: r.value === '' ? null : r.value })),
  };
}

/** A problem the person can fix before saving, or '' when the draft looks complete. */
export function draftProblem(d: Draft): string {
  if (!d.name.trim()) return 'Enter a name for the server.';
  if (!/^[A-Za-z0-9_-]{1,64}$/.test(d.name.trim())) return 'Use letters, numbers, - or _ in the name (up to 64), because agents use it in tool names.';
  if (d.kind === 'stdio' && !d.command.trim()) return 'Enter the command that starts the server, such as npx.';
  if (d.kind !== 'stdio' && !/^https?:\/\/\S+$/.test(d.url.trim())) return "Enter the server's full address, starting with http:// or https://.";
  const label = d.kind === 'stdio' ? 'variable' : 'header';
  for (const row of d.rows) {
    if (!row.key.trim() && row.value) return `Enter a name for each ${label}, or remove the empty one.`;
    if (row.key.trim() && !row.value && !row.saved) return `Enter a value for ${row.key.trim()}.`;
  }
  if (!d.allAgents && d.agents.length === 0) return 'Choose at least one agent, or choose All agents.';
  if (!d.allProjects && d.projects.length === 0) return 'Add at least one project folder, or choose All projects.';
  return '';
}

function quote(arg: string): string {
  return /^[A-Za-z0-9@%+=:,./_-]+$/.test(arg) ? arg : `"${arg.replace(/"/g, '\\"')}"`;
}

/** How the server is reached, in one line. */
export function transportSummary(t: McpTransport): string {
  if (t.type === 'stdio') return [t.command, ...t.args].map(quote).join(' ');
  return t.url;
}

export function kindLabel(kind: string): string {
  return kind === 'stdio' ? 'Command' : kind === 'http' ? 'HTTP' : kind === 'sse' ? 'SSE' : kind;
}

export function folderName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() || path;
}

function joinNames(names: string[]): string {
  if (names.length <= 1) return names.join('');
  return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
}

/** Who gets the server and where, in one line. */
export function scopeSummary(s: Pick<McpServer, 'agents' | 'projects'>, agents: AgentChoice[]): string {
  const who = s.agents === null ? 'All agents' : joinNames(s.agents.map((id) => agents.find((a) => a.id === id)?.label || id));
  const where = s.projects === null ? 'all projects' : s.projects.length === 1 ? `only in ${folderName(s.projects[0])}` : `in ${s.projects.length} project folders`;
  return `${who}, ${where}`;
}

/** Keys without a saved value (the server is skipped at launch until they get one). */
export function missingValues(s: McpServer): string[] {
  return keysOf(s.transport).filter((k) => s.has_value?.[k] === false);
}

/** Tool names, shortened for a row. */
export function toolList(tools: string[], max = 12): string {
  if (tools.length <= max) return tools.join(', ');
  return `${tools.slice(0, max).join(', ')} and ${tools.length - max} more`;
}

/** Whether Antigravity is among the agents that get this server. */
export function includesAntigravity(s: Pick<McpServer, 'agents'>): boolean {
  return s.agents === null || s.agents.includes('antigravity');
}

/**
 * The `agy mcp add` command that adds the server to Antigravity's own list (for Antigravity
 * chats in a terminal). Values are left as placeholders; they are never shown.
 */
export function agyAddCommand(s: McpServer): string {
  const t = s.transport;
  if (t.type === 'stdio') {
    const env = t.env_keys.map((k) => `--env ${k}=<value>`);
    const needsDashes = t.args.some((a) => a.startsWith('-')) || t.command.startsWith('-');
    return ['agy mcp add', ...env, s.name, ...(needsDashes ? ['--'] : []), ...[t.command, ...t.args].map(quote)].join(' ');
  }
  const headers = t.header_keys.map((k) => `--header "${k}: <value>"`);
  return ['agy mcp add', ...headers, s.name, t.url].join(' ');
}

/** One line for a chat's record: who got what. */
export function recordSummary(r: ChatMcpRecord): string {
  const n = r.attached.length;
  const servers = n === 0 ? 'no MCP servers from Noyce' : n === 1 ? '1 MCP server from Noyce' : `${n} MCP servers from Noyce`;
  return `This chat's agent got ${servers}${r.noyce_tools ? ', plus Noyce\'s own tools' : ''}.`;
}
