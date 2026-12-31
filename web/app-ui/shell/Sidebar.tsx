// Projects as folders with their chats nested, newest first. Scratch, temp and per-agent
// folders stay hidden until asked for.
import { Select, SelectOption } from '../ui/Select';
import { BrandIcon } from '../ui/BrandIcon';
import { memo, useEffect, useMemo, useRef, useState } from 'react';
import { type Chat, type Project, isHiddenProject } from '../data/source';
import { Confirm } from '../ui/Confirm';
import { useStillInCopies } from '../ui/ChatCopies';
import { ChatActions } from '../ui/ChatActions';
import type { DeleteChatOptions, Source } from '../data/source';
import { emptyChatListText } from '../ui/link-status';
import { announceChange } from '../data/changes';
import { dotState } from '../data/activity';
import { ago } from '../ui/format';
import { browserHere } from '../ui/BrowserPane';
import { Icon } from '../ui/Icon';
import { EmptyState } from '../ui/Primitives';
import type { JakeMood } from '../data/jake';
import { JakeFace, JakeMark } from '../ui/jake/JakeFace';
import { openProjectTrust } from '../ui/ProjectTrust';
import { LoadingState, SkRows } from '../ui/Skeleton';
import { usePref } from '../ui/prefs';
import { useTicking } from '../ui/steady';
import { usePopoverFocus } from '../ui/popover-focus';
import { onMenuKey } from '../ui/roving';
import { badgeLabel, badgeTitle, type ConflictEntry } from '../ui/conflicts';
import { shouldShowInSidebar, workerChatTitle } from '../ui/workers';
import { backAt, byPlace, isSnoozed } from '../ui/chat-place';
import { chatMachine, chatMachineLine, isRemoteChat } from '../data/machines';
import type { MachineInventory } from '../data/machines';
import { useMachines } from '../data/use-machines';
import { trustFolder } from '../data/new-chat-place';
import { askJake } from '../data/jake';
import { chatFromRow, type RawSession } from '../data/local';
import { farChatId } from '../data/step-chat';

const PER_PROJECT = 5;
const PROJECT_PAGE = 12;
const AGENTS: [string, string][] = [['all', 'All agents'], ['claude-code', 'Claude Code'], ['codex', 'Codex'], ['antigravity', 'Antigravity']];
const STATES: [string, string][] = [['all', 'Any status'], ['running', 'Running'], ['waiting', 'Needs you']];

// One project's chats. `owner` is the project they belong to, when the project list has it.
// `where` tells it from a same-named project ("build-vm", "~/oss"); `at` says it in a sentence ("on build-vm", "in ~/oss").
type Group = { key: string; project: string; owner?: Project; chats: Chat[]; latest: number; where?: string; at?: string };

/** Where a project's folder lives, to tell apart projects that share a name. */
function placeName(p?: Project): string {
  if (!p) return '';
  return p.place?.kind === 'ssh' ? p.place.machine : p.place?.kind === 'wsl' ? p.place.distro : 'this computer';
}

/** The folder a project sits in, a home folder shortened to ~ (also in WSL), to tell apart
 * same-named projects in one place. */
function parentFolder(p?: Project): string {
  const folder = p?.folder.replace(/[\\/]+$/, '') ?? '';
  const parent = folder.slice(0, Math.max(0, folder.lastIndexOf('/'), folder.lastIndexOf('\\')));
  return parent.replace(/^(?:[A-Za-z]:|\\\\[^\\]+\\[^\\]+)?[\\/](?:Users|home)[\\/][^\\/]+/i, '~');
}

