import { useEffect, useRef, useState } from 'react';
import { useKept } from '../data/kept';
import type { Project, Source } from '../data/source';
import { type PullRequest, type PullRequestPage, type State, type Whose, STATES, WHOSE, badges, closedProblems, isWhose, keepClosed, matching, numberOf, problems, projectsOf, stillClosed } from '../data/pull-requests';
import { BrandIcon } from '../ui/BrandIcon';
import { ago } from '../ui/format';
import { Icon } from '../ui/Icon';
import { EmptyState, StatusBadge } from '../ui/Primitives';
import { Select, SelectOption } from '../ui/Select';
import { explainServiceError } from '../ui/service-error';
import { LoadError, SkRows } from '../ui/Skeleton';

/**
 * Pull requests: the open ones of every project. The desktop answers at once with what it read
 * last and reads the hosts behind that, only when this page asks. Merging and reviewing stay in a
 * chat's pull request tab, with the confirmations there.
 */

const SHOWN = 50;
/** While the desktop reads, and between looks. The desktop itself keeps to once a minute per host. */
const SOON = 1500;
const MINUTE = 60_000;

const HOSTS = { github: 'GitHub', gitlab: 'GitLab', bitbucket: 'Bitbucket' } as const;

function age(iso: string) {
  const short = ago(iso);
  return short === 'now' ? 'just now' : short && `${short} ago`;
}

function Row({ pr, onOpenChat, onOpenTab, onStart }: {
  pr: PullRequest;
  onOpenChat: (id: string) => void;
  onOpenTab: (chat: string, number: number) => void;
  onStart: (pr: PullRequest) => void;
}) {
  const name = `${pr.repo} ${numberOf(pr)}`;
  const chat = pr.chat_id;
  const project = pr.projects[0]?.name;
  const allBadges = badges(pr);
  const checkBadge = allBadges.find(([, text]) => /check|fail|pass|running|pending/i.test(text));
  const conflictBadge = allBadges.find(([, text]) => /conflict/i.test(text));
  const reviewBadge = pr.review_requested
    ? (['warn', 'Your review'] as const)
    : allBadges.find(([, text]) => /approv|change|draft|review|conflict/i.test(text));
  return (
    <li className="op-tbl-row op-pr-grid" data-muted={pr.draft || undefined}>
      <div className="pulls-what">
        <a className="op-pr-title-link" href={pr.url} target="_blank" rel="noopener noreferrer" title={`Open on ${HOSTS[pr.provider]}`}>
          <span className="op-mono faint">{numberOf(pr)}</span>
          <span className="ellipsis">{pr.title || name}</span>
          <Icon name="external" size={12} />
          <span className="sr-only"> (opens on {HOSTS[pr.provider]})</span>
        </a>
        <p className="op-row-sub">
          <span className="pulls-repo"><BrandIcon brand={pr.provider} size={13} /><span className="ellipsis" title={project && project !== pr.repo ? `Project ${project}` : undefined}>{pr.repo}</span></span>
          {project && !pr.repo.toLowerCase().endsWith(`/${project.toLowerCase()}`) && <span>{project}</span>}
          {pr.source_branch && <span className="op-mono ellipsis">{pr.source_branch}</span>}
        </p>
      </div>
      <div>
        {checkBadge ? <span className={`op-status ${checkBadge[0]}`}><span className="op-dot" aria-hidden="true" />{checkBadge[1]}</span> : <span className="op-status muted">-</span>}
      </div>
      <div style={{ display: 'flex', flexWrap: 'wrap', gap: 4 }}>
        {reviewBadge ? <StatusBadge tone={reviewBadge[0]}>{reviewBadge[1]}</StatusBadge> : <span className="op-status muted">Open</span>}
        {conflictBadge && reviewBadge?.[1] !== conflictBadge[1] && <StatusBadge tone={conflictBadge[0]}>{conflictBadge[1]}</StatusBadge>}
      </div>
      <div className="ellipsis">{pr.mine ? 'You' : pr.author || 'Unknown'}</div>
      <div className="op-row-sub op-num" title={pr.created_at ? `Opened ${new Date(pr.created_at).toLocaleString()}` : undefined}>
        {pr.updated_at ? age(pr.updated_at) : '-'}
      </div>
      <div className="op-pr-actions">
        {chat ? (
          <>
            <button type="button" className="btn sm outline" aria-label={`Open the chat of ${name}`} onClick={() => onOpenChat(chat)}>Open chat</button>
            <button type="button" className="btn sm ghost icon-only" aria-label={`Open ${name} in a tab of its chat`} title="Open PR tab" onClick={() => onOpenTab(chat, pr.number)}><Icon name="pull" size={14} /></button>
          </>
        ) : pr.chat_hidden ? <span className="faint small">Hidden on phone</span> : (
          <>
            <button type="button" className="btn sm outline" aria-label={`Start a chat on ${name}`} disabled={!pr.projects.length} onClick={() => onStart(pr)}>Start chat</button>
            <a className="btn sm ghost icon-only" href={pr.url} target="_blank" rel="noopener noreferrer" aria-label={`Open ${name} on ${HOSTS[pr.provider]}`} title={`Open on ${HOSTS[pr.provider]}`}><Icon name="external" size={13} /></a>
          </>
        )}
      </div>
    </li>
  );
}

