// Settings > Plugins: the installed plugins with an on switch, Update and Remove, and "Add a
// plugin" (folder, zip file or git address) with a review of what it adds and may access before
// anything is turned on. Appearance lists plugin themes through PluginThemes.
import { EmptyState } from '../ui/Primitives';
import { useCallback, useEffect, useRef, useState } from 'react';
import { commandReply, type Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import { pluginsChanged, readZip, toBase64, usePluginContributions, type InstalledPlugin, type ManifestProblem, type PluginReview } from '../data/plugins';
import { applyPluginTheme, readPluginTheme } from '../../lib/theme';
import { Confirm } from '../ui/Confirm';
import { LoadingState, SkRows } from '../ui/Skeleton';
import { Group, Row, Segmented, Switch } from './Settings';

type Failure = { message: string; problems: ManifestProblem[] };
type From = 'folder' | 'zip' | 'git';

function failureOf(e: unknown, fallback: string): Failure {
  const reply = commandReply(e);
  const problems = Array.isArray(reply?.problems) ? (reply.problems as ManifestProblem[]) : [];
  return { message: e instanceof Error && e.message ? e.message : fallback, problems };
}

function FailureNote({ failure }: { failure: Failure | null }) {
  if (!failure) return null;
  return (
    <div className="set-row" role="alert" style={{ display: 'block' }}>
      <p className="error">{failure.message}</p>
      {failure.problems.length > 0 && (
        <ul className="set-desc plugin-problems">
          {failure.problems.map((p, i) => <li key={i}><code>{p.field}</code> {p.problem}. {p.fix}.</li>)}
        </ul>
      )}
    </div>
  );
}

/** What a plugin adds and may access, before the person turns it on. */
function ReviewCard({ review, busy, onAdd, onCancel }: { review: PluginReview; busy: boolean; onAdd: (enable: boolean) => void; onCancel: () => void }) {
  const updating = Boolean(review.installed_version && review.stage_id);
  const enabling = !review.stage_id;
  const title = enabling ? `Turn on ${review.name}?` : updating ? `Update ${review.name} to ${review.version}?` : `Add ${review.name} ${review.version}?`;
  return (
    <Group title={title}>
      <div className="set-row plugin-review" style={{ display: 'block' }}>
        <p style={{ margin: 0 }}>{review.description}</p>
        <p className="set-desc">By {review.author} · {review.source}{updating ? ` · You have ${review.installed_version}` : ''}</p>
        <h3 className="plugin-review-head">It adds</h3>
        <ul className="plugin-review-list">
          {review.themes.map((t) => <li key={`t:${t}`}>A colour theme, {t}, that you can pick in Appearance</li>)}
          {review.commands.length > 0 && <li>{review.commands.length === 1 ? 'A prompt' : `${review.commands.length} prompts`} in the / menu of the message box: {review.commands.map((c) => `/${c.name}`).join(', ')}</li>}
          {review.agents.map((a) => (
            <li key={`a:${a.label}`}>
              An agent, {a.label}, in the agent picker. When you start it, Noyce runs exactly <code>{a.command_line}</code>{a.resume_line && <> and to resume <code>{a.resume_line}</code></>} in a terminal.
              {a.env.length > 0 && <> It reads {a.env.join(', ')} from your environment.</>}
              {!a.installed && <span className="faint"> {a.command_line.split(' ')[0]} is not installed on this computer yet.</span>}
            </li>
          ))}
          {review.panels.map((p) => <li key={`p:${p}`}>A panel, {p}, that you can open beside a chat with Add pane</li>)}
          {(review.mcp_servers ?? []).map((m) => (
            <li key={`m:${m.id}`}>
              An MCP server, {m.id}, that you can import in Settings &gt; MCP servers. It runs <code>{m.command_line}</code> only after you import it.
              {m.env.length > 0 && <> It needs {m.env.join(', ')}, which you enter there.</>}
            </li>
          ))}
        </ul>
        {review.panels.length > 0 && (
          <>
            <h3 className="plugin-review-head">Its panels may</h3>
            {review.permissions.length === 0 ? <p className="set-desc">Read nothing from Noyce.</p> : (
              <ul className="plugin-review-list">{review.permissions.map((p) => <li key={p.id}>{p.text}</li>)}</ul>
            )}
            <p className="set-desc">Panels run in a sandbox with no internet access and cannot change anything in Noyce.</p>
          </>
        )}
        <div className="row" style={{ gap: 8, flexWrap: 'wrap', marginTop: 12 }}>
          {enabling ? (
            <button type="button" className="btn primary" disabled={busy} onClick={() => onAdd(true)}>Turn on</button>
          ) : updating ? (
            <button type="button" className="btn primary" disabled={busy} onClick={() => onAdd(review.was_enabled)}>Update</button>
          ) : (
            <>
              <button type="button" className="btn primary" disabled={busy} onClick={() => onAdd(true)}>Add and turn on</button>
              <button type="button" className="btn outline" disabled={busy} onClick={() => onAdd(false)}>Add, keep off</button>
            </>
          )}
          <button type="button" className="btn outline" disabled={busy} onClick={onCancel}>Cancel</button>
        </div>
      </div>
    </Group>
  );
}

function AddPlugin({ source, busy, onReview, onCancel }: { source: Source; busy: boolean; onReview: (request: Record<string, unknown>) => Promise<void>; onCancel?: () => void }) {
  const [from, setFrom] = useState<From>('folder');
  const [path, setPath] = useState('');
  const [url, setUrl] = useState('');
  const [tag, setTag] = useState('');
  const [note, setNote] = useState('');
  const zip = useRef<HTMLInputElement>(null);

  const chooseFolder = async () => {
    setNote('');
    const folder = await source.chooseFolder().catch(() => null);
    if (folder) { setPath(folder); await onReview({ type: 'plugin_stage', source: 'folder', path: folder }); }
    else setNote('No folder was chosen. You can also type the folder path below.');
  };
  const readZipFile = async (file: File) => {
    setNote('');
    try {
      const files = await readZip(await file.arrayBuffer());
      await onReview({ type: 'plugin_stage', source: 'zip', name: file.name, files: files.map((f) => ({ path: f.path, data: toBase64(f.data) })) });
    } catch (e) {
      setNote(e instanceof Error ? e.message : 'The zip file could not be read. Choose it again.');
    }
  };

  return (
    <Group title="Add a plugin">
      <div className="set-row" style={{ display: 'block' }}>
        <Segmented label="Where the plugin comes from" value={from} options={[['folder', 'Folder'], ['zip', 'Zip file'], ['git', 'Git address']]} onChange={(f) => { setFrom(f); setNote(''); }} disabled={busy} />
        {from === 'folder' && (
          <form className="set-form plugin-add-form" onSubmit={(e) => { e.preventDefault(); void onReview({ type: 'plugin_stage', source: 'folder', path }); }}>
            <p className="set-desc">Choose the folder that holds noyce-plugin.json.</p>
            <button type="button" className="btn primary" disabled={busy} onClick={() => void chooseFolder()}>Choose a folder</button>
            <label htmlFor="plugin-folder" className="set-desc">Or type its full path</label>
            <input id="plugin-folder" value={path} placeholder="Full folder path" onChange={(e) => setPath(e.target.value)} disabled={busy} />
            {path.trim() && <button type="submit" className="btn outline" disabled={busy}>Review this folder</button>}
          </form>
        )}
        {from === 'zip' && (
          <div className="set-form plugin-add-form">
            <p className="set-desc">Choose a .zip of the plugin folder, up to 2 MB.</p>
            <input ref={zip} type="file" accept=".zip,application/zip" hidden aria-label="Plugin zip file" onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ''; if (f) void readZipFile(f); }} />
            <button type="button" className="btn primary" disabled={busy} onClick={() => zip.current?.click()}>Choose a zip file</button>
          </div>
        )}
        {from === 'git' && (
          <form className="set-form plugin-add-form" onSubmit={(e) => { e.preventDefault(); void onReview({ type: 'plugin_stage', source: 'git', url: url.trim(), ref: tag.trim() }); }}>
            <label htmlFor="plugin-git" className="set-desc">Git address (https:// or git@)</label>
            <input id="plugin-git" value={url} placeholder="https://github.com/you/your-plugin.git" onChange={(e) => setUrl(e.target.value)} disabled={busy} />
            <label htmlFor="plugin-tag" className="set-desc">Tag or commit (empty takes the newest version tag)</label>
            <input id="plugin-tag" value={tag} placeholder="v1.0.0" onChange={(e) => setTag(e.target.value)} disabled={busy} />
            <button type="submit" className="btn primary" disabled={busy || !url.trim()}>{busy ? 'Getting the plugin...' : 'Get the plugin'}</button>
          </form>
        )}
        {note && <p className="error" role="alert">{note}</p>}
        {onCancel && <button type="button" className="btn outline" style={{ marginTop: 8 }} disabled={busy} onClick={onCancel}>Cancel</button>}
      </div>
    </Group>
  );
}