/** One chat. Drawn again only when something it shows changed, its age and its dot included. */
const ChatRow = memo(function ChatRow({ chat: c, current, machines, device, peer, conflict: cf, hit, source, onOpen, onChanged }: {
  chat: Chat;
  current: boolean;
  machines: MachineInventory | null;
  device?: string;
  peer?: boolean;
  conflict?: ConflictEntry;
  /** What was said in it that matches the search. */
  hit?: string;
  source: Source;
  onOpen: (id: string) => void;
  onChanged: (id: string, action: string, until?: string) => Promise<unknown>;
}) {
  const dot = useTicking(() => dotState(c));
  const when = useTicking(() => ago(c.lastAt));
  const where = chatMachine(c, machines);
  const line = where ? chatMachineLine(where) : null;
  return (
    <div className="chat-row-wrap"><button type="button" className="chat-row" data-machine={where ? 'remote' : undefined} aria-current={current ? 'page' : undefined} onClick={() => onOpen(c.id)}>
      <span className={`dot ${dot}`} aria-label={dot === 'none' ? undefined : dot === 'running' ? 'Running' : 'Needs you'} />
      {c.byJake && <span className="by-jake" title="Started by Jake"><JakeMark size={15} /><span className="sr-only">Started by Jake</span></span>}
      <span className="title">{workerChatTitle(c)}</span>
      {c.pinned && <span className="pinned-badge" title="Pinned"><Icon name="pin" size={13} /><span className="sr-only">Pinned</span></span>}
      {source.kind === 'local' && c.remoteExposed && <span className="remote-chat-badge" title="Shared with Remote"><Icon name="cloud" size={13} /><span className="sr-only">Remote</span></span>}
      {cf && <span className="cf-badge" title={badgeTitle(cf)}>{badgeLabel(cf)}</span>}
      {c.hibernated && <span className="hibernated-badge" title="Hibernated: paused to save memory"><Icon name="moon" size={12} /><span className="sr-only">Hibernated</span></span>}
      <span className="when">{!c.archived && isSnoozed(c) ? backAt(c.snoozedUntil!) : when}</span>
      {device && (
        <span className="chat-machine" title={device}>
          <Icon name="computer" size={12} /><span className="ellipsis">{device}</span>
        </span>
      )}
      {!device && where && line && (
        <span className="chat-machine" data-disconnected={where.disconnected || undefined} title={line.title}>
          <Icon name={where.disconnected ? 'wifi-off' : 'server'} size={12} /><span className="ellipsis">{line.text}</span>
        </span>
      )}
      {hit && <span className="hit">{hit}</span>}
    </button>
      {!peer && <ChatActions chat={c} source={source} onChanged={onChanged} />}
    </div>
  );
});

const NOW = 5;
const RECENT = 3;

/** What a phone's Home begins with: the chats that wait for the person, the ones at work, and the
 * ones they were last in. */
function NowOnHome({ chats, chatId, machines, conflicts, source, onOpen, onChanged }: {
  chats: Chat[] | null;
  chatId: string | null;
  machines: MachineInventory | null;
  conflicts?: Map<string, ConflictEntry>;
  source: Source;
  onOpen: (id: string) => void;
  onChanged: (id: string, action: string, until?: string) => Promise<unknown>;
}) {
  const list = (chats ?? []).filter((c) => shouldShowInSidebar(c, { archivedChats: false, showWorkers: false }) && !isSnoozed(c))
    .sort((a, b) => (Date.parse(b.lastAt) || 0) - (Date.parse(a.lastAt) || 0));
  // One that waits is shown wherever it is; scratch and temp folders are otherwise hidden here as below.
  const seen = list.filter((c) => !isHiddenProject(c.project));
  const quiet = seen.filter((c) => c.state !== 'waiting' && c.state !== 'running');
  const parts: [string, Chat[]][] = [
    ['Needs you', list.filter((c) => c.state === 'waiting')],
    ['Working now', seen.filter((c) => c.state === 'running').slice(0, NOW)],
    // In one project the list below begins with the same chats.
    ['Recent', new Set(seen.map((c) => c.projectId ?? c.project)).size > 1 ? quiet.slice(0, RECENT) : []],
  ];
  return parts.filter(([, some]) => some.length).map(([title, some]) => (
    <section key={title} className="home-now" aria-label={title}>
      <h2 className="section-head">{title}</h2>
      {some.map((c) => <ChatRow key={c.id} chat={c} current={chatId === c.id} machines={machines} conflict={conflicts?.get(c.id)} hit={c.project}
        source={source} onOpen={onOpen} onChanged={onChanged} />)}
    </section>
  ));
}

