import { useCallback, useEffect, useId, useRef, useState } from 'react';
import type { Chat, Model, Project, Source } from '../data/source';
import { BrandIcon } from '../ui/BrandIcon';
import { Icon } from '../ui/Icon';
import { EmptyState, StatusBadge } from '../ui/Primitives';
import { Select, SelectOption } from '../ui/Select';
import { LoadError, SkRows } from '../ui/Skeleton';
import { announceChange } from '../data/changes';
import { onRovingKey } from '../ui/roving';
import { explainServiceError } from '../ui/service-error';
import { REMOTE_AGENTS, type Machine } from '../data/machines';
import { RunsOnSelect, useSshMachines } from '../ui/RunsOn';
import { isRemoteProject } from '../data/new-chat-place';
import { originOfWorkspace } from '../data/limits-origin';
import { type CliProfile, type TerminalCli, automationAgentOptions, usesAgentDefaults } from './automations/scheduleForm';
import { branchNameForIssue, initialPromptForIssue, jiraLink, jiraStatusTone, jiraUpdated, searchJiraIssues, type JiraIssue } from '../ui/jira';

/**
 * Tasks: one place to pick up work from GitHub issues, Linear and Jira. Each source keeps its own
 * filters (GitHub reads the chosen project's repository; Linear and Jira read the whole account),
 * and a picked task starts a chat, a chat in its own worktree, or goes to a chat already open.
 */

type Provider = 'github' | 'linear' | 'jira';
type StateFilter = 'open' | 'closed' | 'all';

interface Item {
  provider: Provider;
  key: string;
  title: string;
  status: string;
  assignee: string;
  body: string;
  url: string;
  labels: string[];
  updated: string;
  jira?: JiraIssue;
}

interface DaemonTask {
  id: string; key: string; provider: 'github' | 'linear'; title: string; summary: string; state: string;
  url: string | null; labels: string[]; assignee: string | null; updated_at: string;
}

const PROVIDERS: Array<[Provider, string]> = [['github', 'GitHub'], ['linear', 'Linear'], ['jira', 'Jira']];
const SETTINGS: Record<Provider, string> = { github: 'GitHub', linear: 'Linear', jira: 'Jira' };
const AGENTS: Array<[string, string]> = REMOTE_AGENTS.map((a) => [a.agent, a.name]);
const PAGE = 20;
const PROVIDER_KEY = 'noyce.tasks.provider';

function safeUrl(url: string, provider: Provider): string {
  if (!url) return '';
  const ok = provider === 'github' ? url.startsWith('https://github.com/') : provider === 'linear' ? url.startsWith('https://linear.app/') : url.startsWith('https://');
  return ok ? url : '';
}

function fromDaemon(t: DaemonTask): Item {
  return { provider: t.provider, key: t.key, title: t.title, status: t.state, assignee: t.assignee || '', body: t.summary || '', url: t.url || '', labels: t.labels || [], updated: t.updated_at || '' };
}

function fromJira(i: JiraIssue): Item {
  return { provider: 'jira', key: i.key, title: i.summary, status: i.status, assignee: i.assignee || '', body: i.description || '', url: i.url || '', labels: [], updated: i.updated || '', jira: i };
}

function tone(item: Item): 'ok' | 'warn' | 'neutral' | 'danger' | 'info' {
  if (item.jira) return jiraStatusTone(item.status) as 'ok' | 'warn' | 'neutral' | 'danger' | 'info';
  const s = item.status.toLowerCase();
  if (/done|closed|complete|merged/.test(s)) return 'ok';
  if (/cancel/.test(s)) return 'neutral';
  if (/progress|review|started/.test(s)) return 'info';
  return 'neutral';
}

function updatedLabel(iso: string): string {
  if (!iso) return '';
  return jiraUpdated(iso);
}

