// Home: a greeting, at most two ways to pick up where you left off, and the message box.
import { useEffect, useState } from 'react';
import type { Chat, Project, ProviderLimits, Source } from '../data/source';
import { Mark } from '../ui/Icon';
import { Composer, type SendOptions, type Target } from '../shell/Composer';
import { FolderBrowser, previewLocalFile, withAttachments, type Preview } from './ChatTools';

/** A Linux path inside a WSL distribution, as the Windows share path the agent launcher takes. */
function wslFolder(distro: string, path: string): string {
  const clean = path.trim().replace(/\/+$/, '');
  return clean.startsWith('/') ? `${wslRoot(distro)}${clean.slice(1).replace(/\//g, '\\')}` : clean;
}

/** The Windows share root of a WSL distribution. */
function wslRoot(distro: string): string {
  return `\\\\wsl.localhost\\${distro}\\`;
}

export function Home({ source, name, chats, limits, agent, onAgent, onOpenChat, onLaunched, onCompare, startIn = null }: {
  source: Source;
  startIn?: Project | null;
  name: string | null;
  chats: Chat[] | null;
  limits: ProviderLimits[] | null;
  agent: string;
  onAgent: (provider: string) => void;
  onOpenChat: (id: string) => void;
  onLaunched: (id: string) => void;
  /** Opens the side-by-side view for two chats that got the same request. */
  onCompare?: (a: string, b: string) => void;
}) {
  const [projects, setProjects] = useState<Project[]>([]);
  const [folder, setFolder] = useState<Project | null>(startIn);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [target, setTarget] = useState<Target>({ distro: null, label: 'This computer' });
  const [browsing, setBrowsing] = useState(false);
  const nativePicker = source.kind === 'local' && typeof window !== 'undefined' && Boolean((window as unknown as { gnomcodeDesktop?: { chooseWorkspace?: unknown } }).gnomcodeDesktop?.chooseWorkspace);
  const useFolder = (path: string) => setFolder({ id: path, name: path.split(/[\\/]/).filter(Boolean).pop() || path, folder: path, archived: false });

  useEffect(() => {
    source.projects().then((list) => {
      setProjects(list.filter((p) => !p.archived));
      setFolder((f) => f ?? list[0] ?? null);
    }).catch(() => undefined);
  }, [source]);

  const [model, setModel] = useState<string | null>(null);
  const [compareWith, setCompareWith] = useState('');
  const [worktree, setWorktree] = useState(false);
  const [preview, setPreview] = useState<Preview | null>(null);
  const waiting = (chats || []).find((c) => c.state === 'waiting');
  const recent = (chats || []).filter((c) => c !== waiting).sort((a, b) => (Date.parse(b.lastAt) || 0) - (Date.parse(a.lastAt) || 0))[0];

  const start = async (text: string, { files, effort, profileId }: SendOptions) => {
    if (!folder) {
      setError('Choose a folder for the new chat first.');
      return false;
    }
    setBusy(true);
    setError('');
    try {
      const where = target.distro ? wslFolder(target.distro, folder.folder) : folder.folder;
      if (compareWith && compareWith !== agent && onCompare) {
        // Two agents, one request, each in its own worktree so neither touches your files.
        const first = await source.launch(agent, where, model ?? undefined, { worktree: true, effort, profileId });
        const second = await source.launch(compareWith as Chat['agent'], where, undefined, { worktree: true });
        if (!first || !second) throw new Error('One of the agents did not start. Check that both are installed and signed in, and that the folder is a git project.');
        await Promise.all([first, second].map(async (id) => source.send(id, await withAttachments(source, id, text, files))));
        onCompare(first, second);
        return true;
      }
      const id = await source.launch(agent, where, model ?? undefined, { effort, ...(profileId ? { profileId } : {}), ...(worktree ? { worktree: true } : {}) });
      if (!id) throw new Error('The agent did not start. Check that it is installed and signed in.');
      await source.send(id, await withAttachments(source, id, text, files));
      onLaunched(id);
      return true;
    } catch (e) {
      setError(e instanceof Error ? e.message : 'The chat could not start.');
      return false;
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="panel home">
      <div className="hero">
        <Mark size={64} muted />
        <h1>{name ? `Welcome back, ${name}. What are we building?` : 'What are we building today?'}</h1>
        <div className="pills">
          {recent && (
            <button type="button" className="pill" onClick={() => onOpenChat(recent.id)}>
              <span className={`dot ${recent.state === 'idle' ? 'none' : recent.state}`} aria-hidden="true" />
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
      </div>
      <div className="composer-wrap">
        <div className="row-actions" style={{ justifyContent: 'flex-start', gap: 12, flexWrap: 'wrap' }}>
          {onCompare && (
            <label className="compare-pick faint small">
              Compare with
              <select value={compareWith} onChange={(e) => setCompareWith(e.target.value)} aria-label="Compare with another agent">
                <option value="">Off</option>
                {(['claude-code', 'codex', 'antigravity'] as const).filter((a) => a !== agent).map((a) => <option key={a} value={a}>{a === 'claude-code' ? 'Claude Code' : a === 'codex' ? 'Codex' : 'Antigravity'}</option>)}
              </select>
            </label>
          )}
          {!compareWith && (
            <label className="compare-pick faint small">
              <input type="checkbox" checked={worktree} onChange={(e) => setWorktree(e.target.checked)} />
              Isolate in worktree
            </label>
          )}
        </div>
        {error && <p className="error" role="alert" style={{ marginBottom: 10 }}>{error}</p>}
        <Composer
          source={source}
          target={target}
          onTarget={(t) => { setTarget(t); if (t.distro) setFolder(null); }}
          limits={limits}
          agent={agent}
          model={model}
          effortOnLaunch={!target.distro}
          onAgent={(provider, m) => { onAgent(provider); setModel(m); }}
          project={folder?.folder ?? null}
          projects={target.distro ? [] : projects}
          onProject={setFolder}
          onBrowse={() => {
            if (nativePicker && !target.distro) source.chooseFolder().then((path) => path && useFolder(path)).catch(() => undefined);
            else setBrowsing(true);
          }}
          busy={busy}
          placeholder={busy ? 'Starting the agent...' : 'Ask anything, / for quick actions'}
          onPreviewFile={(file) => {
            void previewLocalFile(file)
              .then(setPreview)
              .catch((err) => setError(err instanceof Error ? err.message : 'Could not preview file.'));
          }}
          onSend={start}
        />
        {preview && (
          <div className="modal-backdrop" role="presentation" onClick={() => setPreview(null)}>
            <div className="modal" role="dialog" aria-modal="true" aria-label={preview.name} style={{ width: 'min(760px, 94vw)', maxHeight: '75vh', display: 'flex', flexDirection: 'column', gap: 'var(--s3)' }} onClick={(e) => e.stopPropagation()}>
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 8 }}>
                <strong className="ellipsis">{preview.name}</strong>
                <button type="button" className="btn" onClick={() => setPreview(null)}>Close</button>
              </div>
              {preview.kind === 'image' && preview.dataUrl && <img src={preview.dataUrl} alt={preview.name} style={{ maxWidth: '100%', maxHeight: '62vh', objectFit: 'contain' }} />}
              {preview.kind === 'pdf' && preview.dataUrl && <iframe title={preview.name} src={preview.dataUrl} sandbox="" style={{ width: '100%', height: '60vh', border: 0 }} />}
              {preview.kind === 'text' && <pre style={{ margin: 0, overflow: 'auto', maxHeight: '62vh', fontSize: 12 }}>{preview.content || ''}</pre>}
              {preview.kind === 'binary' && <p className="small faint">Binary file preview unavailable.</p>}
            </div>
          </div>
        )}
        {browsing && <FolderBrowser source={source} start={target.distro ? wslRoot(target.distro) : undefined} onClose={() => setBrowsing(false)} onPick={(path) => { useFolder(path); setBrowsing(false); }} />}
      </div>
    </main>
  );
}