export const Sidebar = memo(function Sidebar({ collapsed = false, phone = false, chats, projects, searchContent, width, view, chatId, onNavigate, onOpenChat, onSettings, onNewChatIn, onArchive, onDeleteChats, source, onChanged, chatsError, conflicts, jakeWaits = false, jakeMood = 'watching', jakeOutfit, jakeLine }:  {
  /** True when the sidebar shows icons only; the nav rows then need a tooltip for their name. */
  collapsed?: boolean;
  /** On a phone this is Home, the screen Noyce opens with. */
  phone?: boolean;
  /** Predicted merge conflicts by worktree session id. */
  conflicts?: Map<string, ConflictEntry>;
  chats: Chat[] | null;
  /** Jake needs the person: a dot on his row. */
  jakeWaits?: boolean;
  jakeMood?: JakeMood;
  jakeOutfit?: string;
  /** What he is at, in words, for who does not see his clothes. */
  jakeLine?: string;
  source: Source;
  /** Why the chat list could not be read. */
  chatsError?: string;
  onChanged: (id: string, action: string, until?: string) => Promise<unknown>;
  /** Finds chats by what was said in them (the desktop searches its local history). */
  searchContent?: (query: string) => Promise<{ id: string; snippet: string }[]>;
  width: number;
  view: string;
  chatId: string | null;
  onNavigate: (view: string) => void;
  onOpenChat: (id: string) => void;
  onSettings: () => void;
  projects: Project[];
  onNewChatIn: (p: Project) => void;
  onArchive: (p: Project, archived: boolean) => void;
  onDeleteChats: (chats: Chat[], options?: DeleteChatOptions) => void;
}) {
  const [allDevices, setAllDevices] = useState(false);
  const [archivedChats, setArchivedChats] = useState(false);
  const [snoozedChats, setSnoozedChats] = useState(false);
  const [showTemp, setShowTemp] = usePref('show-temp-folders', false);
  const [showArchived, setShowArchived] = usePref('show-archived-projects', false);
  const [showWorkers, setShowWorkers] = usePref('show-worker-chats', false);
  const [agentFilter, setAgentFilter] = usePref('sidebar-agent', 'all');
  const [stateFilter, setStateFilter] = usePref('sidebar-state', 'all');
  const [sort, setSort] = usePref<'recent' | 'name'>('sidebar-sort', 'recent');
  const [query, setQuery] = useState('');
  const [filterOpen, setFilterOpen] = useState(false);
  const [projectLimit, setProjectLimit] = useState(PROJECT_PAGE);
  const filtering = agentFilter !== 'all' || stateFilter !== 'all' || query.trim() !== '';
  const clearFilters = () => { setAgentFilter('all'); setStateFilter('all'); setQuery(''); };
  const sharing = source.remoteSharing?.();
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [found, setFound] = useState<Map<string, string>>(new Map());
  const [searchFailed, setSearchFailed] = useState(false);
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<Group | null>(null);
  const [deleteEverywhere, setDeleteEverywhere] = useState(false);
  const inCopies = useStillInCopies(source, confirm && confirm.chats.map((c) => c.id));
  useEffect(() => {
    if (!menuFor) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !(e.target as HTMLElement).closest('.folder-menu')) setMenuFor(null);
    };
    window.addEventListener('pointerdown', close);
    window.addEventListener('keydown', close);
    return () => { window.removeEventListener('pointerdown', close); window.removeEventListener('keydown', close); };
  }, [menuFor]);
  // Message text is searched on the desktop once you stop typing; titles filter instantly.
  useEffect(() => {
    const q = query.trim();
    setSearchFailed(false);
    if (!searchContent || q.length < 2) { setFound(new Map()); return; }
    let live = true;
    const timer = window.setTimeout(() => {
      searchContent(q).then((hits) => { if (live) setFound(new Map(hits.map((h) => [h.id, h.snippet]))); }).catch(() => { if (live) { setFound(new Map()); setSearchFailed(true); } });
    }, 250);
    return () => { live = false; window.clearTimeout(timer); };
  }, [query, searchContent]);
  // A chat's project by its id. A chat listed before its transcript (or from an older desktop)
  // has none: then by its folder, then by name, the newest project winning a shared name.
  const ownerOf = useMemo(() => {
    const newestLast = [...projects].reverse();
    const byId = new Map(projects.map((p) => [p.id, p]));
    const byFolder = new Map(newestLast.map((p) => [trustFolder(p), p]));
    const byName = new Map(newestLast.map((p) => [p.name, p]));
    return (c: Chat) => (c.projectId ? byId.get(c.projectId) : (c.workspace && byFolder.get(c.workspace)) || byName.get(c.project));
  }, [projects]);
  // Chats on an SSH machine name it under their title; the list is read only when there are some.
  const anyRemote = useMemo(() => (chats || []).some((c) => isRemoteChat(c)), [chats]);
  const { inventory: machines } = useMachines(source, { enabled: anyRemote, pollMs: anyRemote ? 15000 : undefined });

  const linked = useSharedChats(source, allDevices && !collapsed, query.trim(), agentFilter);
  const peers = useMemo(() => {
    const rows = new Map<string, { chat: Chat; machine: SharedHost['machine'] }>();
    for (const { machine, list } of linked.hosts ?? []) {
      if (list?.page !== linked.page) continue;
      for (const row of list.sessions) {
        const chat = chatFromRow(row);
        const id = farChatId(machine.id, chat.id);
        rows.set(id, { machine, chat: { ...chat, id } });
      }
    }
    return rows;
  }, [linked.hosts, linked.page]);
  const deviceName = source.connection?.desktopName || 'This device';

  const { groups, hiddenTemp, hiddenArchived, snoozed } = useMemo(() => {
    const q = query.trim().toLowerCase();
    const map = new Map<string, Group>();
    let snoozed = 0;
    for (const c of [...(chats ?? []), ...Array.from(peers.values(), (it) => it.chat)]) {
      const peer = peers.get(c.id);
      if (!shouldShowInSidebar(c, { archivedChats, showWorkers })) continue;
      if (!archivedChats && isSnoozed(c)) {
        snoozed += 1;
        if (!snoozedChats) continue;
      } else if (snoozedChats) continue;
      if (agentFilter !== 'all' && c.agent !== agentFilter) continue;
      if (stateFilter !== 'all' && c.state !== stateFilter) continue;
      if (q && !`${workerChatTitle(c)} ${c.project}`.toLowerCase().includes(q) && !found.has(c.id)) continue;
      const owner = peer ? undefined : ownerOf(c);
      // Merge a peer row into the matching local project when it has the same project ID.
      // Otherwise keep the peer's project separate, even when the names are the same.
      const localKey = `${owner?.id ?? c.projectId ?? ''}\n${c.project}`;
      const key = peer && (!c.projectId || !map.has(localKey))
        ? `peer:${peer.machine.id}:${localKey}`
        : localKey;
      const g = map.get(key) || { key, project: c.project, owner, chats: [], latest: 0 };
      g.chats.push(c);
      g.latest = Math.max(g.latest, Date.parse(c.lastAt) || 0);
      map.set(key, g);
    }
    const all = [...map.values()].sort((a, b) => (sort === 'name' ? a.project.localeCompare(b.project) : b.latest - a.latest));
    for (const g of all) g.chats.sort(byPlace);
    const isTemp = (g: Group) => isHiddenProject(g.project);
    const isArchived = (g: Group) => Boolean(g.owner?.archived);
    const shown = all.filter((g) => (showTemp || !isTemp(g)) && (showArchived || !isArchived(g)));
    // A name two shown projects share gets where each lives: "noyce · this computer", "noyce · build-vm";
    // two in one place get the folder each sits in: "api · ~/oss", "api · ~/work".
    const named = new Map<string, number>();
    const placed = new Map<string, number>();
    for (const g of shown) {
      named.set(g.project, (named.get(g.project) ?? 0) + 1);
      const key = `${g.project}\n${placeName(g.owner)}`;
      placed.set(key, (placed.get(key) ?? 0) + 1);
    }
    return {
      groups: shown.map((g) => {
        if ((named.get(g.project) ?? 0) < 2) return g;
        const byFolder = (placed.get(`${g.project}\n${placeName(g.owner)}`) ?? 0) > 1;
        const where = peers.get(g.chats[0]?.id)?.machine.name ?? (byFolder ? parentFolder(g.owner) : placeName(g.owner));
        return { ...g, where, at: where && `${byFolder ? 'in' : 'on'} ${where}` };
      }),
      hiddenTemp: showTemp ? 0 : all.filter(isTemp).length,
      hiddenArchived: showArchived ? 0 : all.filter((g) => !isTemp(g) && isArchived(g)).length,
      snoozed,
    };
  }, [chats, peers, archivedChats, snoozedChats, showTemp, showArchived, showWorkers, ownerOf, agentFilter, stateFilter, query, sort, found]);
  useEffect(() => setProjectLimit(PROJECT_PAGE), [agentFilter, stateFilter, query, sort]);
  useEffect(() => {
    if (!filterOpen) return;
    const close = (e: Event) => { if (e instanceof KeyboardEvent ? e.key === 'Escape' : !(e.target as HTMLElement).closest('.filter-menu, .filter-btn')) setFilterOpen(false); };
    window.addEventListener('pointerdown', close); window.addEventListener('keydown', close);
    return () => { window.removeEventListener('pointerdown', close); window.removeEventListener('keydown', close); };
  }, [filterOpen]);
  // Closed too: the list fades out as it is, and Settings below it stays where it was.
  // Every chat with a dot, read again as time passes: a dot goes out with no news from the source.
  const dotted = useTicking(() => groups.flatMap((g) => g.chats.filter((c) => dotState(c) !== 'none').map((c) => c.id)).join('\n'));
  const withDot = new Set(dotted.split('\n'));
  const active = phone || archivedChats || snoozedChats ? [] : groups
    .flatMap((group) => group.chats)
    .filter((chat) => withDot.has(chat.id))
    .sort((a, b) => Number(b.state === 'waiting') - Number(a.state === 'waiting') || byPlace(a, b));
  const activeIds = new Set(active.map(c => c.id));
  const listed = groups.filter((g, i) => i < projectLimit || g.chats.some((c) => c.pinned));
  const nav = useRef<HTMLElement>(null);
  usePopoverFocus(filterOpen, () => nav.current?.querySelector<HTMLElement>('.filter-menu'));
  usePopoverFocus(menuFor, () => nav.current?.querySelector<HTMLElement>('.folder-menu[role="menu"]'));

  return (
    <nav ref={nav} className="sidebar" style={{ width }} aria-label="Projects and chats">
      <button type="button" className="nav-row" title={collapsed ? "New chat" : undefined} aria-label="New chat" aria-current={view === 'home' ? 'page' : undefined} onClick={() => onNavigate('home')}>
        <Icon name="plus" size={18} /><span className="nav-label">New chat</span>
      </button>
      {phone && <NowOnHome chats={chats} chatId={chatId} machines={machines} conflicts={conflicts} source={source} onOpen={onOpenChat} onChanged={onChanged} />}
      <div className="nav-rows">
        <button type="button" className="nav-row" data-tab title={collapsed ? "Jake" : undefined} aria-label={jakeWaits ? 'Jake, needs you' : 'Jake'} aria-description={jakeLine} aria-current={view === 'jake' ? 'page' : undefined} onClick={() => onNavigate('jake')}><span className="jake-spot" data-waits={jakeWaits || undefined}><JakeFace mood={jakeMood} outfit={jakeOutfit} size={18} close /></span><span className="nav-label">Jake</span></button>
        <button type="button" className="nav-row" title={collapsed ? "Insights" : undefined} aria-label="Insights" aria-current={view === 'insights' ? 'page' : undefined} onClick={() => onNavigate('insights')}><Icon name="insights" size={18} /><span className="nav-label">Insights</span></button>
        <button type="button" className="nav-row" title={collapsed ? "Running" : undefined} aria-label="Running" aria-current={view === 'running' ? 'page' : undefined} onClick={() => onNavigate('running')}><Icon name="running" size={18} /><span className="nav-label">Running</span></button>
        <button type="button" className="nav-row" title={collapsed ? "Automations" : undefined} aria-label="Automations" aria-current={view === 'automations' ? 'page' : undefined} onClick={() => onNavigate('automations')}><Icon name="clock" size={18} /><span className="nav-label">Automations</span></button>
        {browserHere(source) && <button type="button" className="nav-row" title={collapsed ? "Browser" : undefined} aria-label="Browser" aria-current={view === 'browser' ? 'page' : undefined} onClick={() => onNavigate('browser')}><Icon name="globe" size={18} /><span className="nav-label">Browser</span></button>}
        <button type="button" className="nav-row" data-tab title={collapsed ? "Tasks" : undefined} aria-label="Tasks" aria-current={view === 'tasks' ? 'page' : undefined} onClick={() => onNavigate('tasks')}><Icon name="issue" size={18} /><span className="nav-label">Tasks</span></button>
        <button type="button" className="nav-row" title={collapsed ? "Pull requests" : undefined} aria-label="Pull requests" aria-current={view === 'pulls' ? 'page' : undefined} onClick={() => onNavigate('pulls')}><Icon name="pull" size={18} /><span className="nav-label">Pull requests</span></button>
        {phone && <button type="button" className="nav-row" aria-current={view === 'hosts' ? 'page' : undefined} onClick={() => onNavigate('hosts')}><Icon name="computer" size={18} /><span className="nav-label">Hosts</span></button>}
      </div>

      <div className="sidebar-tree-wrap">
      <div className="chat-scope">
        <Icon name="computer" size={16} />
        <Select aria-label="Chat computers" value={allDevices ? 'all' : 'local'} onValueChange={(value) => setAllDevices(value === 'all')}>
          <SelectOption value="local">This computer</SelectOption>
          <SelectOption value="all">All computers</SelectOption>
        </Select>
      </div>
      {active.length > 0 && (
        <section className="active-chats" aria-label="Active chats">
          <div className="section-head">Active chats <small>{active.length}</small></div>
          <div className="active-list">
            {active.map((c) => (
              <ChatRow key={c.id} chat={c} current={chatId === c.id || Boolean(chatId && chatId === c.hostedId)}
                machines={machines} peer={peers.has(c.id)} source={source} onOpen={onOpenChat} onChanged={onChanged}
                hit={c.state === 'waiting' ? 'Needs you' : [c.project, peers.get(c.id)?.machine.name].filter(Boolean).join(' · ')} />
            ))}
          </div>
        </section>
      )}
      <div className="section-head">
        <span>{archivedChats ? 'Archived chats' : snoozedChats ? 'Snoozed chats' : 'Projects'}</span>
        <button type="button" className="btn" aria-pressed={archivedChats || snoozedChats} onClick={() => { setArchivedChats(!archivedChats && !snoozedChats); setSnoozedChats(false); }}>
          {archivedChats || snoozedChats ? 'Active chats' : 'Archived'}
        </button>
        <button type="button" className="icon-btn filter-btn" data-on={filtering || undefined} aria-label="Filter and sort chats" aria-haspopup="dialog" aria-expanded={filterOpen} onClick={() => setFilterOpen((v) => !v)}>
          <Icon name="filter" size={15} />
        </button>
        {filterOpen && (
          <div className="menu filter-menu" role="dialog" aria-label="Filter and sort chats">
            <input className="filter-search" type="search" placeholder="Search chats" aria-label="Search chats" value={query} onChange={(e) => setQuery(e.target.value)} />
            <div className="label">Agent</div>
            <div className="filter-pills">{AGENTS.map(([v, l]) => <button key={v} type="button" className="pill-btn" aria-pressed={agentFilter === v} onClick={() => setAgentFilter(v)}>{l}</button>)}</div>
            <div className="label">Status</div>
            <div className="filter-pills">{STATES.map(([v, l]) => <button key={v} type="button" className="pill-btn" aria-pressed={stateFilter === v} onClick={() => setStateFilter(v)}>{l}</button>)}</div>
            <div className="label">Sort projects</div>
            <div className="filter-pills">{([['recent', 'Most recent'], ['name', 'Name']] as const).map(([v, l]) => <button key={v} type="button" className="pill-btn" aria-pressed={sort === v} onClick={() => setSort(v)}>{l}</button>)}</div>
            <hr />
            <label className="menu-item check-item"><input className="control-check" type="checkbox" checked={showArchived} onChange={(e) => setShowArchived(e.target.checked)} /><span className="grow">Show archived projects</span></label>
            <label className="menu-item check-item"><input className="control-check" type="checkbox" checked={showTemp} onChange={(e) => setShowTemp(e.target.checked)} /><span className="grow">Show scratch, temp and agent folders</span></label>
            <label className="menu-item check-item"><input className="control-check" type="checkbox" checked={showWorkers} onChange={(e) => setShowWorkers(e.target.checked)} /><span className="grow">Show worker chats</span></label>
            {filtering && <button type="button" className="menu-item" onClick={clearFilters}><span className="grow">Clear filters</span></button>}
          </div>
        )}
      </div>

      <div className="tree">
        <LoadingState loading={chats === null} error={chats === null ? chatsError : ''} what="your chats" onRetry={() => announceChange(source, ['chats'])} compact skeleton={<SkRows n={9} />} />
        {chats !== null && groups.length === 0 && (!allDevices || (linked.hosts !== null && !linked.error)) && (filtering
          ? <EmptyState size="inline" title="No chats match." reason={searchFailed ? 'Messages could not be searched, only titles.' : undefined}
            action={<button type="button" className="btn sm" onClick={clearFilters}>Clear filters</button>} />
          : archivedChats ? <EmptyState size="inline" title="No archived chats." />
            : snoozedChats ? <EmptyState size="inline" title="No snoozed chats." />
            : snoozed > 0 ? <EmptyState size="inline" title="Your chats are snoozed." />
            : hiddenTemp + hiddenArchived > 0 ? <EmptyState size="inline" title="Your chats are in hidden folders." />
              : <EmptyState size="inline" title={allDevices ? 'No chats on this page.' : emptyChatListText(sharing?.unshared ?? 0, sharing?.failed)}
                action={sharing?.failed && <button type="button" className="btn sm outline" onClick={() => announceChange(source, ['chats'])}>Try again</button>} />)}
        {listed.map((g, i) => {
          // A pinned chat is always in sight: its project is shown, open, with all its pins.
          const history = g.chats.filter(c => !activeIds.has(c.id));
          const pins = history.filter((c) => c.pinned).length;
          const first = Math.max(PER_PROJECT, pins);
          const isOpen = open[g.key] ?? (filtering || i < 3 || pins > 0);
          const list = expanded[g.key] ? history : history.slice(0, first);
          const owner = g.owner;
          const name = g.at ? `${g.project} ${g.at}` : g.project;
          return (
            <div key={g.key}>
              <div className="folder-row">
                <button type="button" className="folder" aria-expanded={isOpen} onClick={() => setOpen({ ...open, [g.key]: !isOpen })}>
                  <Icon name="folder" />
                  <span className="title ellipsis grow">{g.project}{g.where ? <span className="faint"> · {g.where}</span> : null}{owner?.archived ? <span className="faint"> · archived</span> : null}</span>
                </button>
                {owner && (
                  <span className="folder-actions">
                    <button type="button" className="icon-btn" aria-label={`New chat in ${name}`} onClick={() => onNewChatIn(owner)}><Icon name="plus" size={15} /></button>
                    <button type="button" className="icon-btn" aria-label={`More for ${name}`} aria-haspopup="menu" aria-expanded={menuFor === g.key} onClick={() => setMenuFor(menuFor === g.key ? null : g.key)}><Icon name="more" size={15} /></button>
                  </span>
                )}
                {menuFor === g.key && owner && (
                  <div className="menu folder-menu" role="menu" aria-label={`More for ${name}`} style={{ right: 4, top: 34, minWidth: 220 }} onKeyDown={(e) => onMenuKey(e, () => setMenuFor(null))}>
                    <button type="button" role="menuitem" className="menu-item" onClick={() => { setMenuFor(null); openProjectTrust(trustFolder(owner), owner.name); }}>
                      <Icon name="shield" size={15} /><span className="grow">Project trust...</span>
                    </button>
                    <button type="button" role="menuitem" className="menu-item" onClick={() => { setMenuFor(null); onArchive(owner, !owner.archived); }}>
                      <span className="grow">{owner.archived ? 'Restore project' : 'Archive project'}</span>
                    </button>
                    <button type="button" role="menuitem" className="menu-item danger" onClick={() => { setMenuFor(null); setDeleteEverywhere(false); setConfirm({ ...g, chats: g.chats.filter((chat) => !peers.has(chat.id)) }); }}>
                      <span className="grow">Delete chats...</span>
                    </button>
                  </div>
                )}
              </div>
              {isOpen && list.map((c) => (
                <ChatRow key={c.id} chat={c} current={chatId === c.id || Boolean(chatId && chatId === c.hostedId)} machines={machines}
                  conflict={conflicts?.get(c.id) ?? (c.hostedId ? conflicts?.get(c.hostedId) : undefined)} hit={found.get(c.id)}
                  device={allDevices ? peers.get(c.id)?.machine.name ?? deviceName : undefined} peer={peers.has(c.id)}
                  source={source} onOpen={onOpenChat} onChanged={onChanged} />
              ))}
              {isOpen && history.length > first && !expanded[g.key] && (
                <button type="button" className="hidden-note" style={{ paddingLeft: 40 }} onClick={() => setExpanded({ ...expanded, [g.key]: true })}>
                  Show {history.length - first} more
                </button>
              )}
            </div>
          );
        })}
        {allDevices && (
          <>
            <LoadingState loading={!linked.hosts && !linked.error} error={linked.error} what="shared chats"
              onRetry={linked.retry} compact skeleton={<SkRows n={3} />} />
            {linked.hosts?.some((host) => host.error) && <div className="shared-chats-note" role="status">
              Shared chats unavailable on {linked.hosts.filter((host) => host.error).map((host) => host.machine.name).join(', ')}.
            </div>}
            {(linked.page > 1 || linked.page < linked.pages) && <div className="section-head">
              <span>Other devices · {linked.page} of {Math.max(linked.page, linked.pages)}</span>
              <button type="button" className="btn" disabled={linked.page === 1} onClick={() => linked.turnPage(-1)}>Previous</button>
              <button type="button" className="btn" disabled={linked.page >= linked.pages} onClick={() => linked.turnPage(1)}>Next</button>
            </div>}
          </>
        )}
        {groups.length > listed.length && (
          <button type="button" className="hidden-note" onClick={() => setProjectLimit((n) => n + PROJECT_PAGE)}>Show {Math.min(PROJECT_PAGE, groups.length - listed.length)} more projects</button>
        )}
        {snoozed > 0 && !snoozedChats && (
          <button type="button" className="hidden-note" onClick={() => setSnoozedChats(true)}>{snoozed} snoozed {snoozed === 1 ? 'chat' : 'chats'}</button>
        )}
        {(hiddenTemp > 0 || hiddenArchived > 0) && (
          <button type="button" className="hidden-note" onClick={() => setFilterOpen(true)}>
            {[hiddenArchived ? `${hiddenArchived} archived` : '', hiddenTemp ? `${hiddenTemp} scratch or temp` : ''].filter(Boolean).join(' and ')} {hiddenTemp + hiddenArchived === 1 ? 'folder' : 'folders'} hidden
          </button>
        )}
      </div>
      </div>

      <button type="button" className="nav-row" data-tab title={collapsed ? "Settings" : undefined} aria-label="Settings" style={{ height: 40 }} onClick={onSettings}><Icon name="settings" size={18} /><span className="nav-label">Settings</span></button>
      {confirm && (
        <Confirm
          title={`Delete ${confirm.chats.length} ${confirm.chats.length === 1 ? 'chat' : 'chats'} in ${confirm.project}${confirm.at ? ` ${confirm.at}` : ''}?`}
          body={(deleteEverywhere
            ? `Their messages are removed from Noyce${confirm.chats.some((c) => c.state === 'running' || c.state === 'waiting') ? ', any running agent is stopped first,' : ''} and the agents' local history files on this computer are deleted. Your usage totals, repository files and worktrees stay in place.`
            : `Their messages are removed from Noyce${confirm.chats.some((c) => c.state === 'running' || c.state === 'waiting') ? ', and any agent still running is stopped first' : ''}. Your usage totals stay the same. The agents keep their own history, and your repository files and worktrees stay in place.`) + inCopies}
          action={deleteEverywhere ? 'Delete everywhere' : 'Delete chats'}
          onCancel={() => { setConfirm(null); setDeleteEverywhere(false); }}
          onConfirm={() => { onDeleteChats(confirm.chats, deleteEverywhere ? { deleteEverywhere: true } : undefined); setConfirm(null); setDeleteEverywhere(false); }}
        >
          <label className="menu-item check-item confirm-check">
            <input className="control-check" type="checkbox" checked={deleteEverywhere} onChange={(e) => setDeleteEverywhere(e.target.checked)} />
            <span className="grow">Also delete agent&apos;s local history</span>
          </label>
        </Confirm>
      )}
    </nav>
  );
});