export function Tasks({ source, projects: read, projectsFailed, chats, initialProvider, onOpenChat, onOpenSettings, onNotice }: {
  source: Source;
  /** `null` until the list was read. */
  projects: Project[] | null;
  projectsFailed?: boolean;
  chats: Chat[] | null;
  initialProvider?: Provider;
  onOpenChat: (id: string) => void;
  onOpenSettings: (section: string) => void;
  onNotice: (message: string) => void;
}) {
  const uid = useId();
  const [provider, setProvider] = useState<Provider>(() => {
    if (initialProvider) return initialProvider;
    const saved = typeof localStorage !== 'undefined' ? localStorage.getItem(PROVIDER_KEY) : null;
    return saved === 'linear' || saved === 'jira' || saved === 'github' ? saved : 'github';
  });
  // Folders on this computer and in WSL; a task on an SSH machine starts in that machine's folder.
  const projects = read ?? [];
  const live = projects.filter((p) => !p.archived && p.folder && !isRemoteProject(p));
  const [folder, setFolder] = useState(() => live[0]?.folder || '');
  const [mine, setMine] = useState(true);
  const [stateFilter, setStateFilter] = useState<StateFilter>('open');
  const [query, setQuery] = useState('');
  const [applied, setApplied] = useState('');
  const [page, setPage] = useState(0);
  const [items, setItems] = useState<Item[] | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [unavailable, setUnavailable] = useState('');
  const [stale, setStale] = useState('');
  const [selected, setSelected] = useState<Item | null>(null);
  const [agent, setAgent] = useState(AGENTS[0][0]);
  const [installedClis, setInstalledClis] = useState<TerminalCli[]>([]);
  const [cliProfiles, setCliProfiles] = useState<CliProfile[]>([]);
  // Where the chat runs: '' is this computer (or WSL, by the project folder), else an SSH machine.
  const machines = useSshMachines(source);
  const [runOn, setRunOn] = useState('');
  const machine = machines.find((m) => m.id === runOn) ?? null;
  const folderOrigin = machine ? '' : originOfWorkspace(folder);
  useEffect(() => {
    let alive = true;
    source.command({ type: 'generic_clis', ...(folderOrigin ? { origin: folderOrigin } : {}) }, 'generic_clis', 5000)
      .then((reply) => {
        if (!alive) return;
        setInstalledClis(Array.isArray(reply.clis) ? (reply.clis as TerminalCli[]) : []);
        setCliProfiles(Array.isArray(reply.profiles) ? (reply.profiles as CliProfile[]) : []);
      })
      .catch(() => { if (alive) setInstalledClis([]); });
    return () => { alive = false; };
  }, [source, folderOrigin]);
  const agentChoices = automationAgentOptions({ machineAgents: machine ? machine.agents : null, installedClis, cliProfiles, currentAgent: agent });
  useEffect(() => {
    if (machine && !agent.startsWith('cli:') && !machine.agents.includes(agent) && agentChoices[0]) { setAgent(agentChoices[0][0]); setModel(''); }
  }, [machine, agent, agentChoices]);
  const [models, setModels] = useState<Model[]>([]);
  const [model, setModel] = useState('');
  const [target, setTarget] = useState('');
  const [busy, setBusy] = useState<'' | 'chat' | 'worktree' | 'send'>('');
  const [actionError, setActionError] = useState('');
  const [retry, setRetry] = useState<(() => void) | null>(null);
  const [branch, setBranch] = useState('');
  const request = useRef(0);
  const previewRef = useRef<HTMLElement>(null);

  useEffect(() => { if (!folder && live[0]?.folder) setFolder(live[0].folder); }, [folder, live]);
  useEffect(() => { try { localStorage.setItem(PROVIDER_KEY, provider); } catch { /* private mode */ } }, [provider]);
  useEffect(() => {
    let alive = true;
    source.models().then((list) => { if (alive) setModels(list); }).catch(() => { if (alive) setModels([]); });
    return () => { alive = false; };
  }, [source]);

  const load = useCallback(async () => {
    const ticket = ++request.current;
    // A new source or filter never shows the previous list under its heading.
    setLoading(true); setError(''); setUnavailable(''); setStale(''); setActionError('');
    try {
      if (provider === 'jira') {
        const issues = await searchJiraIssues(source, { q: applied, mine });
        if (ticket !== request.current) return;
        setItems(issues.map(fromJira));
        setHasMore(false);
        return;
      }
      // Said below: which of no project, still reading or not connected it is.
      if (provider === 'github' && !folder) { setItems([]); setHasMore(false); return; }
      const reply = await source.command({
        type: 'tasks', provider, state: stateFilter, query: applied, page, page_size: PAGE, mine,
        ...(provider === 'github' ? { repo_path: folder } : {}),
      }, 'tasks', 20000);
      if (ticket !== request.current) return;
      if (typeof reply.unavailable === 'string' && reply.unavailable) { setItems([]); setHasMore(false); setUnavailable(reply.unavailable); return; }
      if (typeof reply.error === 'string' && reply.error) { setItems([]); setHasMore(false); setError(reply.error); return; }
      setItems(Array.isArray(reply.tasks) ? (reply.tasks as DaemonTask[]).map(fromDaemon) : []);
      setHasMore(reply.has_more === true);
      if (reply.stale === true) setStale(typeof reply.warning === 'string' ? reply.warning : 'Could not refresh.');
    } catch (e) {
      if (ticket !== request.current) return;
      setItems([]); setHasMore(false);
      setError(explainServiceError(e, SETTINGS[provider], `${SETTINGS[provider]} did not answer.`).text);
    } finally {
      if (ticket === request.current) setLoading(false);
    }
  }, [applied, folder, mine, page, provider, source, stateFilter]);

  useEffect(() => { setItems(null); setSelected(null); }, [provider, folder]);
  useEffect(() => { void load(); }, [load]);
  useEffect(() => {
    setSelected((prev) => (prev && items?.some((i) => i.key === prev.key) ? prev : items?.[0] ?? null));
  }, [items]);

  useEffect(() => {
    let alive = true;
    setBranch(''); setActionError(''); setRetry(null);
    if (selected) void prepare(selected).then((r) => { if (alive) setBranch(r.branch); });
    return () => { alive = false; };
    // prepare reads only the item and the source.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selected]);

  const pickProvider = (next: Provider) => { setProvider(next); setPage(0); };
  const agentModels = models.filter((m) => m.agent === agent && m.id !== '@default');
  const pickedModel = agentModels.some((m) => m.id === model) ? model : '';
  const openChats = (chats || []).filter((c) => !c.archived && c.managed !== false);

  /** Branch name and first message for a task, from the daemon for GitHub and Linear. */
  const prepare = async (item: Item): Promise<{ branch: string; prompt: string }> => {
    if (item.jira) return { branch: branchNameForIssue(item.key), prompt: initialPromptForIssue(item.jira) };
    try {
      const reply = await source.command({ type: 'task_preview', provider: item.provider, key: item.key, title: item.title, summary: item.body }, 'task_preview', 5000);
      const branch = String(reply.branch || '') || branchNameForIssue(item.key);
      const context = String(reply.context || '');
      return { branch, prompt: context || `${item.key}: ${item.title}${item.body ? `\n\n${item.body}` : ''}${item.url ? `\n\n${item.url}` : ''}` };
    } catch {
      return { branch: branchNameForIssue(item.key), prompt: `${item.key}: ${item.title}${item.body ? `\n\n${item.body}` : ''}${item.url ? `\n\n${item.url}` : ''}` };
    }
  };

  const linkJira = async (chatId: string, item: Item) => {
    if (!item.jira) return;
    const i = item.jira;
    await jiraLink(source, chatId, { key: i.key, summary: i.summary, status: i.status, url: i.url, project_key: i.project_key });
  };

  const startOnMachine = async (item: Item, worktree: boolean, on: Machine) => {
    setBusy(worktree ? 'worktree' : 'chat'); setActionError(''); setRetry(null);
    const { prompt } = await prepare(item);
    let chatId = '';
    try {
      const r = await source.command({ type: 'ssh_launch', target_id: on.id, agent, model: pickedModel || undefined, prompt, worktree, persistent: true }, 'ssh_launched', 120000);
      if (typeof r.session_id !== 'string') throw new Error('Noyce did not return the new chat');
      chatId = r.session_id;
    } catch (e) {
      const why = explainServiceError(e, on.name, 'the chat did not start.').text;
      setActionError(`Could not start a chat for ${item.key} on ${on.name}: ${why}${/[.!?]$/.test(why) ? '' : '.'}`);
      setRetry(() => () => void startOnMachine(item, worktree, on));
      setBusy('');
      return;
    }
    try { await linkJira(chatId, item); } catch { onNotice(`The chat started, but ${item.key} could not be linked to it.`); }
    setBusy('');
    onOpenChat(chatId);
  };

  const start = async (item: Item, worktree: boolean) => {
    if (machine) { await startOnMachine(item, worktree, machine); return; }
    if (!folder) { setActionError('Choose a project folder first, so the chat has somewhere to work.'); return; }
    setBusy(worktree ? 'worktree' : 'chat'); setActionError(''); setRetry(null);
    const { branch, prompt } = await prepare(item);
    let chatId = '';
    try {
      chatId = agent.startsWith('cli:')
        ? await source.launch('generic-cli', folder, undefined, { worktree, ...(worktree ? { branch } : {}), profileId: agent.slice(4) })
        : await source.launch(agent, folder, pickedModel || undefined, { worktree, ...(worktree ? { branch } : {}) });
    } catch (e) {
      const why = explainServiceError(e, 'Noyce', 'the chat did not start.').text;
      setActionError(`Could not start a chat for ${item.key}: ${why}${/[.!?]$/.test(why) ? '' : '.'} Check that the project folder is there${worktree ? ` and that branch ${branch} does not exist yet` : ''}, then try again.`);
      setRetry(() => () => void start(item, worktree));
      setBusy('');
      return;
    }
    // The chat exists from here on: open it even if a later step fails, so a retry never makes a second one.
    let problem = '';
    try { await linkJira(chatId, item); } catch { problem = `The chat started, but ${item.key} could not be linked to it.`; }
    try { await source.send(chatId, prompt); } catch { problem = `The chat started, but the task text could not be sent. Paste ${item.key} into the chat to continue.`; }
    if (problem) onNotice(problem);
    setBusy('');
    onOpenChat(chatId);
  };

  const sendTo = async (item: Item) => {
    if (!target) return;
    setBusy('send'); setActionError(''); setRetry(null);
    try {
      const { prompt } = await prepare(item);
      try { await linkJira(target, item); } catch { /* the text still goes; the link is a convenience */ }
      await source.send(target, prompt);
      onNotice(`Sent ${item.key} to the chat.`);
      onOpenChat(target);
    } catch (e) {
      setActionError(`Could not send ${item.key}: ${explainServiceError(e, 'Noyce', 'the chat did not answer.').text} Nothing was sent; try again.`);
      setRetry(() => () => void sendTo(item));
    } finally {
      setBusy('');
    }
  };

  const listLabel = `${SETTINGS[provider]} issues`;
  const away = source.connection && source.connection.state !== 'ready';
  const homeless = provider === 'github' && !folder;
  const noTasks: Parameters<typeof EmptyState>[0] = homeless
    ? away ? { title: 'Your computer is not connected', reason: 'GitHub issues come from the projects on it.' }
      : { title: 'No projects yet', reason: "GitHub issues come from a project's repository. A folder becomes a project with its first chat.", action: <a className="btn primary" href="#/home">New chat</a> }
    : applied ? { title: 'No issues match', reason: 'Try another word or key.', action: <button type="button" className="btn outline" onClick={() => { setQuery(''); setApplied(''); setPage(0); }}>Clear search</button> }
      : mine ? { title: 'Nothing is assigned to you', action: <button type="button" className="btn outline" onClick={() => { setMine(false); setPage(0); }}>Show every issue</button> }
        : { title: stateFilter === 'closed' ? 'No closed issues yet' : stateFilter === 'all' ? 'No issues yet' : 'No open issues' };

  return (
    <main className="panel page" aria-labelledby={`${uid}-title`}>
      <div className="page-inner tasks-page">
        <div className="page-head"><div><h1 id={`${uid}-title`}>Tasks</h1><p className="set-desc">Pick up an issue from GitHub, Linear or Jira and hand it to an agent.</p></div></div>

        <div className="tasks-sources" role="tablist" aria-label="Task source" onKeyDown={(e) => onRovingKey(e, (i) => pickProvider(PROVIDERS[i][0]))}>
          {PROVIDERS.map(([id, label]) => (
            <button key={id} type="button" role="tab" aria-selected={provider === id} tabIndex={provider === id ? 0 : -1} className="tasks-source" onClick={() => pickProvider(id)}>
              <BrandIcon brand={id} size={15} />{label}
            </button>
          ))}
        </div>

        <form className="tasks-filters" onSubmit={(e) => { e.preventDefault(); setPage(0); setApplied(query.trim()); }}>
          {provider === 'github' && (
            <Select aria-label="Repository" className="tasks-repo" value={folder} disabled={live.length === 0} onValueChange={(next) => { setFolder(next); setPage(0); }}>
              {live.length === 0 ? <SelectOption value="">{source.connection && source.connection.state !== 'ready' ? 'Your computer is not connected' : 'No projects yet'}</SelectOption> : live.map((p) => <SelectOption key={p.id} value={p.folder}>{p.name}</SelectOption>)}
            </Select>
          )}
          <input type="search" className="input grow" aria-label={`Search ${listLabel}`} placeholder={provider === 'github' ? 'Search issues' : provider === 'linear' ? 'Search by title or key (ENG-42)' : 'Search by key or summary'} value={query}
            onChange={(e) => { setQuery(e.target.value); if (!e.target.value) { setPage(0); setApplied(''); } }} />
          <button type="button" className="btn outline tasks-mine" aria-pressed={mine} onClick={() => { setMine((v) => !v); setPage(0); }}>
            <Icon name="user" size={14} />Assigned to me
          </button>
          {provider !== 'jira' && (
            <Select aria-label="Show" value={stateFilter} onValueChange={(v) => { setStateFilter(v as StateFilter); setPage(0); }}>
              <SelectOption value="open">Open</SelectOption>
              <SelectOption value="closed">Closed</SelectOption>
              <SelectOption value="all">All</SelectOption>
            </Select>
          )}
          <button type="button" className="icon-btn" aria-label="Refresh" title="Refresh" disabled={loading} onClick={() => void load()}><Icon name="refresh" size={16} /></button>
        </form>

        {stale && <p className="faint small" role="status">Showing the last list Noyce saw. {stale}</p>}

        <div className="tasks-split">
          <div className="tasks-list" aria-label={listLabel} aria-busy={loading}>
            {(items === null || (homeless && read === null && !projectsFailed && !away)) && <SkRows n={6} icon={false} />}
            {homeless && projectsFailed && !away && <LoadError what="your projects" onRetry={() => announceChange(source, ['projects'])} />}
            {unavailable && (
              <EmptyState title={`${SETTINGS[provider]} is not connected`} reason={unavailable}
                action={<button type="button" className="btn outline" onClick={() => onOpenSettings(SETTINGS[provider])}>Open {SETTINGS[provider]} settings</button>} />
            )}
            {error && (
              <div className="tasks-error" role="alert">
                <p className="error">{error}</p>
                <div className="row-actions">
                  <button type="button" className="btn sm outline" onClick={() => void load()}>Try again</button>
                  <button type="button" className="btn sm outline" onClick={() => onOpenSettings(SETTINGS[provider])}>{SETTINGS[provider]} settings</button>
                </div>
              </div>
            )}
            {items && items.length === 0 && !unavailable && !error && !loading && (!homeless || away || read !== null) && <EmptyState {...noTasks} />}
            {(items || []).map((item) => (
              <button key={`${item.provider}:${item.key}`} type="button" className="tasks-row" aria-pressed={selected?.key === item.key} onClick={() => {
                setSelected(item);
                // Stacked on a narrow screen: bring the preview and its actions into view.
                if (window.matchMedia?.('(max-width: 900px)').matches) requestAnimationFrame(() => previewRef.current?.scrollIntoView({ block: 'start', behavior: 'smooth' }));
              }}>
                <span className="tasks-row-top">
                  <span className="tasks-key">{item.key}</span>
                  <StatusBadge tone={tone(item)}>{item.status}</StatusBadge>
                  {item.assignee && <span className="faint tasks-who">{item.assignee}</span>}
                </span>
                <span className="tasks-title" title={item.title}>{item.title}</span>
              </button>
            ))}
            {(page > 0 || hasMore) && (
              <div className="tasks-pager">
                <button type="button" className="btn sm outline" disabled={page === 0 || loading} onClick={() => setPage((p) => Math.max(0, p - 1))}>Previous</button>
                <span className="faint small">Page {page + 1}</span>
                <button type="button" className="btn sm outline" disabled={!hasMore || loading} onClick={() => setPage((p) => p + 1)}>Next</button>
              </div>
            )}
          </div>

          {(selected || (items && items.length > 0)) && <aside ref={previewRef} className="tasks-preview" aria-label="Task preview">
            {selected ? (
              <>
                <div className="tasks-row-top">
                  <span className="tasks-key">{selected.key}</span>
                  <StatusBadge tone={tone(selected)}>{selected.status}</StatusBadge>
                  {selected.jira?.issue_type && <span className="faint">{selected.jira.issue_type}</span>}
                </div>
                <h2 className="tasks-preview-title">{selected.title}</h2>
                <p className="faint small">{[selected.assignee ? `Assigned to ${selected.assignee}` : 'Unassigned', selected.jira?.priority ? `Priority ${selected.jira.priority}` : '', selected.updated ? `Updated ${updatedLabel(selected.updated)}` : ''].filter(Boolean).join(' · ')}</p>
                {selected.labels.length > 0 && <p className="tasks-labels">{selected.labels.map((l) => <span key={l} className="chip">{l}</span>)}</p>}
                {selected.body.trim() ? <div className="tasks-body">{selected.body}</div> : <p className="set-desc">No description.</p>}
                {safeUrl(selected.url, selected.provider) && (
                  <a className="tasks-open" href={safeUrl(selected.url, selected.provider)} target="_blank" rel="noopener noreferrer">Open in {SETTINGS[selected.provider]}<Icon name="external" size={12} /></a>
                )}

                <div className="tasks-actions">
                  <p className="ov-subhead">Start a chat for it</p>
                  <div className="tasks-pickers">
                    {machines.length > 0 && <RunsOnSelect machines={machines} value={runOn} onChange={setRunOn} />}
                    {provider !== 'github' && !machine && (
                      <Select aria-label="Project folder" value={folder} disabled={live.length === 0} onValueChange={setFolder}>
                        {live.length === 0 ? <SelectOption value="">{source.connection && source.connection.state !== 'ready' ? 'Your computer is not connected' : 'No projects yet'}</SelectOption> : live.map((p) => <SelectOption key={p.id} value={p.folder}>{p.name}</SelectOption>)}
                      </Select>
                    )}
                    <Select aria-label="Agent" value={agent} onValueChange={(v) => { setAgent(v); setModel(''); }}>
                      {agentChoices.map(([id, name]) => <SelectOption key={id} value={id}>{name}</SelectOption>)}
                    </Select>
                    {!agent.startsWith('cli:') && (
                      <Select aria-label="Model" value={pickedModel} onValueChange={setModel}>
                        <SelectOption value="">Default model</SelectOption>
                        {agentModels.map((m) => <SelectOption key={m.id} value={m.id}>{m.name}</SelectOption>)}
                      </Select>
                    )}
                  </div>
                  {usesAgentDefaults(agent) && <p className="faint small">Uses this agent&apos;s own permission defaults. Noyce has no scoped permission options for it and never passes a bypass flag.</p>}
                  {machine ? <p className="faint small">Starts in {machine.folder || 'the project folder'} on {machine.name}.</p> : branch && <p className="faint small">Start in worktree creates branch {branch}.</p>}
                  <div className="row-actions">
                    <button type="button" className="btn primary" disabled={busy !== '' || (!folder && !machine)} onClick={() => void start(selected, true)}>{busy === 'worktree' ? 'Starting...' : 'Start in worktree'}</button>
                    <button type="button" className="btn outline" disabled={busy !== '' || (!folder && !machine)} onClick={() => void start(selected, false)}>{busy === 'chat' ? 'Starting...' : 'Start chat'}</button>
                  </div>
                  {openChats.length > 0 && (
                    <>
                      <p className="ov-subhead">Or send it to a chat</p>
                      <div className="tasks-pickers">
                        <Select aria-label="Chat" className="grow" value={target} onValueChange={setTarget}>
                          <SelectOption value="">Choose a chat</SelectOption>
                          {openChats.slice(0, 40).map((c) => <SelectOption key={c.id} value={c.id}>{c.title || 'Untitled chat'}</SelectOption>)}
                        </Select>
                        <button type="button" className="btn outline" disabled={busy !== '' || !target} onClick={() => void sendTo(selected)}>{busy === 'send' ? 'Sending...' : 'Send'}</button>
                      </div>
                    </>
                  )}
                  {actionError && (
                    <div className="tasks-error" role="alert">
                      <p className="error small">{actionError}</p>
                      {retry && <button type="button" className="btn sm outline" disabled={busy !== ''} onClick={retry}>Retry</button>}
                    </div>
                  )}
                </div>
              </>
            ) : <p className="set-desc">Select a task to see it here.</p>}
          </aside>}
        </div>
      </div>
    </main>
  );
}