export function PluginsPanel({ source }: { source: Source }) {
  const [plugins, setPlugins] = useState<InstalledPlugin[] | null>(null);
  const [loadError, setLoadError] = useState('');
  const [failure, setFailure] = useState<Failure | null>(null);
  const [adding, setAdding] = useState(false);
  const [review, setReview] = useState<PluginReview | null>(null);
  const [busy, setBusy] = useState(false);
  const [removing, setRemoving] = useState<InstalledPlugin | null>(null);
  const [notice, setNotice] = useState('');

  const load = useCallback(() => {
    setLoadError('');
    source.command({ type: 'plugin_list' }, 'plugin_list', 8000)
      .then((r) => setPlugins(Array.isArray(r.plugins) ? (r.plugins as InstalledPlugin[]) : []))
      .catch((e: Error) => setLoadError(e.message || 'the desktop did not answer'));
  }, [source]);
  useEffect(load, [load]);
  // A plugin installed, turned off or removed on another device shows here at once.
  useDataChanged(source, ['plugins'], load);

  // One plugin action at a time: a second press while one runs does nothing.
  const inFlight = useRef(false);
  const run = async (fn: () => Promise<void>, fallback: string) => {
    if (inFlight.current) return;
    inFlight.current = true;
    setBusy(true); setFailure(null); setNotice('');
    try { await fn(); } catch (e) { setFailure(failureOf(e, fallback)); } finally { inFlight.current = false; setBusy(false); }
  };
  const changed = (list: unknown) => {
    if (Array.isArray(list)) setPlugins(list as InstalledPlugin[]);
    pluginsChanged();
  };

  const stage = (request: Record<string, unknown>) => run(async () => {
    const r = await source.command(request, 'plugin_review', 150000);
    setReview(r as unknown as PluginReview);
  }, 'Noyce could not read that plugin. Check where it comes from and try again.');

  const decide = (enable: boolean) => review && run(async () => {
    if (review.stage_id) {
      const r = await source.command({ type: 'plugin_install', stage_id: review.stage_id, enable }, 'plugin_installed', 15000);
      changed(r.plugins);
      setNotice(`${review.name} ${review.installed_version ? 'was updated' : enable ? 'was added and is on' : 'was added. Turn it on when you are ready'}.`);
    } else {
      const r = await source.command({ type: 'plugin_enable', id: review.id, enabled: true, approve: true }, 'plugin_enabled', 15000);
      changed(r.plugins);
      setNotice(`${review.name} is on.`);
    }
    setReview(null); setAdding(false);
  }, 'Noyce could not add the plugin. Try again.');

  const cancelReview = () => {
    if (review?.stage_id) void source.command({ type: 'plugin_cancel', stage_id: review.stage_id }, 'plugin_cancelled', 8000).catch(() => undefined);
    setReview(null);
  };

  const toggle = (p: InstalledPlugin, on: boolean) => run(async () => {
    const r = await source.command({ type: 'plugin_enable', id: p.id, enabled: on }, 'plugin_enabled', 15000);
    if (r.review) setReview(r.review as PluginReview);
    changed(r.plugins);
  }, 'Noyce could not change the plugin. Try again.');

  const update = (p: InstalledPlugin) => run(async () => {
    const r = await source.command({ type: 'plugin_update', id: p.id }, 'plugin_review', 150000);
    setReview(r as unknown as PluginReview);
  }, 'Noyce could not check for an update. Try again.');

  const remove = (p: InstalledPlugin) => run(async () => {
    setRemoving(null);
    const r = await source.command({ type: 'plugin_remove', id: p.id }, 'plugin_removed', 15000);
    if (readPluginTheme()?.key.startsWith(`${p.id}/`)) applyPluginTheme(null);
    changed(r.plugins);
    setNotice(`${p.name} was removed.`);
  }, 'Noyce could not remove the plugin. Try again.');

  if (plugins === null) return <LoadingState loading={!loadError} error={loadError} what="your plugins" onRetry={load} skeleton={<SkRows n={2} />} />;

  if (review) return <><FailureNote failure={failure} /><ReviewCard review={review} busy={busy} onAdd={(enable) => void decide(enable)} onCancel={cancelReview} /></>;

  if (adding || plugins.length === 0 && failure) {
    return <><FailureNote failure={failure} /><AddPlugin source={source} busy={busy} onReview={stage} onCancel={() => { setAdding(false); setFailure(null); }} /></>;
  }

  if (plugins.length === 0) {
    return (
      <Group>
        <div className="set-row plugin-empty" style={{ display: 'block' }}>
          <EmptyState
            title="No plugins yet"
            reason={<>Plugins add colour themes, prompts, agents and panels to Noyce. See the <a href="https://github.com/NoyceDev/noyce/tree/main/examples/plugins" target="_blank" rel="noopener noreferrer">sample plugins</a> for what one looks like.</>}
            action={<button type="button" className="btn primary" onClick={() => setAdding(true)}>Add a plugin</button>}
          />
        </div>
      </Group>
    );
  }

  return (
    <>
      <div className="row" style={{ justifyContent: 'flex-end', marginBottom: 8 }}>
        <button type="button" className="btn primary" onClick={() => { setAdding(true); setFailure(null); setNotice(''); }}>Add a plugin</button>
      </div>
      <FailureNote failure={failure} />
      {notice && <p className="set-desc" role="status">{notice}</p>}
      <Group title="Installed plugins">
        {plugins.map((p) => (
          <Row key={p.id} title={`${p.name} ${p.version}`} desc={<>
            {p.adds.length > 0 && <span className="plugin-adds">{p.adds.join('. ')}.</span>}
            {p.problem && <span className="error" style={{ display: 'block' }}>{p.problem}</span>}
            {!p.problem && p.needs_review && <span className="error" style={{ display: 'block' }}>Its agents or panel permissions changed since you approved them, so it adds nothing. Turn it off and on to review the change.</span>}
            <span className="faint" style={{ display: 'block' }}>{p.source.label}</span>
          </>}>
            <div className="row" style={{ gap: 8 }}>
              <Switch label={`Turn on ${p.name}`} on={p.enabled} disabled={busy} onChange={(on) => void toggle(p, on)} />
              {p.can_update && <button type="button" className="btn outline" disabled={busy} onClick={() => void update(p)}>Update</button>}
              <button type="button" className="btn danger" disabled={busy} onClick={() => setRemoving(p)}>Remove</button>
            </div>
          </Row>
        ))}
      </Group>
      {removing && <Confirm title={`Remove ${removing.name}?`} body="Its files are deleted from this computer. Chats it started keep running." action="Remove" onConfirm={() => void remove(removing)} onCancel={() => setRemoving(null)} />}
    </>
  );
}

/** Appearance: plugin themes, shown only when a plugin that is on adds one. */
export function PluginThemes({ source, onPicked }: { source: Source; onPicked?: () => void }) {
  const { themes } = usePluginContributions(source);
  const [current, setCurrent] = useState(() => readPluginTheme()?.key ?? '');
  if (themes.length === 0) return null;
  const pick = (key: string) => {
    const theme = themes.find((t) => t.key === key) ?? null;
    applyPluginTheme(theme);
    setCurrent(theme?.key ?? '');
    onPicked?.();
  };
  return (
    <Group title="Plugin themes">
      <Row title="Colour theme" desc="Themes from your plugins. Picking one replaces a custom accent. High contrast keeps Noyce's own colours.">
        <Segmented label="Colour theme" value={current} options={[['', 'Petrol & Copper (default)'], ...themes.map((t): [string, string] => [t.key, t.label])]} onChange={pick} />
      </Row>
    </Group>
  );
}
