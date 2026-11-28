// Home: a greeting, at most two ways to pick up where you left off, and the message box.
import { useEffect, useState } from 'react';
import type { Chat, Project, ProviderLimits, Source } from '../data/source';
import { Mark } from '../ui/Icon';
import { Composer } from '../shell/Composer';

export function Home({ source, name, chats, limits, agent, onAgent, onOpenChat, onLaunched, startIn = null }: {
  source: Source;
  startIn?: Project | null;
  name: string | null;
  chats: Chat[] | null;
  limits: ProviderLimits[] | null;
  agent: string;
  onAgent: (provider: string) => void;
  onOpenChat: (id: string) => void;
  onLaunched: (id: string) => void;
}) {
  const [projects, setProjects] = useState<Project[]>([]);
  const [folder, setFolder] = useState<Project | null>(startIn);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const canPick = source.kind === 'local' && typeof window !== 'undefined' && Boolean((window as unknown as { gnomcodeDesktop?: { chooseWorkspace?: unknown } }).gnomcodeDesktop?.chooseWorkspace);

  useEffect(() => {
    source.projects().then((list) => {
      setProjects(list.filter((p) => !p.archived));
      setFolder((f) => f ?? list[0] ?? null);
    }).catch(() => undefined);
  }, [source]);

  const waiting = (chats || []).find((c) => c.state === 'waiting');
  const recent = (chats || []).filter((c) => c !== waiting).sort((a, b) => (Date.parse(b.lastAt) || 0) - (Date.parse(a.lastAt) || 0))[0];

  const start = async (text: string) => {
    if (!folder) {
      setError('Choose a folder for the new chat first.');
      return;
    }
    setBusy(true);
    setError('');
    try {
      const id = await source.launch(agent, folder.folder);
      if (!id) throw new Error('The agent did not start. Check that it is installed and signed in.');
      await source.send(id, text);
      onLaunched(id);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'The chat could not start.');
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
        {error && <p className="error" role="alert" style={{ marginBottom: 10 }}>{error}</p>}
        <Composer
          limits={limits}
          agent={agent}
          onAgent={onAgent}
          project={folder?.name ?? null}
          projects={projects}
          onProject={setFolder}
          onChooseFolder={canPick ? () => {
            source.chooseFolder().then((path) => {
              if (path) setFolder({ id: path, name: path.split(/[\\/]/).filter(Boolean).pop() || path, folder: path, archived: false });
            }).catch(() => undefined);
          } : undefined}
          busy={busy}
          placeholder={busy ? 'Starting the agent...' : 'Ask anything, @ to mention files, / for actions'}
          onSend={(text) => void start(text)}
        />
      </div>
    </main>
  );
}
