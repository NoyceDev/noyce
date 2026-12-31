import { useEffect, useState, type FormEvent } from 'react';
import type { DesktopApi, Source } from '../data/source';
import { useKept } from '../data/kept';
import { useDataChanged } from '../data/changes';
import { Select, SelectOption } from '../ui/Select';
import { AdvancedArea } from './Settings';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';

type Profile = {
  id: string; name: string; command: string; args: string[]; directory: string;
  env: Record<string, string>; resume: string[]; icon: string; mcp_config_flag?: string;
};
type Preset = { id: string; name: string; binary: string; /** What starts it, when Noyce knows more than its name. */ args?: string[]; installed: boolean };
const PATH = 'generic-cli/profiles';
const blank: Profile = { id: '', name: '', command: '', args: [], directory: '', env: {}, resume: [], icon: '', mcp_config_flag: '' };
const lines = (value: string) => value ? value.split('\n') : [];

export function GenericCliSettings({ api, source, onLaunched }: { api: DesktopApi; source: Source; onLaunched: (id: string) => void }) {
  const [profiles, setProfiles] = useKept<Profile[]>(api, 'cli profile settings', []);
  const [presets, setPresets] = useKept<Preset[]>(api, 'cli presets', []);
  const [profile, setProfile] = useState(blank);
  const [args, setArgs] = useState('');
  const [env, setEnv] = useState('');
  const [resume, setResume] = useState('');
  const [workspace, setWorkspace] = useState('');
  const [worktree, setWorktree] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const toast = useTransientNotice();
  const [, setNotice] = toast;
  // Profiles saved or removed anywhere reload the list (never the form being edited).
  const [heard, setHeard] = useState(0);
  useDataChanged(source, ['settings'], () => setHeard((n) => n + 1));

  useEffect(() => {
    let active = true;
    api.get<{ profiles: Profile[]; presets: Preset[] }>(PATH).then((result) => {
      if (active) { setProfiles(result.profiles); setPresets(result.presets); }
    }).catch(() => { if (active) setError('Could not load CLI profiles because the desktop did not answer. Reopen Settings and retry.'); });
    return () => { active = false; };
  }, [api, heard, setProfiles, setPresets]);

  const edit = (item: Profile) => {
    setProfile(item);
    setArgs(item.args.join('\n'));
    setEnv(Object.entries(item.env).map(([key, value]) => key + '=' + value).join('\n'));
    setResume(item.resume.join('\n'));
    setNotice('');
    setError('');
  };

  const save = async () => {
    const pairs = lines(env).map((line) => {
      const equal = line.indexOf('=');
      if (equal < 1) throw new Error('An environment line is missing a variable name or equals sign. Enter one NAME=value per line.');
      return [line.slice(0, equal), line.slice(equal + 1)];
    });
    const saved = await api.post<Profile>(PATH, { ...profile, args: lines(args), env: Object.fromEntries(pairs), resume: lines(resume) });
    setProfiles((rows) => rows.some((row) => row.id === saved.id) ? rows.map((row) => row.id === saved.id ? saved : row) : [...rows, saved]);
    setProfile(saved);
    return saved;
  };

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const submitter = (event.nativeEvent as SubmitEvent).submitter as HTMLButtonElement | null;
    const action = submitter?.value;
    if (busy) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      if ((action === 'launch' || action === 'resume') && !workspace.trim()) {
        throw new Error('The session needs a workspace folder. Enter its full path or choose a folder.');
      }
      const saved = await save();
      if (action === 'launch' || action === 'resume') {
        const result = await api.post<{ session_id: string }>('sessions/launch', {
          agent: action === 'resume' ? 'generic-cli-resume' : 'generic-cli', profile_id: saved.id, repo_path: workspace.trim(), worktree,
        });
        onLaunched(result.session_id);
      } else setNotice('Profile saved.');
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'The desktop could not complete the request. Reopen Settings and retry.');
    } finally {
      setBusy(false);
    }
  };

  return <section className="set-group">
    <h2>Terminal agents</h2>
    <div className="set-card">
      <form className="set-form cli-profile-form" noValidate onSubmit={(event) => void submit(event)}>
        <label htmlFor="cli-profile">Profile</label>
        <Select aria-label="Profile" id="cli-profile" value={profile.id} disabled={busy} onValueChange={(id) => edit(profiles.find((item) => item.id === id) || blank)}>
          <SelectOption value="">New profile</SelectOption>
          {profiles.map((item) => <SelectOption key={item.id} value={item.id}>{item.name}</SelectOption>)}
        </Select>
        {!profile.id && <div className="cli-profile-actions" role="group" aria-label="CLI presets">
          {presets.map((item) => <button className="btn sm" key={item.id} type="button" disabled={busy || !item.installed} title={item.installed ? undefined : `${item.name} is not installed. Install it so ${item.binary} runs from a terminal, then reopen Settings.`} onClick={() => edit({ ...blank, name: item.name, command: item.binary, args: item.args ?? [] })}>{item.name}{!item.installed && <span className="faint"> · Not installed</span>}</button>)}
        </div>}
        <label htmlFor="cli-name">Name</label>
        <input id="cli-name" value={profile.name} onChange={(event) => setProfile({ ...profile, name: event.target.value })} />
        <label htmlFor="cli-command">Executable</label>
        <input id="cli-command" value={profile.command} placeholder="Command on PATH or full path" onChange={(event) => setProfile({ ...profile, command: event.target.value })} />
        <label htmlFor="cli-args">Arguments (one per line)</label>
        <textarea id="cli-args" rows={3} value={args} onChange={(event) => setArgs(event.target.value)} />
        <p className="set-desc">If the command starts an agent that speaks the Agent Client Protocol, such as <code>copilot --acp --stdio</code>, you get a chat with messages, approvals and questions. Any other command runs in a terminal.</p>
        <details className="cli-profile-options">
          <summary className="btn outline">Launch options</summary>
          <label htmlFor="cli-directory">Working folder (relative to workspace)</label>
          <input id="cli-directory" value={profile.directory} onChange={(event) => setProfile({ ...profile, directory: event.target.value })} />
          <label htmlFor="cli-env">Environment overrides (one NAME=value per line)</label>
          <textarea id="cli-env" rows={2} value={env} onChange={(event) => setEnv(event.target.value)} />
          <div className="set-desc">Values are saved locally. Keep credentials in your system environment.</div>
          <label htmlFor="cli-resume">Resume executable and arguments (one per line)</label>
          <textarea id="cli-resume" rows={2} value={resume} onChange={(event) => setResume(event.target.value)} />
          <label htmlFor="cli-icon">Icon (optional short mark)</label>
          <input id="cli-icon" value={profile.icon} onChange={(event) => setProfile({ ...profile, icon: event.target.value })} />
          <label htmlFor="cli-mcp">MCP config option (optional, gives the agent Noyce tools)</label>
          <input id="cli-mcp" placeholder="--mcp-config" value={profile.mcp_config_flag ?? ''} onChange={(event) => setProfile({ ...profile, mcp_config_flag: event.target.value.trim() })} />
        </details>
        <label htmlFor="cli-workspace">Workspace folder</label>
        <input id="cli-workspace" value={workspace} placeholder="Full folder path" onChange={(event) => setWorkspace(event.target.value)} />
        <div className="cli-profile-actions">
          <button className="btn outline" type="button" onClick={() => void source.chooseFolder().then((folder) => { if (folder) setWorkspace(folder); }).catch(() => setError('The folder picker could not open. Enter the full workspace path.'))}>Browse folders</button>
          <button className="btn outline" type="button" aria-pressed={worktree} onClick={() => setWorktree(!worktree)}>{worktree ? 'New worktree selected' : 'Use a new worktree'}</button>
        </div>
        <p className="set-desc">Tokens, cost and limits are not reported.</p>
        {error && <p className="error" role="alert">{error}</p>}
        <Toast of={toast} />
        <div className="cli-profile-actions">
          <button className="btn" value="save" disabled={busy}>Save profile</button>
          <button className="btn primary" value="launch" disabled={busy}>Launch session</button>
          {resume && <button className="btn" value="resume" disabled={busy}>Run resume command</button>}
        </div>
        <AdvancedArea>
          <div className="set-desc">Arguments preview <code className="cli-preview">{JSON.stringify([profile.command, ...lines(args)])}</code></div>
        </AdvancedArea>
      </form>
    </div>
  </section>;
}
