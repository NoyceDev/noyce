import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { useListDetail } from '../ui/list-detail';
import { commandReply, type Chat, type Model, type Project, type Source } from '../data/source';
import { BrandIcon } from '../ui/BrandIcon';
import { Icon } from '../ui/Icon';
import { MarkdownView } from '../ui/MarkdownView';
import { EmptyState, StatusBadge } from '../ui/Primitives';
import { Select, SelectOption } from '../ui/Select';
import { LoadError, SkRows } from '../ui/Skeleton';
import { announceChange, useDataChanged } from '../data/changes';
import { keptAge, useKept } from '../data/kept';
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
/** How long a list counts as up to date. An older one still shows while it is read again. */
const FRESH_MS = 5 * 60_000;

/** What a service answered for one source, filter and page. */
interface Answer { items: Item[]; hasMore: boolean; stale?: string; unavailable?: string }
const NOTHING: Item[] = [];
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

/** Web links open like any other (links.ts); a path in an issue has no file here, and must not leave the app. */
const stayHere = (event: React.MouseEvent) => { if ((event.target as HTMLElement).closest('a')) event.preventDefault(); };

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
  const [loading, setLoading] = useState(false);
  const [failure, setFailure] = useState('');
  // Only GitHub's issues are those of a project. For the others it is where the chat starts.
  const repo = provider === 'github' ? folder : '';
  const asked = `tasks ${JSON.stringify([provider, repo, stateFilter, mine, applied, page])}`;
  const [kept, setAnswer] = useKept<Answer | null>(source, asked, null);
  // Another filter of the same list: the one before stays until the new one is there.
  const before = useRef<{ list: string; answer: Answer } | null>(null);
  const list = `${provider} ${repo}`;
  if (kept) before.current = { list, answer: kept };
  const answer = kept ?? (!failure && before.current?.list === list ? before.current.answer : null);
  const error = kept ? '' : failure;
  const items = answer?.items ?? (error ? NOTHING : null);
  const hasMore = answer?.hasMore ?? false;
  const unavailable = answer?.unavailable ?? '';
  const stale = answer?.stale || (kept ? failure : '');
  const [selected, setSelected] = useState<Item | null>(null);
  const detail = useListDetail(selected?.key ?? null);
  const closeIssue = detail.open;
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

  useEffect(() => { if (!folder && live[0]?.folder) setFolder(live[0].folder); }, [folder, live]);
  useEffect(() => { try { localStorage.setItem(PROVIDER_KEY, provider); } catch { /* private mode */ } }, [provider]);
  useEffect(() => {
    let alive = true;
    source.models().then((list) => { if (alive) setModels(list); }).catch(() => { if (alive) setModels([]); });
    return () => { alive = false; };
  }, [source]);

  const load = useCallback(async () => {
    const ticket = ++request.current;
    setLoading(true); setFailure(''); setActionError('');
    try {
      if (provider === 'jira') {
        setAnswer({ items: (await searchJiraIssues(source, { q: applied, mine })).map(fromJira), hasMore: false });
        return;
      }
      // Said below: which of no project, still reading or not connected it is.
      if (provider === 'github' && !repo) { setAnswer({ items: [], hasMore: false }); return; }
      const reply = await source.command({
        type: 'tasks', provider, state: stateFilter, query: applied, page, page_size: PAGE, mine,
        ...(provider === 'github' ? { repo_path: repo } : {}),
      }, 'tasks', 20000);
      if (typeof reply.unavailable === 'string' && reply.unavailable) { setAnswer({ items: [], hasMore: false, unavailable: reply.unavailable }); return; }
      if (typeof reply.error === 'string' && reply.error) {
        // Signed out there: what it listed before is not shown any more.
        if (reply.revoked === true) setAnswer(null);
        if (ticket === request.current) setFailure(reply.error);
        return;
      }
      setAnswer({
        items: Array.isArray(reply.tasks) ? (reply.tasks as DaemonTask[]).map(fromDaemon) : [],
        hasMore: reply.has_more === true,
        ...(reply.stale === true ? { stale: typeof reply.warning === 'string' ? reply.warning : 'Could not refresh.' } : {}),
      });
    } catch (e) {
      if (provider === 'jira' && commandReply(e)?.code === 'jira_not_configured') { setAnswer({ items: [], hasMore: false, unavailable: (e as Error).message }); return; }
      if (ticket === request.current) setFailure(explainServiceError(e, SETTINGS[provider], `${SETTINGS[provider]} did not answer.`).text);
    } finally {
      if (ticket === request.current) setLoading(false);
    }
  }, [applied, mine, page, provider, repo, setAnswer, source, stateFilter]);

  useEffect(() => { setSelected(null); closeIssue(''); }, [closeIssue, provider, repo]);
  // What is not five minutes old is not asked for again, unless the person does.
  useEffect(() => {
    if (keptAge(source, asked) > FRESH_MS) void load();
    else { request.current += 1; setLoading(false); setFailure(''); }
    const timer = window.setInterval(() => { if (!document.hidden) void load(); }, FRESH_MS);
    return () => window.clearInterval(timer);
  }, [asked, load, source]);
  // Another profile, or an account connected in Settings: it is another list.
  useDataChanged(source, ['profiles', 'settings'], () => void load(), 400);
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
      <div className="op-page tasks-page">
        <header className="op-toolbar">
          <h1 id={`${uid}-title`}>Tasks</h1>
          <div className="op-seg" role="tablist" aria-label="Task source" onKeyDown={(e) => onRovingKey(e, (i) => pickProvider(PROVIDERS[i][0]))}>
            {PROVIDERS.map(([id, label]) => (
              <button key={id} type="button" role="tab" aria-selected={provider === id} tabIndex={provider === id ? 0 : -1} className="op-seg-btn" onClick={() => pickProvider(id)}>
                <BrandIcon brand={id} size={14} />{label}
              </button>
            ))}
          </div>
          <span className="op-toolbar-spacer" />
          {provider === 'github' && (
            <Select aria-label="Repository" className="tasks-repo" value={folder} disabled={live.length === 0} onValueChange={(next) => { setFolder(next); setPage(0); }}>
              {live.length === 0 ? <SelectOption value="">{source.connection && source.connection.state !== 'ready' ? 'Your computer is not connected' : 'No projects yet'}</SelectOption> : live.map((p) => <SelectOption key={p.id} value={p.folder}>{p.name}</SelectOption>)}
            </Select>
          )}
          <button type="button" className="btn sm outline tasks-mine" aria-pressed={mine} onClick={() => { setMine((v) => !v); setPage(0); }}>
            <Icon name="user" size={14} />Assigned to me
          </button>
          {provider !== 'jira' && (
            <Select aria-label="Show" value={stateFilter} onValueChange={(v) => { setStateFilter(v as StateFilter); setPage(0); }}>
              <SelectOption value="open">Open</SelectOption>
              <SelectOption value="closed">Closed</SelectOption>
              <SelectOption value="all">All</SelectOption>
            </Select>
          )}
          <button type="button" className="btn sm outline icon-only" aria-label="Refresh" title="Refresh" disabled={loading} onClick={() => void load()}><Icon name="refresh" size={14} /></button>
        </header>

        {stale && (
          <div className="op-attention-bar" role="status">
            <span className="op-status warn"><span className="op-dot" aria-hidden="true" /></span>
            <span className="op-attention-msg"><strong>Showing the last list Noyce saw:</strong> {stale}</span>
            <button type="button" className="btn sm outline" onClick={() => void load()}>Retry</button>
          </div>
        )}

        <div className="op-tasks-split" data-open={detail.isOpen || undefined} data-empty={(items?.length === 0 && !loading) || undefined}>
          <div className="op-tasks-list-col" aria-label={listLabel} aria-busy={loading}>
            <form className="op-tasks-search" onSubmit={(e) => { e.preventDefault(); setPage(0); setApplied(query.trim()); }}>
              <input type="search" className="input grow" aria-label={`Search ${listLabel}`} placeholder={provider === 'github' ? 'Search issues...' : provider === 'linear' ? 'Search by title or key (ENG-42)...' : 'Search by key or summary...'} value={query}
                onChange={(e) => { setQuery(e.target.value); if (!e.target.value) { setPage(0); setApplied(''); } }} />
            </form>
            <div ref={detail.listRef} className="op-tasks-scroll">
              {(items === null || (homeless && read === null && !projectsFailed && !away)) && <div style={{ padding: '12px 16px' }}><SkRows n={6} icon={false} /></div>}
              {homeless && projectsFailed && !away && <LoadError what="your projects" onRetry={() => announceChange(source, ['projects'])} />}
              {unavailable && (
                <EmptyState size="fill" icon={<BrandIcon brand={provider} size={20} />} title={`${SETTINGS[provider]} is not connected`} reason={unavailable}
                  action={<button type="button" className="btn primary sm" onClick={() => onOpenSettings(SETTINGS[provider])}>Open {SETTINGS[provider]} settings</button>} />
              )}
              {error && (
                <LoadError
                  what={listLabel}
                  title={`Could not load ${listLabel}`}
                  reason={error}
                  onRetry={() => void load()}
                  action={<button type="button" className="btn sm primary" onClick={() => onOpenSettings(SETTINGS[provider])}>{SETTINGS[provider]} settings</button>}
                />
              )}
              {items && items.length === 0 && !unavailable && !error && !loading && (!homeless || away || read !== null) && <EmptyState size="fill" icon={<Icon name="issue" size={20} />} {...noTasks} />}
              {(items || []).map((item) => (
                <button key={`${item.provider}:${item.key}`} type="button" className="op-task-row" aria-pressed={selected?.key === item.key} onClick={() => { setSelected(item); detail.open(item.key); }}>
                  <span className="op-task-row-top">
                    <span className="op-mono op-task-key">{item.key}</span>
                    <StatusBadge tone={tone(item)}>{item.status}</StatusBadge>
                    <span className="op-toolbar-spacer" />
                    {item.updated && <span className="faint small op-num">{updatedLabel(item.updated)}</span>}
                  </span>
                  <span className="op-row-title" title={item.title}>{item.title}</span>
                  {(item.labels.length > 0 || item.assignee) && (
                    <span className="op-row-sub">
                      {item.labels.slice(0, 3).map((l) => <span key={l} className="chip">{l}</span>)}
                      <span className="op-toolbar-spacer" />
                      {item.assignee && <span>{item.assignee}</span>}
                    </span>
                  )}
                </button>
              ))}
              {(page > 0 || hasMore) && (
                <div className="tasks-pager" style={{ padding: '10px 16px' }}>
                  <button type="button" className="btn sm outline" disabled={page === 0 || loading} onClick={() => setPage((p) => Math.max(0, p - 1))}>Previous</button>
                  <span className="faint small op-num">Page {page + 1}</span>
                  <button type="button" className="btn sm outline" disabled={!hasMore || loading} onClick={() => setPage((p) => p + 1)}>Next</button>
                </div>
              )}
            </div>
          </div>

          <aside className="op-task-detail-col" aria-label="Task preview">
            {selected ? (
              <>
                <button ref={detail.backRef} type="button" data-back className="btn ghost op-back" aria-label="Back to the list" onClick={detail.back}><Icon name="back" size={16} />Issues</button>
                <div key={selected.key} className="op-task-detail-scroll">
                  <div className="op-task-row-top" style={{ marginBottom: 12 }}>
                    <span className="op-mono faint">{selected.key}</span>
                    <StatusBadge tone={tone(selected)}>{selected.status}</StatusBadge>
                    {selected.jira?.issue_type && <span className="chip">{selected.jira.issue_type}</span>}
                    {selected.labels.map((l) => <span key={l} className="chip">{l}</span>)}
                    <span className="op-toolbar-spacer" />
                    {safeUrl(selected.url, selected.provider) && (
                      <a className="btn sm ghost" href={safeUrl(selected.url, selected.provider)} target="_blank" rel="noopener noreferrer">Open in {SETTINGS[selected.provider]}<Icon name="external" size={12} /></a>
                    )}
                  </div>
                  <h2 className="tasks-preview-title" style={{ fontSize: 20, margin: '0 0 6px' }}>{selected.title}</h2>
                  <p className="faint small" style={{ margin: 0, paddingBottom: 16, borderBottom: '1px solid var(--line)' }}>
                    {[selected.assignee ? `Assigned to ${selected.assignee}` : 'Unassigned', selected.jira?.priority ? `Priority ${selected.jira.priority}` : '', selected.updated ? `Updated ${updatedLabel(selected.updated)}` : ''].filter(Boolean).join(' · ')}
                  </p>
                  {selected.body.trim() ? <div className="op-task-prose"><MarkdownView text={selected.body} inside breaks onLink={stayHere} /></div> : <p className="faint small" style={{ marginTop: 16 }}>No description provided.</p>}
                </div>

                <footer className="op-launch-dock">
                  <div className="op-dock-pickers">
                    {machines.length > 0 && <div className="op-dock-field"><span className="op-spec-label">Runs on</span><RunsOnSelect machines={machines} value={runOn} onChange={setRunOn} /></div>}
                    {provider !== 'github' && !machine && (
                      <div className="op-dock-field">
                        <span className="op-spec-label">Project</span>
                        <Select aria-label="Project folder" value={folder} disabled={live.length === 0} onValueChange={setFolder}>
                          {live.length === 0 ? <SelectOption value="">{source.connection && source.connection.state !== 'ready' ? 'Not connected' : 'No projects yet'}</SelectOption> : live.map((p) => <SelectOption key={p.id} value={p.folder}>{p.name}</SelectOption>)}
                        </Select>
                      </div>
                    )}
                    <div className="op-dock-field">
                      <span className="op-spec-label">Agent</span>
                      <Select aria-label="Agent" value={agent} onValueChange={(v) => { setAgent(v); setModel(''); }}>
                        {agentChoices.map(([id, name]) => <SelectOption key={id} value={id}>{name}</SelectOption>)}
                      </Select>
                    </div>
                    {!agent.startsWith('cli:') && (
                      <div className="op-dock-field">
                        <span className="op-spec-label">Model</span>
                        <Select aria-label="Model" value={pickedModel} onValueChange={setModel}>
                          <SelectOption value="">Default model</SelectOption>
                          {agentModels.map((m) => <SelectOption key={m.id} value={m.id}>{m.name}</SelectOption>)}
                        </Select>
                      </div>
                    )}
                  </div>
                  {usesAgentDefaults(agent) && <p className="faint small" style={{ margin: 0 }}>Uses this agent&apos;s own permission defaults. Noyce never passes a bypass flag.</p>}
                  <div className="op-dock-actions">
                    <span className="op-row-sub" style={{ margin: 0 }}>
                      {machine ? `Starts in ${machine.folder || 'project folder'} on ${machine.name}` : branch ? <>Start in worktree creates branch <span className="op-mono">{branch}</span>.</> : null}
                    </span>
                    <span className="op-toolbar-spacer" />
                    {openChats.length > 0 && (
                      <>
                        <Select aria-label="Send to open chat" value={target} onValueChange={setTarget}>
                          <SelectOption value="">Send to open chat...</SelectOption>
                          {openChats.slice(0, 40).map((c) => <SelectOption key={c.id} value={c.id}>{c.title || 'Untitled chat'}</SelectOption>)}
                        </Select>
                        {target && <button type="button" className="btn sm outline" disabled={busy !== ''} onClick={() => void sendTo(selected)}>{busy === 'send' ? 'Sending...' : 'Send'}</button>}
                      </>
                    )}
                    <button type="button" className="btn sm outline" disabled={busy !== '' || (!folder && !machine)} onClick={() => void start(selected, false)}>{busy === 'chat' ? 'Starting...' : 'Start chat'}</button>
                    <button type="button" className="btn sm primary" disabled={busy !== '' || (!folder && !machine)} onClick={() => void start(selected, true)}>{busy === 'worktree' ? 'Starting...' : 'Start in worktree'}</button>
                  </div>
                  {actionError && (
                    <LoadError what={selected.key} title="Could not start task" reason={actionError} compact onRetry={retry ?? undefined} />
                  )}
                </footer>
              </>
            ) : !error && !(homeless && projectsFailed && !away) ? (
              <EmptyState size="fill" icon={<Icon name="issue" size={22} />} title="Select a task" reason="Choose an issue from the list to inspect its details and launch a worktree chat." />
            ) : null}
          </aside>
        </div>
      </div>
    </main>
  );
}
