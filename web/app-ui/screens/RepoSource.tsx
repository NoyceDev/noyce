// New chat from a hosted repository: pick a repository and branch, then watch it being prepared.
import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { Source } from '../data/source';
import { Select, SelectOption } from '../ui/Select';
import { Segmented } from './Settings';
import { reason } from '../ui/format';
import { Icon } from '../ui/Icon';
import { EmptyState } from '../ui/Primitives';
import { useFocusTrap } from '../ui/focus-trap';
import {
  CLONE_URL_TAB, cloneUrlProblem, hostOf, nameOf, prepSummary, stepWord,
  type RepoChoice, type RepoItem, type RepoPrep, type RepoProvider,
} from '../ui/repo-prep';

/** Where a person grants the Noyce GitHub app access to their repositories. */
const GITHUB_APP_INSTALL = 'https://github.com/apps/noyce-app/installations/new';

/** Recent repositories shown before a search; the rest are found by searching. */
const RECENT = 5;

/** A dialog to pick a repository and branch, with a note on what cloning brings along. */
export function RepoPicker({ source, distro, machine = null, initial, onUse, onClose }: {
  source: Source;
  /** A machine over SSH the repository is cloned onto, by its name. */
  machine?: string | null;
  /** The WSL distribution the chat runs in, so branches are listed with its Git credentials. */
  distro: string | null;
  initial: RepoChoice | null;
  onUse: (choice: RepoChoice) => void;
  onClose: () => void;
}) {
  const [choice, onChoice] = useState<RepoChoice | null>(initial);
  const dialog = useRef<HTMLDivElement>(null);
  useFocusTrap(dialog);
  // The parent passes a new onClose each render; a ref keeps focus from jumping back on every one.
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    dialog.current?.focus();
    // An open list inside (the branch or account menu) takes Escape first and stops it.
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape' && !e.defaultPrevented) close.current(); };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      if (before && before.isConnected) before.focus({ preventScroll: true });
    };
  }, []);
  const [providers, setProviders] = useState<RepoProvider[] | null>(null);
  const [providersFailed, setProvidersFailed] = useState(false);
  const [tab, setTab] = useState('');
  const [query, setQuery] = useState('');
  const [search, setSearch] = useState('');
  const [owner, setOwner] = useState('');
  const [owners, setOwners] = useState<string[]>([]);
  const [items, setItems] = useState<RepoItem[] | null>(null);
  const [page, setPage] = useState(1);
  const [hasMore, setHasMore] = useState(false);
  const [loading, setLoading] = useState(false);
  const [listError, setListError] = useState('');
  const [refresh, setRefresh] = useState(0);
  const [url, setUrl] = useState('');
  const [urlError, setUrlError] = useState('');
  const [branches, setBranches] = useState<{ list: string[]; fallback: string | null } | null>(null);
  const [branchError, setBranchError] = useState('');
  const listRequest = useRef(0);

  useEffect(() => {
    let live = true;
    source.command({ type: 'repo_sources' }, 'repo_sources', 15000)
      .then((reply) => {
        if (!live) return;
        const list = Array.isArray(reply.providers) ? (reply.providers as RepoProvider[]) : [];
        setProviders(list);
        setTab((current) => current || list[0]?.provider || CLONE_URL_TAB);
      })
      .catch(() => { if (live) { setProviders([]); setProvidersFailed(true); setTab(CLONE_URL_TAB); } });
    return () => { live = false; };
  }, [source]);

  // Typing settles for a moment before the list is asked again.
  useEffect(() => {
    const timer = window.setTimeout(() => setSearch(query.trim()), 300);
    return () => window.clearTimeout(timer);
  }, [query]);

  const load = async (nextPage: number, fresh: boolean) => {
    if (!tab || tab === CLONE_URL_TAB) return;
    const ticket = ++listRequest.current;
    setLoading(true);
    setListError('');
    try {
      const reply = await source.command({ type: 'repo_list', provider: tab, query: search, owner: owner || undefined, page: nextPage, refresh: fresh }, 'repo_list', 60000);
      if (ticket !== listRequest.current) return;
      const rows = Array.isArray(reply.items) ? (reply.items as RepoItem[]) : [];
      setItems((current) => (nextPage > 1 && current ? [...current, ...rows] : rows));
      setOwners(Array.isArray(reply.owners) ? (reply.owners as string[]) : []);
      setHasMore(Boolean(reply.has_more));
      setPage(nextPage);
    } catch (e) {
      if (ticket !== listRequest.current) return;
      setListError(reason(e, 'The repository list did not load. Press Refresh to try again'));
      if (nextPage === 1) setItems([]);
    } finally {
      if (ticket === listRequest.current) setLoading(false);
    }
  };

  useEffect(() => {
    setItems(null);
    void load(1, refresh > 0);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tab, search, owner, refresh]);

  // Branches of the chosen repository, default first.
  const chosenUrl = choice?.cloneUrl ?? '';
  const chosenProvider = choice?.provider ?? null;
  useEffect(() => {
    setBranches(null);
    setBranchError('');
    if (!chosenUrl) return;
    let live = true;
    source.command({ type: 'repo_branches', clone_url: chosenUrl, provider: chosenProvider ?? undefined, distro: distro ?? undefined }, 'repo_branches', 60000)
      .then((reply) => {
        if (!live) return;
        const list = Array.isArray(reply.branches) ? (reply.branches as string[]) : [];
        setBranches({ list, fallback: typeof reply.default_branch === 'string' ? reply.default_branch : null });
      })
      .catch((e) => { if (live) setBranchError(reason(e, 'The branches did not load')); });
    return () => { live = false; };
  }, [source, chosenUrl, chosenProvider, distro]);

  const pickTab = (next: string) => {
    if (next === tab) return;
    setTab(next);
    setQuery('');
    setSearch('');
    setOwner('');
    setItems(null);
    setListError('');
    onChoice(null);
  };

  const applyUrl = () => {
    const problem = cloneUrlProblem(url);
    setUrlError(problem);
    if (!problem) onChoice({ provider: null, cloneUrl: url.trim(), fullName: nameOf(url), branch: null });
  };

  const tabs: [string, string][] = [...(providers ?? []).map((p): [string, string] => [p.provider, p.name]), [CLONE_URL_TAB, 'Clone URL']];
  const providerName = providers?.find((p) => p.provider === tab)?.name ?? '';
  const notInstalled = tab === 'github' && /not on your GitHub account/.test(listError);
  const defaultName = branches?.fallback ?? (choice ? items?.find((i) => i.clone_url === choice.cloneUrl)?.default_branch ?? null : null);
  // Before a search, the few repositories with the newest activity (the daemon lists them newest first).
  const shown = search ? items : items?.slice(0, RECENT) ?? null;
  const listName = search ? `${providerName} repositories` : `Recent ${providerName} repositories`;

  return createPortal(
    <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div ref={dialog} className="modal repo-dialog" role="dialog" aria-modal="true" aria-labelledby="repo-dialog-title" tabIndex={-1}>
        <header className="diff-head">
          <h2 id="repo-dialog-title" className="grow">Start from a repository</h2>
          <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}><Icon name="close" size={16} /></button>
        </header>
        <div className="repo-head">
          {providers === null ? <p className="faint small">Looking for connected Git hosts...</p> : (
            <Segmented value={tab} options={tabs} label="Where the repository is" onChange={pickTab} />
          )}
          {tab && tab !== CLONE_URL_TAB && owners.length > 1 && (
            <Select value={owner} onValueChange={setOwner} aria-label="Account or organization">
              <SelectOption value="">All accounts</SelectOption>
              {owners.map((o) => <SelectOption key={o} value={o}>{o}</SelectOption>)}
            </Select>
          )}
          {tab && tab !== CLONE_URL_TAB && <button type="button" className="icon-btn" aria-label="Refresh" title="Refresh the list" disabled={loading} onClick={() => setRefresh((n) => n + 1)}><Icon name="refresh" size={16} /></button>}
        </div>
        <div className="repo-picker">
          {providers !== null && providers.length === 0 && (
            <p className="faint small">{providersFailed ? 'Noyce could not read which services you are signed in to. Enter a clone URL, or close this and open it again.' : 'Sign in to GitHub, GitLab or Bitbucket under Settings, Connections to pick from your repositories, or enter a clone URL.'}</p>
          )}

          {tab && tab !== CLONE_URL_TAB && (
            <div className="repo-list-wrap">
              <input type="search" className="repo-search" aria-label={`Search ${providerName} repositories`} placeholder={`Search ${providerName} repositories`} value={query} onChange={(e) => setQuery(e.target.value)} />
              {listError && (notInstalled ? (
                <div className="repo-setup" role="status">
                  <p className="small">Pick which repositories Noyce may use. GitHub opens in your browser; come back and press Refresh when you are done.</p>
                  <span className="row">
                    <a className="btn primary sm" href={GITHUB_APP_INSTALL} target="_blank" rel="noopener noreferrer">Choose repositories on GitHub</a>
                    <button type="button" className="btn sm" disabled={loading} onClick={() => setRefresh((n) => n + 1)}>Refresh</button>
                  </span>
                  <p className="faint small">Already signed in to the GitHub CLI? Noyce uses that sign-in too.</p>
                </div>
              ) : <p className="error" role="alert">{listError}</p>)}
              {!search && shown !== null && shown.length > 0 && <div className="label" aria-hidden="true">Recent</div>}
              <div className="repo-list" role="listbox" aria-label={listName} aria-busy={loading}>
                {shown === null && <p className="faint small">Loading repositories...</p>}
                {shown !== null && shown.length === 0 && !listError && <EmptyState size="inline" title={search ? `No repositories match "${search}".` : 'No repositories found for this sign-in.'} />}
                {shown?.map((item) => {
                  const selected = choice?.cloneUrl === item.clone_url;
                  return (
                    <button key={item.clone_url} type="button" role="option" aria-selected={selected} className="repo-row"
                      onClick={() => onChoice({ provider: item.provider, cloneUrl: item.clone_url, fullName: item.full_name, branch: null })}>
                      <span className="ellipsis">{item.full_name}</span>
                      {item.private && <span className="faint small">Private</span>}
                    </button>
                  );
                })}
                {search && hasMore && <button type="button" className="btn repo-more" disabled={loading} onClick={() => void load(page + 1, false)}>{loading ? 'Loading...' : 'Show more'}</button>}
              </div>
              {tab === 'github' && !listError && items !== null && items.length > 0 && <p className="faint small">Missing a repository? <a href={GITHUB_APP_INSTALL} target="_blank" rel="noopener noreferrer">Give Noyce access to it on GitHub</a>, then press Refresh.</p>}
            </div>
          )}

          {tab === CLONE_URL_TAB && (
            <form className="repo-filter" onSubmit={(e) => { e.preventDefault(); applyUrl(); }}>
              <input type="text" inputMode="url" autoCapitalize="off" autoCorrect="off" spellCheck={false} className="repo-search" aria-label="Clone URL" placeholder="https://host/owner/repo.git or git@host:owner/repo.git"
                value={url} onChange={(e) => { setUrl(e.target.value); setUrlError(''); }} />
              <button type="submit" className="btn outline" disabled={!url.trim()}>Use address</button>
            </form>
          )}
          {tab === CLONE_URL_TAB && urlError && <p className="error" role="alert">{urlError}</p>}
          {tab === CLONE_URL_TAB && <p className="faint small">Any Git host works. Git uses your own credentials for it (an SSH key or your credential manager).</p>}

          {choice && (
            <div className="repo-branch">
              <span className="faint small">{choice.fullName}</span>
              {branchError ? <p className="error" role="alert">{branchError}</p> : (
                <Select value={choice.branch ?? ''} onValueChange={(b) => onChoice({ ...choice, branch: b || null })} aria-label="Branch" disabled={branches === null}>
                  <SelectOption value="">{branches === null ? 'Loading branches...' : `Default branch${defaultName ? ` (${defaultName})` : ''}`}</SelectOption>
                  {(branches?.list ?? []).map((b) => <SelectOption key={b} value={b}>{b}</SelectOption>)}
                </Select>
              )}
              {machine ? <p className="faint small">Noyce clones it onto {machine} into ~/noyce/repos (or updates the copy already there) and starts the chat in it. Your sign-in is used for that clone only and is not saved on {machine}.</p> : <p className="faint small">Noyce clones it from {hostOf(choice.cloneUrl)}{distro ? ' into WSL' : ''} and gives the chat its own worktree. Edits that were not committed and pushed, on this computer or another, are not included. Setup scripts in the repository are not run.</p>}
            </div>
          )}
        </div>
        <div className="confirm-actions">
          <button type="button" className="btn outline" onClick={onClose}>Cancel</button>
          <button type="button" className="btn primary" disabled={!choice} onClick={() => { if (choice) onUse(choice); }}>Use repository</button>
        </div>
      </div>
    </div>, document.body,
  );
}