export function PullRequests({ source, onOpenChat, onOpenTab, onStart, onOpenSettings }: {
  source: Source;
  onOpenChat: (id: string) => void;
  /** Opens a pull request's tab in the chat it came from. */
  onOpenTab: (chat: string, number: number) => void;
  /** Opens New chat in the project with a first message about it. */
  onStart: (pr: PullRequest, project: Project) => void;
  onOpenSettings: (section: 'GitHub' | 'GitLab' | 'Bitbucket') => void;
}) {
  const [page, setPage] = useKept<PullRequestPage | null>(source, 'pull requests', null);
  const [error, setError] = useState('');
  const [note, setNote] = useState('');
  const [whose, setWhose] = useState<Whose>('all');
  const [project, setProject] = useState('');
  const [state, setState] = useState<State>('');
  const [query, setQuery] = useState('');
  const [count, setCount] = useState(SHOWN);
  const [asked, setAsked] = useState(0);
  const [closed, setClosed] = useState(closedProblems);
  const refresh = useRef(false);

  useEffect(() => {
    let stopped = false;
    let timer = 0;
    let ticket = 0;
    const look = async () => {
      window.clearTimeout(timer);
      // Nothing is read for a page nobody sees.
      if (document.hidden) return;
      const mine = ++ticket;
      const pressed = refresh.current;
      refresh.current = false;
      let next = MINUTE;
      try {
        const reply = await source.command({ type: 'pull_requests', ...(pressed ? { refresh: true } : {}) }, 'pull_requests', 20000);
        if (stopped || mine !== ticket) return;
        if (!Array.isArray(reply.pull_requests)) throw new Error(typeof reply.message === 'string' ? reply.message : 'Your computer did not list pull requests. Update Noyce there.');
        const read = reply as unknown as PullRequestPage;
        setPage(read);
        setError('');
        if (!read.reading) setClosed((was) => { const still = stillClosed(was, problems(read)); if (still.length === was.length) return was; keepClosed(still); return still; });
        if (read.reading) next = SOON;
        if (pressed) {
          const wait = Math.min(...read.hosts.map((host) => host.next_read_in));
          setNote(read.reading || !Number.isFinite(wait) ? '' : `This is up to date. The next read is possible in ${wait < 90 ? `${wait} seconds` : `${Math.round(wait / 60)} minutes`}.`);
        }
      } catch (cause) {
        if (stopped || mine !== ticket) return;
        setError(explainServiceError(cause, 'Your computer', 'It did not answer.').text);
      }
      timer = window.setTimeout(() => { setNote(''); void look(); }, next);
    };
    const onVisible = () => { if (!document.hidden) void look(); };
    document.addEventListener('visibilitychange', onVisible);
    void look();
    return () => { stopped = true; window.clearTimeout(timer); document.removeEventListener('visibilitychange', onVisible); };
  }, [source, asked, setPage]);

  const again = () => { refresh.current = true; setNote(''); setAsked((n) => n + 1); };
  const all = page?.pull_requests ?? [];
  const projects = projectsOf(all);
  const found = matching(all, { project: projects.some((p) => p.id === project) ? project : '', state, query });
  const shown = found.filter((pr) => isWhose(pr, whose));
  const wrong = page ? problems(page) : [];
  const filtered = whose !== 'all' || project !== '' || state !== '' || query.trim() !== '';
  const clear = () => { setWhose('all'); setProject(''); setState(''); setQuery(''); };
  const read = page?.hosts.map((host) => host.read_at).filter((at): at is string => !!at).sort()[0];
  // Before the first answer of any host, an empty list says nothing yet.
  const waiting = page === null || (page.reading && all.length === 0);
  const answered = page?.hosts.some((host) => host.read_at && !host.error);
  // With nothing else to show, these lines are the page: they stay.
  const closes = all.length > 0 || Boolean(answered);
  const missing = closes ? wrong.filter((it) => !closed.includes(it.key)) : wrong;
  const close = () => { const now = [...new Set([...closed, ...missing.map((it) => it.key)])]; keepClosed(now); setClosed(now); };
  const nothing: Parameters<typeof EmptyState>[0] | null = filtered && all.length > 0
    ? { title: 'No pull requests match', action: <button type="button" className="btn outline" onClick={clear}>Clear filters</button> }
    : answered ? { title: 'No open pull requests', reason: 'They show here when you, a chat or someone else opens one in your projects.' }
      : missing.length > 0 ? null
        : { title: 'No projects yet', reason: 'Pull requests come from the repositories of your projects. A folder becomes a project with its first chat.', action: <a className="btn primary" href="#/home">New chat</a> };
  const start = (pr: PullRequest) => { const at = pr.projects[0]; if (at) onStart(pr, { ...at, archived: false }); };

  const yourReviewCount = all.filter((pr) => pr.review_requested).length;
  const failingCount = all.filter((pr) => pr.checks === 'failing').length;
  const readyCount = all.filter((pr) => !pr.draft && pr.review === 'approved' && pr.checks !== 'failing').length;

  return (
    <main className="panel page" aria-labelledby="pulls-title">
      <div className="op-page pulls-page">
        <header className="op-toolbar">
          <h1 id="pulls-title">Pull requests</h1>
          <div className="op-seg" role="group" aria-label="Whose">
            {WHOSE.map(([id, label]) => {
              const cnt = found.filter((pr) => isWhose(pr, id)).length;
              return (
                <button key={id} type="button" className="op-seg-btn" aria-pressed={whose === id} onClick={() => { setWhose(id); setCount(SHOWN); }}>
                  {label}
                  {page && !waiting ? <span className={`op-count${id === 'review' && cnt > 0 ? ' warn' : ''}`}>{cnt}</span> : null}
                </button>
              );
            })}
          </div>
          <span className="op-toolbar-spacer" />
          <input type="search" className="input" style={{ flex: '100 1 110px', maxWidth: 240 }} aria-label="Search pull requests" placeholder="Search title, repo, branch..." value={query} onChange={(e) => { setQuery(e.target.value); setCount(SHOWN); }} />
          <Select aria-label="Project" value={projects.some((p) => p.id === project) ? project : ''} onValueChange={(id) => { setProject(id); setCount(SHOWN); }}>
            <SelectOption value="">All projects</SelectOption>
            {projects.map((p) => <SelectOption key={p.id} value={p.id}>{p.name}</SelectOption>)}
          </Select>
          <Select aria-label="State" value={state} onValueChange={(id) => { setState(id as State); setCount(SHOWN); }}>
            {STATES.map(([id, label]) => <SelectOption key={id} value={id}>{label}</SelectOption>)}
          </Select>
          {page && <span className="op-toolbar-meta" role="status">{note || (page.reading ? 'Reading...' : read ? `Read ${age(read)}` : '')}</span>}
          <button type="button" className="btn sm outline icon-only" aria-label="Refresh pull requests" title="Refresh" onClick={again}><Icon name="refresh" size={14} /></button>
        </header>

        <section className="op-spec" aria-label="Pull request summary">
          <div className="op-spec-cell"><span className="op-spec-label">Open pull requests</span><span className="op-spec-val">{all.length} <span className="op-spec-sub">across {projects.length || 0} {projects.length === 1 ? 'project' : 'projects'}</span></span></div>
          <div className="op-spec-cell"><span className="op-spec-label">Your review</span><span className={`op-spec-val${yourReviewCount > 0 ? ' warn' : ''}`}>{yourReviewCount} <span className="op-spec-sub">waiting on you</span></span></div>
          <div className="op-spec-cell"><span className="op-spec-label">Checks failing</span><span className={`op-spec-val${failingCount > 0 ? ' danger' : ''}`}>{failingCount} <span className="op-spec-sub">need attention</span></span></div>
          <div className="op-spec-cell"><span className="op-spec-label">Ready to merge</span><span className={`op-spec-val${readyCount > 0 ? ' ok' : ''}`}>{readyCount} <span className="op-spec-sub">approved</span></span></div>
        </section>

        {error && (page ? (
          <div className="op-attention-bar" role="alert">
            <span className="op-status warn"><span className="op-dot" aria-hidden="true" /></span>
            <span className="op-attention-msg"><strong>Showing what was read last:</strong> {error}</span>
            <button type="button" className="btn sm outline" onClick={again}>Retry</button>
          </div>
        ) : <LoadError what="your pull requests" reason={error} onRetry={again} />)}

        {missing.length > 0 && (
          <div className="pulls-missing"><ul aria-label="Not shown">
            {missing.map(({ key, text, settings }) => (
              <li key={key}><span>{text}</span>
                {settings && <button type="button" className="btn sm outline" onClick={() => onOpenSettings(settings)}>{settings} settings</button>}
              </li>
            ))}
          </ul>
            {closes && <button type="button" className="icon-btn" aria-label="Close these notices" title="Close. New ones still show." onClick={close}><Icon name="close" size={16} /></button>}
          </div>
        )}

        <div className="op-scroll">
          {waiting && !error && <div style={{ padding: '16px 20px' }}><SkRows n={6} icon={false} /></div>}
          {!waiting && shown.length === 0 && nothing && <EmptyState size="fill" icon={<Icon name="pull" size={22} />} {...nothing} />}
          {shown.length > 0 && (
            <>
              <div className="op-tbl-head op-pr-grid" aria-hidden="true">
                <span>Pull request</span><span>Checks</span><span>Review</span><span>Author</span><span>Updated</span><span style={{ textAlign: 'right' }}>Workspace</span>
              </div>
              <ul className="pulls-list" style={{ listStyle: 'none', margin: 0, padding: 0 }} aria-label="Open pull requests">
                {shown.slice(0, count).map((pr) => <Row key={pr.url} pr={pr} onOpenChat={onOpenChat} onOpenTab={onOpenTab} onStart={start} />)}
              </ul>
            </>
          )}
          {shown.length > count && <div style={{ padding: '14px 20px' }}><button type="button" className="btn outline" onClick={() => setCount((n) => n + SHOWN)}>Show more</button></div>}
        </div>
      </div>
    </main>
  );
}
