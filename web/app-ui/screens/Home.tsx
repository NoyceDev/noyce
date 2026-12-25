// Home: a greeting, at most two ways to pick up where you left off, and the message box. The folder
// and agent come preselected; every other choice is one click away in the box (issue #709).
import { browseStart, foldersFor, pickFolder, pickTarget, placeBlock, projectsChanged, seedPlace, settlePlace, stoppedDistro, type Distro, type NewChatPlace, type Place } from '../data/new-chat-place';
import { loadMachines, type Machine } from '../data/machines';
import { Select, SelectOption } from '../ui/Select';
import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { dotState } from '../data/activity';
import type { Chat, Model, Project, ProviderLimits, ProviderProfile, Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import { Mark } from '../ui/Icon';
import { Composer, effortLabel, profileState, seedComposer, type SendOptions, type Started } from '../shell/Composer';
import { RepoPicker, RepoPrepProgress } from './RepoSource';
import type { RepoChoice, RepoPrep } from '../ui/repo-prep';
import { FileContents } from '../ui/FileContents';
import { Lightbox } from '../ui/Lightbox';
import { putInBox, SendToAgent } from '../ui/SendToAgent';
import { attachmentPayload, FolderBrowser, previewLocalFile, UNSENT, withAttachments, type Preview } from './ChatTools';
import { reason } from '../ui/format';
import { Confirm } from '../ui/Confirm';
import { REMOTE_AGENTS } from '../shell/RemoteSession';
import { ProjectTrustDialog, loadTrust } from '../ui/ProjectTrust';
import type { TrustState } from '../ui/project-trust';

const AGENT_NAMES: Record<string, string> = Object.fromEntries(REMOTE_AGENTS.map((a) => [a.agent, a.name]));


import type { InitialLaunch } from './new-chat-seed';

export function Home({ source, name, chats, limits, agent, onAgent, onOpenChat, onLaunched, onCompare, startIn = null, ownWorktree = false, checklist }: {
  source: Source;
  /** What first-run setup still lacks, shown under the greeting until it is done or hidden. */
  checklist?: ReactNode;
  startIn?: Project | null;
  /** Isolate in worktree starts on, as for work on someone's pull request. */
  ownWorktree?: boolean;
  name: string | null;
  chats: Chat[] | null;
  limits: ProviderLimits[] | null;
  agent: string;
  onAgent: (provider: string) => void;
  onOpenChat: (id: string) => void;
  onLaunched: (id: string, initial?: Omit<InitialLaunch, 'chatId'>) => void;
  /** Opens the side-by-side view for two chats that got the same request. */
  onCompare?: (a: string, b: string) => void;
}) {
  const [projects, setProjects] = useState<Project[]>([]);
  const [projectsLoaded, setProjectsLoaded] = useState(false);
  const [projectsFailed, setProjectsFailed] = useState(false);
  // Where the chat runs and the folder it starts in move together: a folder brings its place
  // (this computer, a WSL distro or an SSH machine) and a new place brings its own folder.
  // A chat asked for in a project is the person's choice: it stays even if its place cannot take one.
  const [place, setPlace] = useState<NewChatPlace>(() => ({ ...seedPlace(startIn), touched: Boolean(startIn) }));
  const { folder, target } = place;
  const [distros, setDistros] = useState<Distro[] | null>(null);
  const [machines, setMachines] = useState<Machine[] | null>(null);
  const lists = useRef<{ distros: Distro[] | null; machines: Machine[] | null }>({ distros: null, machines: null });
  lists.current = { distros, machines };
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [browsing, setBrowsing] = useState(false);
  const nativePicker = source.kind === 'local' && typeof window !== 'undefined' && Boolean((window as unknown as { noyceDesktop?: { chooseWorkspace?: unknown } }).noyceDesktop?.chooseWorkspace);
  const chooseFolder = (next: Project) => { launched.current = null; setStartFrom('folder'); setPlace((p) => pickFolder(p, next, lists.current.distros, lists.current.machines)); };
  // The desktop names where a browsed, typed or linked folder lives (noyce_core::place); a Linux
  // path typed while a distro is chosen is that distro's. An older desktop: the folder as given.
  const placed = (picked: string, distro?: string | null): Promise<Project> =>
    source.command({ type: 'folder_place', folder: picked, ...(distro ? { distro } : {}) }, 'folder_place')
      .then((r) => ({ folder: typeof r.folder === 'string' && r.folder ? r.folder : picked, place: r.place as Place | undefined }), () => ({ folder: picked, place: undefined }))
      .then(({ folder: path, place: where }) => ({ id: path, name: path.split(/[\\/]/).filter(Boolean).pop() || path, folder: path, archived: false, ...(where ? { place: where } : {}) }));
  const browsedTo = (picked: string) => { void placed(picked, target.distro).then(chooseFolder); };
  // A chat asked for in a folder the list did not name (an old link, a folder set up in setup).
  useEffect(() => {
    if (!startIn || startIn.place) return;
    void placed(startIn.folder).then((named) => setPlace((p) => (p.folder === startIn ? pickFolder(p, { ...startIn, ...named }, lists.current.distros, lists.current.machines) : p)));
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once, for the project Home opened with
  }, []);

  // Which distros and machines can take a chat: the newest project, picked for the person, gives
  // way to this computer when its distro is gone or its machine cannot start a chat now.
  useEffect(() => {
    let live = true;
    source.command({ type: 'wsl_distros' }, 'wsl_distros')
      .then((r) => { if (live) setDistros(Array.isArray(r.distros) ? r.distros as Distro[] : []); })
      .catch(() => undefined);
    // A failed read stays unknown: the machine itself answers when the chat starts.
    loadMachines(source).then(({ machines: list }) => { if (live) setMachines(list); }).catch(() => undefined);
    return () => { live = false; };
  }, [source]);
  useEffect(() => { setPlace((p) => settlePlace(p, distros, machines, projects)); }, [distros, machines, projects]);

  // A project added or archived anywhere updates the picker at once.
  const [projectsHeard, setProjectsHeard] = useState(0);
  useDataChanged(source, ['projects'], () => setProjectsHeard((n) => n + 1));
  useEffect(() => {
    source.projects().then((list) => {
      const active = list.filter((p) => !p.archived);
      setProjects(active);
      setPlace((p) => projectsChanged(p, active, lists.current.distros, lists.current.machines));
      setProjectsFailed(false);
    }).catch(() => setProjectsFailed(true)).finally(() => setProjectsLoaded(true));
  }, [source, projectsHeard]);

  const [model, setModel] = useState<string | null>(null);
  // On a machine without the picked agent signed in, switch to one its last Test found (signed-in ones come first).
  const machineAgents = target.ssh?.agents?.join() ?? '';
  const signedOut = target.ssh?.signedOut?.join() ?? '';
  useEffect(() => {
    const found = machineAgents ? machineAgents.split(',') : [];
    const out = signedOut ? signedOut.split(',') : [];
    if (found[0] && (!found.includes(agent) || (out.includes(agent) && !out.includes(found[0])))) { onAgent(found[0]); setModel(null); }
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only when the machine or what it has changes
  }, [machineAgents, signedOut]);
  const [compareWith, setCompareWithState] = useState('');
  // The second agent's own model, thinking effort and account profile: the first agent's
  // choices belong to another provider, so they cannot carry over.
  const [compareModel, setCompareModel] = useState('');
  const [compareEffort, setCompareEffort] = useState('');
  const [compareProfile, setCompareProfile] = useState('');
  const [models, setModels] = useState<Model[]>([]);
  const [profiles, setProfiles] = useState<ProviderProfile[]>([]);
  const setCompareWith = (next: string) => {
    setCompareWithState(next);
    setCompareModel('');
    setCompareEffort('');
    setCompareProfile('');
  };
  useEffect(() => {
    if (!compareWith) return;
    let active = true;
    source.models().then((list) => { if (active) setModels(list); }).catch(() => undefined);
    source.command({ type: 'profiles' }, 'profiles', 5000)
      .then((reply) => { if (active && Array.isArray(reply.profiles)) setProfiles(reply.profiles as ProviderProfile[]); })
      .catch(() => undefined);
    return () => { active = false; };
  }, [source, compareWith]);
  const compareModels = models.filter((m) => m.agent === compareWith);
  const compareLevels = target.distro ? [] : compareModels.find((m) => m.id === compareModel)?.reasoningEffort?.levels ?? [];
  const compareProfiles = profiles.filter((p) => p.agent === compareWith);
  const compareName = AGENT_NAMES[compareWith] ?? compareWith.replace(/^generic-cli:(plugin:)?/, '');
  const [worktree, setWorktree] = useState(ownWorktree);
  // Where the new chat's files come from: a folder here, or a hosted repository Noyce prepares.
  const [startFrom, setStartFrom] = useState<'folder' | 'repo'>('folder');
  const [repo, setRepo] = useState<RepoChoice | null>(null);
  const [picking, setPicking] = useState(false);
  const [prep, setPrep] = useState<RepoPrep | null>(null);
  // The message waiting for a preparation, so Retry finishes the same start.
  const repoSend = useRef<{ key: string; prepId: string; text: string; options: SendOptions } | null>(null);
  const mounted = useRef(true);
  useEffect(() => () => { mounted.current = false; }, []);
  const [preview, setPreview] = useState<Preview | null>(null);
  const waiting = (chats || []).find((c) => c.state === 'waiting');
  // Continue only offers a chat Noyce can carry on: its own, or one Continue here can move in
  // (not one that started in an IDE or the desktop app).
  const recent = (chats || []).filter((c) => c !== waiting && (c.managed || c.canContinueHere === true)).sort((a, b) => (Date.parse(b.lastAt) || 0) - (Date.parse(a.lastAt) || 0))[0];

  // Chats already started for the message being sent: when the agent started but the message
  // did not reach it, sending again reuses them instead of starting another agent.
  const launched = useRef<{ key: string; ids: string[]; sent?: string[]; sendIds?: Record<string, string> } | null>(null);

  // A remote host without tmux: the person chooses whether to start without it.
  const [noTmux, setNoTmux] = useState<{ text: string; files: File[]; message: string; folder?: string } | null>(null);
  /**
   * Starts the agent on the SSH target; the first message starts its session. Attached files
   * are copied to the host first. With Compare on, a second agent starts on the same host, each
   * in its own worktree there.
   */
  const startRemote = async (text: string, persistent: boolean, files: File[], folder?: string) => {
    const ssh = target.ssh;
    if (!ssh) return false;
    setBusy(true);
    setError('');
    try {
      const attachments = files.length > 0 ? await attachmentPayload(files) : undefined;
      const compare = Boolean(compareWith && compareWith !== agent && onCompare);
      const launch = async (id: string, m: string | undefined, isolate: boolean) => {
        const r = await source.command({ type: 'ssh_launch', target_id: ssh.id, agent: id, model: m, prompt: text, worktree: isolate, persistent, attachments, folder }, 'ssh_launched', 120000);
        if (typeof r.session_id !== 'string') throw new Error('Noyce did not return the new chat');
        return r.session_id;
      };
      const first = await launch(agent, model ?? undefined, worktree || compare);
      if (compare && onCompare) {
        const secondModel = compareModels.some((m) => m.id === compareModel) ? compareModel : undefined;
        let second: string;
        try {
          second = await launch(compareWith, secondModel, true);
        } catch (e) {
          onLaunched(first, { prompt: text, sentAt: Date.now() });
          throw new Error(`The first agent started, but the second did not: ${reason(e, 'no answer')}`);
        }
        onCompare(first, second);
        return true;
      }
      onLaunched(first, { prompt: text, sentAt: Date.now() });
      return true;
    } catch (e) {
      const message = reason(e, 'The remote agent did not start');
      if (persistent && /tmux is not installed/.test(message)) setNoTmux({ text, files, message, folder });
      else setError(`${message}.`);
      return false;
    } finally {
      setBusy(false);
    }
  };

  // Project trust for a folder nobody chose a level for yet: resolves once the person picks.
  const [trustAsk, setTrustAsk] = useState<{ folder: string; name: string; state: TrustState; resolve: (go: boolean) => void } | null>(null);
  const trustChosen = async (where: string, name: string): Promise<boolean> => {
    let state: TrustState;
    try {
      state = await loadTrust(source, { folder: where });
    } catch {
      // An older or unreachable desktop: start as before; the launch reports a real problem.
      return true;
    }
    if (state.level !== null) return true;
    return new Promise((resolve) => setTrustAsk({ folder: where, name, state, resolve }));
  };

  /** Follows a preparation until it finishes, showing each step as it changes. */
  const follow = async (first: RepoPrep): Promise<RepoPrep> => {
    let current = first;
    let asked = false;
    while (current.phase === 'running' && mounted.current) {
      // The clone is ready and the launch waits: ask the project trust question, as for a folder.
      if (current.waiting_trust && !asked) {
        asked = true;
        const go = await trustChosen(current.waiting_trust, current.repo.display.split('/').pop() || current.repo.display);
        try {
          const reply = await source.command({ type: go ? 'repo_prep_continue' : 'repo_prep_cancel', id: current.id }, 'repo_prep', 15000);
          current = reply.prep as RepoPrep;
          if (mounted.current) setPrep(current);
        } catch {
          asked = false;
        }
        continue;
      }
      await new Promise((resolve) => window.setTimeout(resolve, 800));
      try {
        const reply = await source.command({ type: 'repo_prep_status', id: current.id }, 'repo_prep', 15000);
        current = reply.prep as RepoPrep;
        if (mounted.current) setPrep(current);
      } catch {
        // A slow answer (a phone on a weak link) is asked again; the desktop keeps working.
      }
    }
    return current;
  };

  /** Prepares the chosen repository on the chosen machine, then sends the message to the new chat. */
  const startRepo = async (text: string, options: SendOptions): Promise<boolean | Started> => {
    const { files, effort, profileId, signal } = options;
    if (!repo) {
      setError('Choose a repository first, or pick a folder for the new chat.');
      return false;
    }
    if (target.ssh) {
      // Clone (or update) it on that machine, then start the chat in its folder there.
      const ssh = target.ssh;
      setBusy(true);
      setError('');
      let folderThere: string;
      try {
        const r = await source.command({ type: 'ssh_clone', target_id: ssh.id, clone_url: repo.cloneUrl, provider: repo.provider ?? undefined, branch: repo.branch ?? undefined }, 'ssh_cloned', 16 * 60 * 1000);
        if (typeof r.folder !== 'string' || !r.folder) throw new Error(`${target.label} did not say where it cloned the repository`);
        folderThere = r.folder;
      } catch (e) {
        setError(`${reason(e, `Cloning on ${target.label} did not finish`)}.`);
        setBusy(false);
        return false;
      }
      setBusy(false);
      return startRemote(text, true, files, folderThere);
    }
    setBusy(true);
    setError('');
    try {
      const key = JSON.stringify([repo, agent, model, target.distro, effort, profileId]);
      const again = repoSend.current?.key === key && prep && prep.phase !== 'done' && prep.phase !== 'running';
      const reply = again && repoSend.current
        ? await source.command({ type: 'repo_prep_retry', id: repoSend.current.prepId }, 'repo_prep', 30000)
        : await source.command({
          type: 'repo_prepare',
          ask_trust: true,
          provider: repo.provider ?? undefined,
          clone_url: repo.cloneUrl,
          full_name: repo.fullName,
          branch: repo.branch ?? undefined,
          distro: target.distro ?? undefined,
          agent,
          model: model ?? undefined,
          effort,
          profile_id: profileId,
        }, 'repo_prep', 30000);
      const started = reply.prep as RepoPrep;
      repoSend.current = { key, prepId: started.id, text, options };
      setPrep(started);
      const finished = await follow(started);
      if (finished.phase !== 'done' || !finished.session_id) return false;
      const id = finished.session_id;
      const body = await withAttachments(source, id, text, files, signal);
      try {
        if (source.sendWithReceipt) await source.sendWithReceipt(id, body, `ui-${crypto.randomUUID()}`);
        else await source.send(id, body);
      } catch (e) {
        // The chat exists: open it so the message can be sent there.
        repoSend.current = null;
        setPrep(null);
        onLaunched(id);
        throw new Error(`The chat started, but your message did not reach it: ${reason(e, 'no answer')}. Send it again in the chat.`);
      }
      repoSend.current = null;
      seedComposer('new', '');
      setPrep(null);
      onLaunched(id, { prompt: body, sentAt: Date.now() });
      return { chat: id, body };
    } catch (e) {
      setError(e instanceof Error ? e.message : 'The repository could not be prepared.');
      return false;
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  const start = async (text: string, sendOptions: SendOptions) => {
    // The reason shows above the box; nothing starts in the wrong place instead.
    if (blocked) return false;
    if (startFrom === 'repo') return startRepo(text, sendOptions);
    const { files, effort, profileId, signal } = sendOptions;
    if (target.ssh) {
      const remote = REMOTE_AGENTS.find((a) => a.agent === agent);
      const name = remote?.name ?? AGENT_NAMES[agent] ?? agent;
      // Until the machine list is read, what it has is not known: the machine itself answers.
      const found = target.ssh.agents;
      if (compareWith && found && !found.includes(compareWith)) { setError(`${AGENT_NAMES[compareWith] ?? compareWith} was not found on ${target.label} at the last Test. Compare with an agent found there, or turn Compare off.`); return false; }
      if (!remote) { setError(`Noyce cannot start ${name} on another machine. Pick an agent listed under ${target.label} in the agent menu.`); return false; }
      if (found && !found.includes(agent)) { setError(`${name} was not found on ${target.label} at the last Test. Install ${remote.cli} there and press Test in Settings, Machines, or pick an agent the menu lists as found there.`); return false; }
      return startRemote(text, true, files, folder?.folder);
    }
    if (!folder) {
      setError('Choose a folder for the new chat first.');
      return false;
    }
    // The folder lives where the target runs (its place moves the target), spelled as the launcher routes it.
    const where = folder.folder;
    // The first chat in a folder asks once how much its agents may do without asking.
    if (!launched.current && !(await trustChosen(where, folder.name))) return false;
    setBusy(true);
    setError('');
    try {
      const compare = Boolean(compareWith && compareWith !== agent && onCompare);
      const secondModel = compareModels.some((m) => m.id === compareModel) ? compareModel : undefined;
      const secondEffort = secondModel && compareLevels.includes(compareEffort) ? compareEffort : undefined;
      const secondProfile = compareProfiles.some((p) => p.id === compareProfile) ? compareProfile : undefined;
      const key = JSON.stringify([where, agent, model, compare ? [compareWith, secondModel, secondEffort, secondProfile] : '', worktree]);
      const reuse = launched.current?.key === key ? launched.current.ids : [];
      const sent = new Set(launched.current?.key === key ? launched.current.sent || [] : []);
      // One delivery id per chat for this message, kept across retries, so a send that timed out
      // but did reach the agent is not delivered twice when you press Send again.
      const sendIds = launched.current?.key === key ? launched.current.sendIds || {} : {};
      const deliver = async (id: string): Promise<string> => {
        const body = await withAttachments(source, id, text, files, signal);
        if (sent.has(id)) return body;
        try {
          sendIds[id] ||= `ui-${crypto.randomUUID()}`;
          if (launched.current) launched.current.sendIds = sendIds;
          if (source.sendWithReceipt) await source.sendWithReceipt(id, body, sendIds[id]);
          else await source.send(id, body);
          sent.add(id);
          if (launched.current) launched.current.sent = [...sent];
          return body;
        } catch (e) {
          throw new Error(`The agent started, but your message did not reach it: ${e instanceof Error ? e.message : 'no answer'}. Send again to retry in the same chat.`);
        }
      };
      if (compare && onCompare) {
        // Two agents, one request, each in its own worktree so neither touches your files.
        const first = reuse[0] || await source.launch(agent, where, model ?? undefined, { worktree: true, effort, profileId });
        if (first) launched.current = { key, ids: [first], sendIds };
        const second = reuse[1] || await source.launch(compareWith as Chat['agent'], where, secondModel, { worktree: true, effort: secondEffort, ...(secondProfile ? { profileId: secondProfile } : {}) });
        if (first && second) launched.current = { key, ids: [first, second], sendIds };
        if (!first || !second) throw new Error(`${first ? 'The second agent' : 'The first agent'} did not start. Check that both are installed and signed in, and that the folder is a git project.`);
        const [body] = await Promise.all([first, second].map(deliver));
        launched.current = null;
        onCompare(first, second);
        return { chat: first, body };
      }
      const id = reuse[0] || await source.launch(agent, where, model ?? undefined, { effort, ...(profileId ? { profileId } : {}), ...(worktree ? { worktree: true } : {}) });
      if (!id) throw new Error('The agent did not start. Check that it is installed and signed in.');
      launched.current = { key, ids: [id], sendIds };
      const body = await deliver(id);
      launched.current = null;
      onLaunched(id, { prompt: body, sentAt: Date.now() });
      return { chat: id, body };
    } catch (e) {
      setError(e instanceof Error ? e.message : 'The chat could not start.');
      return false;
    } finally {
      setBusy(false);
    }
  };

  const stopped = stoppedDistro(target, distros);
  const blocked = placeBlock(target, distros, machines);
  const blockedId = useId();
  // Compare with and Isolate in worktree, in the Options menu by Send. Compare offers the agents
  // the agent menu can start where the chat runs: installed ones, terminal and plugin agents too.
  const options = (startable: { agent: string; name: string }[]) => (
    <div className="new-chat-options">
      {onCompare && (
        <label className="compare-pick">
          Compare with
          <Select value={compareWith} onValueChange={setCompareWith} aria-label="Compare with another agent">
            <SelectOption value="">Off</SelectOption>
            {startable.filter((a) => a.agent !== agent).map((a) => <SelectOption key={a.agent} value={a.agent}>{a.name}</SelectOption>)}
          </Select>
        </label>
      )}
      {onCompare && compareWith && compareModels.length > 0 && (
        <label className="compare-pick">
          {compareName} model
          <Select value={compareModel} onValueChange={(next) => { setCompareModel(next); setCompareEffort(''); }} aria-label={`Model for ${compareName}`}>
            <SelectOption value="">Default</SelectOption>
            {compareModels.map((m) => <SelectOption key={m.id} value={m.id}>{m.name}</SelectOption>)}
          </Select>
        </label>
      )}
      {onCompare && compareWith && compareLevels.length > 0 && !target.ssh && (
        <label className="compare-pick">
          {compareName} effort
          <Select value={compareEffort} onValueChange={setCompareEffort} aria-label={`Thinking effort for ${compareName}`}>
            <SelectOption value="">Provider default</SelectOption>
            {compareLevels.map((level) => <SelectOption key={level} value={level}>{effortLabel(level)}</SelectOption>)}
          </Select>
        </label>
      )}
      {onCompare && compareWith && compareProfiles.length > 0 && !target.ssh && (
        <label className="compare-pick">
          {compareName} profile
          <Select value={compareProfile} onValueChange={setCompareProfile} aria-label={`Account profile for ${compareName}`}>
            <SelectOption value="">Default sign-in</SelectOption>
            {compareProfiles.map((p) => <SelectOption key={p.id} value={p.id}>{p.label} ({profileState(p).label})</SelectOption>)}
          </Select>
        </label>
      )}
      {!compareWith && (
        <label className="compare-pick">
          <input className="control-check" type="checkbox" checked={worktree} onChange={(e) => setWorktree(e.target.checked)} />
          Isolate in worktree
        </label>
      )}
    </div>
  );

  return (
    <main className="panel home">
      <div className="hero">
        <Mark size={64} />
        <h1>{name ? `Welcome back, ${name}. What are we building?` : 'What are we building today?'}</h1>
        <div className="pills">
          {recent && (
            <button type="button" className="pill" onClick={() => onOpenChat(recent.id)}>
              {dotState(recent) !== 'none' && <span className={`dot ${dotState(recent)}`} aria-hidden="true" />}
              <span className="t">Continue "{recent.title}"</span>
            </button>
          )}
          {waiting && (
            <button type="button" className="pill" onClick={() => onOpenChat(waiting.id)}>
              <span className="dot waiting" aria-hidden="true" />
              <span className="t">{waiting.project} needs you</span>
            </button>
          )}
        </div>
        {checklist}
      </div>

      <div className="composer-wrap">
        {startFrom === 'repo' && prep && <RepoPrepProgress prep={prep} busy={busy}
          onCancel={() => { void source.command({ type: 'repo_prep_cancel', id: prep.id }, 'repo_prep', 15000).then((r) => setPrep(r.prep as RepoPrep)).catch((e) => setError(reason(e, 'Cancel did not reach your desktop'))); }}
          onRetry={() => { const pending = repoSend.current; if (pending) void startRepo(pending.text, pending.options); }}
          onClose={() => { setPrep(null); repoSend.current = null; }} />}
        {blocked ? <p id={blockedId} className="notice small" role="status">{blocked}</p>
          : startFrom === 'folder' && stopped && <p className="small faint" role="status">{stopped} is not running. Noyce starts it when you send.</p>}
        {error && <p className="error" role="alert">{error}</p>}
        <Composer
          source={source}
          target={target}
          onTarget={(t) => {
            // A folder belongs to where it was picked: another target brings its own.
            if (t.distro !== target.distro || t.ssh?.id !== target.ssh?.id) launched.current = null;
            setPlace((p) => pickTarget(p, t, projects));
          }}
          limits={limits}
          agent={agent}
          model={model}
          effortOnLaunch={!target.distro && !target.ssh}
          onAgent={(provider, m) => { onAgent(provider); setModel(m); }}
          repo={startFrom === 'repo' && repo ? `${repo.fullName}${repo.branch ? ` (${repo.branch})` : ''}` : null}
          onRepository={busy ? undefined : () => setPicking(true)}
          options={startFrom === 'folder' ? options : undefined}
          optionsLabel={startFrom !== 'folder' ? '' : compareWith ? `Compare with ${compareName}` : worktree ? 'Isolate in worktree' : ''}
          project={startFrom === 'repo' ? null : folder?.folder ?? (target.ssh ? target.ssh.folder : null)}
          projects={projectsLoaded ? foldersFor(projects, target) : null}
          projectsFailed={projectsFailed}
          onProject={chooseFolder}
          onBrowse={target.ssh ? undefined : () => {
            if (nativePicker && !target.distro) source.chooseFolder().then((path) => path && browsedTo(path)).catch((e: Error) => setError(`Could not open the folder picker: ${reason(e, 'no answer')}. Type the folder instead.`));
            else setBrowsing(true);
          }}
          busy={busy}
          sendBlocked={Boolean(blocked)}
          sendBlockedBy={blockedId}
          placeholder={busy ? (startFrom === 'repo' ? 'Preparing the repository...' : 'Starting the agent...') : 'Ask anything, / for commands'}
          onPreviewFile={(file) => {
            void previewLocalFile(file)
              .then(setPreview)
              .catch((err) => setError(err instanceof Error ? err.message : 'Could not preview file.'));
          }}
          onSend={start}
        />
        {picking && <RepoPicker source={source} distro={target.distro} machine={target.ssh ? target.label : null} initial={repo}
          onClose={() => setPicking(false)}
          onUse={(choice) => { setRepo(choice); setStartFrom('repo'); setError(''); launched.current = null; setPicking(false); }} />}
        {preview && <SendToAgent.Provider value={{ blocked: null, notice: setError, add: (text, files) => { setPreview(null); putInBox('new', text, files); } }}>{preview.kind === 'image' && preview.dataUrl ? <Lightbox image={{ name: preview.name, dataUrl: preview.dataUrl }} onClose={() => setPreview(null)} /> : (
          <div className="modal-backdrop" role="presentation" onClick={() => setPreview(null)}>
            <div className="modal" role="dialog" aria-modal="true" aria-label={preview.name} style={{ width: 'min(760px, 94vw)', height: preview.kind === 'binary' ? undefined : '75vh', display: 'flex', flexDirection: 'column', gap: 'var(--s3)' }} onClick={(e) => e.stopPropagation()}>
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 8 }}>
                <strong className="ellipsis">{preview.name}</strong>
                <button type="button" className="btn" onClick={() => setPreview(null)}>Close</button>
              </div>
              <FileContents file={preview} text={preview.content} otherwise={<p className="small faint">{UNSENT}</p>} />
            </div>
          </div>
        )}</SendToAgent.Provider>}
        {noTmux && <Confirm title="Start without tmux?" body={noTmux.message} action="Start without tmux" tone="primary"
          onCancel={() => setNoTmux(null)} onConfirm={() => { const { text, files, folder: there } = noTmux; setNoTmux(null); void startRemote(text, false, files, there); }} />}
        {trustAsk && <ProjectTrustDialog source={source} folder={trustAsk.folder} name={trustAsk.name} mode="first" initial={trustAsk.state}
          onCancel={() => { trustAsk.resolve(false); setTrustAsk(null); }} onDone={() => { trustAsk.resolve(true); setTrustAsk(null); }} />}
        {browsing && <FolderBrowser source={source} start={browseStart(source.kind, target.distro)} onClose={() => setBrowsing(false)} onPick={(path) => { browsedTo(path); setBrowsing(false); }} />}
      </div>
    </main>
  );
}