/** The steps of a preparation, with Cancel while it runs and Retry when it stopped. */
export function RepoPrepProgress({ prep, onCancel, onRetry, onClose, busy = false }: {
  prep: RepoPrep;
  onCancel: () => void;
  onRetry: () => void;
  onClose: () => void;
  busy?: boolean;
}) {
  const stopped = prep.phase === 'failed' || prep.phase === 'canceled';
  return (
    <section className="repo-prep" aria-label="Preparing the repository">
      <p className="sr-only" role="status" aria-live="polite">{prepSummary(prep)}</p>
      <div className="repo-prep-head">
        <strong className="ellipsis">{prep.repo.display}</strong>
        <span className="faint small">{[prep.branch, prep.machine].filter(Boolean).join(', ')}</span>
      </div>
      <ol className="repo-steps">
        {prep.steps.map((step) => (
          <li key={step.id} className="repo-step" data-state={step.state}>
            <span className="repo-step-dot" aria-hidden="true" />
            <div className="repo-step-text">
              <span><span className="repo-step-word">{stepWord(step.state)}</span> {step.label}</span>
              {step.detail && step.state !== 'failed' && <span className="faint small">{step.detail}</span>}
              {step.output && (step.state === 'running' || step.state === 'failed') && <pre className="repo-step-output" aria-label={`Output of ${step.label}`}>{step.output}</pre>}
            </div>
          </li>
        ))}
      </ol>
      {stopped && prep.error && <p className="error" role="alert">{prep.error}</p>}
      <div className="row-actions repo-prep-actions">
        {prep.phase === 'running' && <button type="button" className="btn outline" onClick={onCancel}>Cancel</button>}
        {stopped && <button type="button" className="btn primary" disabled={busy} onClick={onRetry}>Retry</button>}
        {stopped && <button type="button" className="btn" onClick={onClose}>Close</button>}
      </div>
    </section>
  );
}