type SharedHost = {
  machine: { id: string; name: string };
  list?: { sessions: RawSession[]; page: number; total_pages: number };
  error?: string;
};

function useSharedChats(source: Source, enabled: boolean, search: string, agent: string) {
  const hostId = source.connection?.desktopId;
  const [position, setPosition] = useState({ hostId, search, agent, page: 1 });
  const page = position.hostId === hostId && position.search === search && position.agent === agent ? position.page : 1;
  const [retry, setRetry] = useState(0);
  const [result, setResult] = useState<{ hostId?: string; search: string; agent: string; page: number; hosts: SharedHost[] } | null>(null);
  const [error, setError] = useState('');
  const hosts = enabled && result?.hostId === hostId && result?.search === search && result.agent === agent && result.page === page ? result.hosts : null;

  useEffect(() => {
    setError('');
    if (!enabled) {
      setResult(null);
      setPosition({ hostId, search, agent, page: 1 });
      return;
    }
    let active = true;
    let pending = false;
    const load = async () => {
      if (pending || document.hidden) return;
      pending = true;
      try {
        const reply = await askJake<{ hosts: SharedHost[] }>(source, 'shared_chats', { page, search, agent });
        if (active) { setResult({ hostId, search, agent, page, hosts: reply.hosts }); setError(''); }
      } catch (failure) {
        if (active) { setResult(null); setError(failure instanceof Error ? failure.message : 'Shared chats are unavailable.'); }
      } finally { pending = false; }
    };
    const initial = window.setTimeout(load, search ? 250 : 0);
    const timer = window.setInterval(load, 20_000);
    document.addEventListener('visibilitychange', load);
    return () => {
      active = false;
      window.clearTimeout(initial);
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', load);
    };
  }, [source, enabled, hostId, search, agent, page, retry]);

  return {
    hosts, page, error,
    pages: Math.max(1, ...(hosts ?? []).map((host) => host.list?.total_pages ?? 1)),
    retry: () => setRetry((value) => value + 1),
    turnPage: (delta: number) => setPosition({ hostId, search, agent, page: page + delta }),
  };
}
