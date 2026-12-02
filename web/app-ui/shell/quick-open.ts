export type PaletteMode = 'search' | 'quick-open' | 'commands';

export type PaletteItem = {
  id: string;
  kind: 'Tab' | 'Pane' | 'Workspace' | 'Chat' | 'File' | 'Command';
  title: string;
  detail: string;
  activate: () => void | Promise<void>;
};

export type RepoEntry = { name: string; path: string; kind: 'file' | 'dir' | string };

export function shortcutAction(event: {
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  key: string;
}): PaletteMode | null {
  if (!(event.ctrlKey || event.metaKey) || event.altKey) return null;
  const key = event.key.toLowerCase();
  if (key === 'k' && !event.shiftKey) return 'search';
  if (key === 'p') return event.shiftKey ? 'commands' : 'quick-open';
  return null;
}

export function buildPaletteItems({
  query,
  mode,
  tabs = [],
  panes = [],
  workspaces = [],
  chats = [],
  files = [],
  commands = [],
  limit = 50,
}: {
  query: string;
  mode: PaletteMode;
  tabs?: { path: string; name: string; activate: () => void }[];
  panes?: { id: string; title: string; activate: () => void }[];
  workspaces?: { id: string; name: string; activate: () => void }[];
  chats?: { id: string; title: string; project: string; lastAt: string; activate: () => void }[];
  files?: { path: string; name: string; activate: () => void | Promise<void> }[];
  commands?: { id: string; title: string; detail: string; activate: () => void }[];
  limit?: number;
}): PaletteItem[] {
  const trimmed = query.trimStart();
  const isCommandsOnly = mode === 'commands' || trimmed.startsWith('>');
  const q = (trimmed.startsWith('>') ? trimmed.slice(1) : trimmed).trim().toLowerCase();

  const matchCommands: PaletteItem[] = commands
    .filter((c) => !q || `${c.title} ${c.detail}`.toLowerCase().includes(q))
    .map((c) => ({ id: c.id, kind: 'Command', title: c.title, detail: c.detail, activate: c.activate }));

  if (isCommandsOnly) return matchCommands.slice(0, limit);

  const matchTabs: PaletteItem[] = tabs
    .filter((t) => !q || `${t.name} ${t.path}`.toLowerCase().includes(q))
    .map((t) => ({ id: `tab:${t.path}`, kind: 'Tab', title: t.name, detail: `Open tab · ${t.path}`, activate: t.activate }));

  const matchPanes: PaletteItem[] = panes
    .filter((p) => q && p.title.toLowerCase().includes(q))
    .map((p) => ({ id: `pane:${p.id}`, kind: 'Pane', title: p.title, detail: 'Workspace pane', activate: p.activate }));

  const matchWorkspaces: PaletteItem[] = workspaces
    .filter((w) => q && w.name.toLowerCase().includes(q))
    .map((w) => ({ id: `ws:${w.id}`, kind: 'Workspace', title: w.name, detail: 'Workspace', activate: w.activate }));

  const sortedChats = [...chats].sort((a, b) => (Date.parse(b.lastAt) || 0) - (Date.parse(a.lastAt) || 0));
  const matchChats: PaletteItem[] = sortedChats
    .filter((c) => !q || `${c.title} ${c.project}`.toLowerCase().includes(q))
    .map((c) => ({ id: c.id, kind: 'Chat', title: c.title, detail: c.project, activate: c.activate }));

  const matchFiles: PaletteItem[] = files
    .filter((f) => !q || `${f.name} ${f.path}`.toLowerCase().includes(q))
    .map((f) => ({ id: `file:${f.path}`, kind: 'File', title: f.name, detail: f.path, activate: f.activate }));

  const inlineCommands = q ? matchCommands : [];
  return [...matchTabs, ...matchPanes, ...matchWorkspaces, ...matchChats, ...matchFiles, ...inlineCommands].slice(0, limit);
}

export function createFileSearcher(fetchDir: (chatId: string, dir: string) => Promise<RepoEntry[]>) {
  const cache = new Map<string, RepoEntry[]>();
  return async (
    chatId: string,
    query: string,
    token: { cancelled: boolean },
  ): Promise<{ files: RepoEntry[]; cancelled: boolean; error?: string }> => {
    const clean = query.trim().replace(/^>/, '');
    const cut = clean.lastIndexOf('/');
    const dir = cut >= 0 ? clean.slice(0, cut) : '';
    const q = clean.slice(cut + 1).toLowerCase();
    const key = `${chatId}:${dir}`;
    try {
      let entries = cache.get(key);
      if (!entries) {
        entries = await fetchDir(chatId, dir);
        if (token.cancelled) return { files: [], cancelled: true };
        cache.set(key, entries);
      }
      if (token.cancelled) return { files: [], cancelled: true };
      const rank = (e: RepoEntry) => (e.name.toLowerCase().startsWith(q) ? 0 : 1) + (e.kind === 'dir' ? 2 : 0);
      const files = entries
        .filter((e) => e.kind !== 'dir' && (!q || e.name.toLowerCase().includes(q) || e.path.toLowerCase().includes(q)))
        .sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name))
        .slice(0, 20);
      return { files, cancelled: false };
    } catch (err) {
      if (token.cancelled) return { files: [], cancelled: true };
      return { files: [], cancelled: false, error: err instanceof Error ? err.message : 'Could not search workspace files.' };
    }
  };
}
