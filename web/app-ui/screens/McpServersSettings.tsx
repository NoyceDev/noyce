// Settings > MCP servers: servers Noyce adds to the agents it starts in a chat, the servers the
// agents already have in their own settings (read only, with Import), and a live Test.
import { Icon } from '../ui/Icon';
import { EmptyState } from '../ui/Primitives';
import { useCallback, useEffect, useId, useState } from 'react';
import type { DesktopApi } from '../data/source';
import { useDataChanged, type ChangeFeed } from '../data/changes';
import { useKept } from '../data/kept';
import { Confirm } from '../ui/Confirm';
import { CopyButton } from '../ui/Copy';
import { reason } from '../ui/format';
import { PasswordInput } from '../ui/PasswordInput';
import { LoadingState, SkSettings } from '../ui/Skeleton';
import {
  agyAddCommand, draftFromServer, draftProblem, draftToRequest, emptyDraft, folderName, includesAntigravity, KIND_LABELS, kindLabel, keysOf,
  missingValues, scopeSummary, toolList, transportSummary,
  type Draft, type FoundProblem, type FoundServer, type McpList, type McpServer, type TestOutcome,
} from '../ui/mcp-servers';
import { Group, Row, Segmented, Switch } from './Settings';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';

type TestState = { busy: boolean; outcome?: TestOutcome; error?: string };

function TestResult({ state }: { state?: TestState }) {
  if (!state) return null;
  if (state.busy) return <p className="set-desc mcp-test" role="status">Starting the server and asking for its tools. This can take up to a minute the first time.</p>;
  if (state.error) return <p className="error mcp-test" role="alert">{state.error}</p>;
  const o = state.outcome;
  if (!o) return null;
  return (
    <div className={`mcp-test ${o.ok ? 'ok' : 'fail'}`} role={o.ok ? 'status' : 'alert'}>
      <p className={o.ok ? 'status ok' : 'error'}>{o.message}</p>
      {o.ok && o.tools.length > 0 && <p className="set-desc">Tools: {toolList(o.tools)}</p>}
      {o.details.length > 0 && <pre className="mcp-details">{o.details.join('\n')}</pre>}
    </div>
  );
}

export function McpServersSettings({ api, source }: { api: DesktopApi; source?: ChangeFeed }) {
  const [list, setList] = useKept<McpList | null>(api, 'mcp servers', null);
  const [loadError, setLoadError] = useState('');
  const [draft, setDraft] = useState<Draft | null>(null);
  const [tests, setTests] = useState<Record<string, TestState>>({});
  const toast = useTransientNotice();
  const [, setNotice] = toast;
  const [error, setError] = useState('');
  const [removing, setRemoving] = useState<McpServer | null>(null);
  const [busy, setBusy] = useState('');

  const load = useCallback(() => {
    setLoadError('');
    api.get<McpList>('settings/mcp-servers')
      .then(setList)
      .catch((e: unknown) => setLoadError(reason(e, 'the desktop did not answer')));
  }, [api, setList]);
  useEffect(load, [load]);
  // A server added or removed in another window shows here at once.
  useDataChanged(source, ['mcp'], load);

  if (!list) return <LoadingState loading={!loadError} error={loadError} what="MCP servers" onRetry={load} skeleton={<SkSettings rows={3} />} />;

  const runTest = async (key: string, body: unknown) => {
    setTests((t) => ({ ...t, [key]: { busy: true } }));
    try {
      const outcome = await api.post<TestOutcome>('settings/mcp-servers/test', body);
      setTests((t) => ({ ...t, [key]: { busy: false, outcome } }));
    } catch (e) {
      setTests((t) => ({ ...t, [key]: { busy: false, error: `Could not test: ${reason(e, 'the desktop did not answer')}.` } }));
    }
  };

  const clearDraftTest = () => setTests((t) => Object.fromEntries(Object.entries(t).filter(([k]) => k !== 'draft')));

  const toggle = async (s: McpServer, enabled: boolean) => {
    setError(''); setNotice(''); setBusy(s.id);
    try {
      await api.post('settings/mcp-servers', { server: { ...s, enabled }, values: keysOf(s.transport).map((key) => ({ key, value: null })) });
      setNotice(enabled ? `${s.name} is on. Chats you start from now get it.` : `${s.name} is off. Chats you start from now don't get it.`);
      load();
    } catch (e) {
      setError(`Could not turn ${s.name} ${enabled ? 'on' : 'off'}: ${reason(e, 'the desktop did not answer')}.`);
    } finally {
      setBusy('');
    }
  };

  const remove = async (s: McpServer) => {
    setRemoving(null); setError(''); setNotice(''); setBusy(s.id);
    try {
      await api.del('settings/mcp-servers', { id: s.id });
      setNotice(`${s.name} was removed. Chats already running keep it until they restart.`);
      load();
    } catch (e) {
      setError(`Could not remove ${s.name}: ${reason(e, 'the desktop did not answer')}. Try again.`);
    } finally {
      setBusy('');
    }
  };

  const agyServers = list.servers.filter((s) => s.enabled && includesAntigravity(s));
  // Servers a terminal Antigravity chat can't get from Noyce (saved values or SSE).
  const agyManual = agyServers.filter((s) => keysOf(s.transport).length > 0 || s.transport.type === 'sse');

  return (
    <>
      <p className="set-desc mcp-intro">
        Noyce adds these servers to the agents it starts in a chat, for that chat only. Your agents' own settings files are not changed.
        {list.noyce_tools ? " Noyce's own tools are added too; turn them off in Agents." : ''}
      </p>
      {list.values_unreadable && (
        <p className="error" role="alert">Noyce could not read the saved values from your system's secure storage, so servers that need them are left out of new chats. Make sure the secure storage is unlocked, then reopen Settings.</p>
      )}
      <Group title="Your servers">
        {list.servers.length === 0 && <EmptyState title="No servers yet" reason="Add one, or import one your agents already use (listed below)." />}
        {list.servers.map((s) => {
          const missing = missingValues(s);
          return (
            <div key={s.id} className="mcp-server">
              <Row title={s.name} desc={<>
                <span className="desc-line"><span className="mcp-kind">{kindLabel(s.transport.type)}</span> {scopeSummary(s, list.agents)}</span>
                {missing.length > 0 && <span className="desc-line status warn">No saved value for {missing.join(', ')}. Edit the server and enter it, or chats skip this server.</span>}
                <details className="mcp-details">
                  <summary>Details</summary>
                  <span className="desc-line"><code className="mcp-target">{transportSummary(s.transport)}</code></span>
                  {keysOf(s.transport).length > 0 && missing.length === 0 && <span className="desc-line">Saved {s.transport.type === 'stdio' ? 'variables' : 'headers'}: {keysOf(s.transport).join(', ')}</span>}
                  {s.imported_from && <span className="desc-line">Imported from {s.imported_from}</span>}
                </details>
              </>}>
                <div className="slack-actions">
                  <Switch label={`Add ${s.name} to new chats`} on={s.enabled} disabled={busy === s.id} onChange={(on) => { void toggle(s, on); }} />
                  <button type="button" className="btn outline sm" disabled={tests[s.id]?.busy} onClick={() => { void runTest(s.id, { id: s.id }); }}>{tests[s.id]?.busy ? 'Testing...' : 'Test'}</button>
                  <button type="button" className="icon-btn" aria-label={`Edit ${s.name}`} title="Edit" onClick={() => { setDraft(draftFromServer(s)); clearDraftTest(); setNotice(''); setError(''); }}><Icon name="pencil" size={15} /></button>
                  <button type="button" className="icon-btn danger" aria-label={`Remove ${s.name}`} title="Remove" disabled={busy === s.id} onClick={() => setRemoving(s)}><Icon name="trash" size={15} /></button>
                </div>
              </Row>
              <TestResult state={tests[s.id]} />
            </div>
          );
        })}
        {!draft && (
          <Row title="Add a server" desc="A command Noyce starts for the agent (stdio), or an HTTP or SSE address.">
            <button type="button" className="btn primary" onClick={() => { setDraft(emptyDraft()); clearDraftTest(); setNotice(''); setError(''); }}>Add server</button>
          </Row>
        )}
      </Group>
      <Toast of={toast} />
      {error && <p className="error" role="alert">{error}</p>}
      {draft && (
        <Editor
          key={draft.id || 'new'}
          api={api}
          list={list}
          initial={draft}
          test={tests['draft']}
          onTest={(d) => { void runTest('draft', draftToRequest(d)); }}
          onCancel={() => { setDraft(null); clearDraftTest(); }}
          onSaved={(name, isNew) => { setDraft(null); clearDraftTest(); setNotice(isNew ? `${name} was added. Chats you start from now get it.` : `${name} was saved. Chats you start from now use the new settings.`); load(); }}
        />
      )}
      {agyServers.length > 0 && (
        <Group title="Antigravity">
          <Row title="How Antigravity gets these servers" desc={<>
            <span className="desc-line">In a normal Antigravity chat, which runs in a terminal, Antigravity reads its own MCP list when it starts. Noyce writes the servers for that chat's folder there, marked as Noyce's, and removes them when you turn them off. Servers that need saved values are not written there, because that file is plain text.</span>
            <span className="desc-line">Antigravity chats that use Phone and console approvals (<code>noyce protocol-approvals enable antigravity</code>) get command (stdio) servers for that chat only, with their saved values.</span>
          </>} />
          {agyManual.map((s) => {
            const command = agyAddCommand(s);
            return (
              <Row key={s.id} title={`${s.name} in a terminal chat`} desc={<>
                <span className="desc-line">{s.transport.type === 'sse' ? 'Antigravity takes no SSE servers from Noyce.' : 'This server needs saved values, so Noyce does not write it to Antigravity\'s list.'} To use it there, run this once in a terminal, replacing each &lt;value&gt;:</span>
                <span className="setup-cmd"><span className="setup-cmd-line"><code>{command}</code><CopyButton text={command} label={`Copy the command that adds ${s.name} to Antigravity`} /></span></span>
              </>} />
            );
          })}
        </Group>
      )}
      <Group title="Other agents">
        <Row title="OpenCode and custom CLI agents" desc="Noyce does not add these servers to them. Add servers in their own settings; Noyce lists OpenCode's below so you can copy them here for your other agents." />
      </Group>
      <Found api={api} onImported={(name) => { setNotice(`${name} was imported. Chats you start from now get it. The agent's own settings were not changed.`); load(); }} />
      {removing && (
        <Confirm
          title={`Remove ${removing.name}?`}
          body="New chats stop getting this server, and its saved values are deleted from your system's secure storage. Chats already running keep it until they restart."
          action="Remove"
          onConfirm={() => { void remove(removing); }}
          onCancel={() => setRemoving(null)}
        />
      )}
    </>
  );
}

function Editor({ api, list, initial, test, onTest, onCancel, onSaved }: { api: DesktopApi; list: McpList; initial: Draft; test?: TestState; onTest: (d: Draft) => void; onCancel: () => void; onSaved: (name: string, isNew: boolean) => void }) {
  const uid = useId();
  const [d, setD] = useState<Draft>(initial);
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);
  const [folder, setFolder] = useState('');
  const set = (patch: Partial<Draft>) => setD((prev) => ({ ...prev, ...patch }));
  const isNew = !initial.id;
  const keyLabel = d.kind === 'stdio' ? 'Environment variables' : 'Headers';
  const problem = draftProblem(d);

  const save = async () => {
    if (problem) { setError(problem); return; }
    setSaving(true); setError('');
    try {
      await api.post('settings/mcp-servers', draftToRequest(d));
      onSaved(d.name.trim(), isNew);
    } catch (e) {
      setError(`Could not save: ${reason(e, 'the desktop did not answer')}.`);
    } finally {
      setSaving(false);
    }
  };

  const setRow = (index: number, patch: Partial<Draft['rows'][number]>) => set({ rows: d.rows.map((r, i) => (i === index ? { ...r, ...patch } : r)) });
  const folders = Array.from(new Set([...list.projects, ...d.projects]));
  const addFolder = () => {
    const path = folder.trim();
    if (!path) return;
    if (!/^([A-Za-z]:[\\/]|\/|\\\\)/.test(path)) { setError('Enter the whole folder path, such as C:\\code\\app or /home/me/app.'); return; }
    setError('');
    set({ projects: d.projects.includes(path) ? d.projects : [...d.projects, path] });
    setFolder('');
  };

  return (
    <Group title={isNew ? 'Add a server' : `Edit ${initial.name}`}>
      <form className="mcp-form" aria-label={isNew ? 'Add an MCP server' : `Edit ${initial.name}`} onSubmit={(e) => { e.preventDefault(); void save(); }}>
        <label htmlFor={`${uid}-name`}>Name</label>
        <input id={`${uid}-name`} value={d.name} onChange={(e) => set({ name: e.target.value })} placeholder="github" autoComplete="off" spellCheck={false} aria-describedby={`${uid}-name-hint`} />
        <p id={`${uid}-name-hint`} className="set-desc">Agents see it in tool names, so use letters, numbers, - or _.</p>

        <span className="mcp-label" id={`${uid}-kind`}>Type</span>
        <Segmented label="Server type" value={d.kind} options={KIND_LABELS} onChange={(kind) => set({ kind, rows: kind === d.kind || (kind !== 'stdio' && d.kind !== 'stdio') ? d.rows : [] })} />
        <p className="set-desc">{d.kind === 'stdio' ? 'Noyce gives the agent a command to start; most servers you install with npx or uvx work this way.' : d.kind === 'http' ? 'A server you reach over the network (streamable HTTP).' : 'An older kind of network server that uses server-sent events. Codex and Antigravity do not take SSE servers.'}</p>

        {d.kind === 'stdio' ? (
          <>
            <label htmlFor={`${uid}-command`}>Command</label>
            <input id={`${uid}-command`} value={d.command} onChange={(e) => set({ command: e.target.value })} placeholder="npx" autoComplete="off" spellCheck={false} />
            <label htmlFor={`${uid}-args`}>Arguments, one per line</label>
            <textarea id={`${uid}-args`} rows={3} value={d.args} onChange={(e) => set({ args: e.target.value })} placeholder={'-y\n@modelcontextprotocol/server-filesystem\nC:\\code'} spellCheck={false} />
          </>
        ) : (
          <>
            <label htmlFor={`${uid}-url`}>Address</label>
            <input id={`${uid}-url`} type="url" value={d.url} onChange={(e) => set({ url: e.target.value })} placeholder={d.kind === 'http' ? 'https://example.com/mcp' : 'https://example.com/sse'} autoComplete="off" spellCheck={false} />
          </>
        )}

        <span className="mcp-label">{keyLabel}</span>
        <p className="set-desc">Values are kept in your system's secure storage and are never shown again. Leave a saved value empty to keep it.</p>
        {d.rows.map((row, i) => (
          <div key={i} className="mcp-var">
            <input aria-label={`${d.kind === 'stdio' ? 'Variable' : 'Header'} ${i + 1} name`} value={row.key} onChange={(e) => setRow(i, { key: e.target.value, saved: false })} placeholder={d.kind === 'stdio' ? 'GITHUB_TOKEN' : 'Authorization'} autoComplete="off" spellCheck={false} />
            <PasswordInput aria-label={`${row.key || 'Entry'} value`} value={row.value} onChange={(e) => setRow(i, { value: e.target.value })} placeholder={row.saved ? 'Saved. Type to replace' : 'Value'} autoComplete="new-password" />
            <button type="button" className="icon-btn danger" onClick={() => set({ rows: d.rows.filter((_, j) => j !== i) })} aria-label={`Remove ${row.key || 'this entry'}`} title="Remove"><Icon name="trash" size={15} /></button>
          </div>
        ))}
        <button type="button" className="btn outline sm mcp-add" onClick={() => set({ rows: [...d.rows, { key: '', value: '', saved: false }] })}>{d.kind === 'stdio' ? 'Add variable' : 'Add header'}</button>

        <span className="mcp-label">Agents</span>
        <Segmented label="Which agents get it" value={d.allAgents ? 'all' : 'some'} options={[['all', 'All agents'], ['some', 'Chosen agents']]} onChange={(v) => set({ allAgents: v === 'all' })} />
        {!d.allAgents && (
          <div className="mcp-checks" role="group" aria-label="Agents that get this server">
            {list.agents.map((a) => (
              <label key={a.id} className="small ov-check">
                <input className="control-check" type="checkbox" checked={d.agents.includes(a.id)} onChange={(e) => set({ agents: e.target.checked ? [...d.agents, a.id] : d.agents.filter((x) => x !== a.id) })} />
                {a.label}
              </label>
            ))}
          </div>
        )}
        {(d.allAgents || d.agents.includes('antigravity')) && (
          <p className="set-desc">
            {d.kind === 'sse'
              ? 'Antigravity and Codex take no SSE servers from Noyce; Claude Code gets it.'
              : d.rows.some((r) => r.key.trim())
                ? 'Antigravity gets a server with saved values only in chats that use Phone and console approvals. See Antigravity below.'
                : d.kind === 'http'
                  ? 'Antigravity gets it in terminal chats through its own MCP list; chats that use Phone and console approvals take only command (stdio) servers.'
                  : 'Antigravity gets it in every chat.'}
          </p>
        )}

        <span className="mcp-label">Projects</span>
        <Segmented label="Where it applies" value={d.allProjects ? 'all' : 'some'} options={[['all', 'All projects'], ['some', 'Chosen folders']]} onChange={(v) => set({ allProjects: v === 'all' })} />
        {!d.allProjects && (
          <>
            <div className="mcp-checks" role="group" aria-label="Project folders where it applies">
              {folders.length === 0 && <EmptyState size="inline" title="No projects yet." reason="Add a folder below." />}
              {folders.map((path) => (
                <label key={path} className="small ov-check" title={path}>
                  <input className="control-check" type="checkbox" checked={d.projects.includes(path)} onChange={(e) => set({ projects: e.target.checked ? [...d.projects, path] : d.projects.filter((x) => x !== path) })} />
                  <span className="ellipsis">{folderName(path)} <span className="set-desc">{path}</span></span>
                </label>
              ))}
            </div>
            <div className="mcp-kv">
              <input aria-label="Another project folder" value={folder} onChange={(e) => setFolder(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); addFolder(); } }} placeholder="Full folder path" autoComplete="off" spellCheck={false} />
              <button type="button" className="btn outline sm" onClick={addFolder} disabled={!folder.trim()}>Add folder</button>
            </div>
            <p className="set-desc">Chats in a chosen folder, a folder inside it, or a worktree of it get the server.</p>
          </>
        )}

        {error && <p className="error" role="alert">{error}</p>}
        <TestResult state={test} />
        <div className="slack-actions">
          <button type="submit" className="btn primary" disabled={saving}>{saving ? 'Saving...' : isNew ? 'Add server' : 'Save'}</button>
          <button type="button" className="btn outline" disabled={saving || test?.busy} onClick={() => { const p = draftProblem(d); if (p) { setError(p); return; } setError(''); onTest(d); }}>{test?.busy ? 'Testing...' : 'Test'}</button>
          <button type="button" className="btn outline" disabled={saving} onClick={onCancel}>Cancel</button>
        </div>
      </form>
    </Group>
  );
}

function Found({ api, onImported }: { api: DesktopApi; onImported: (name: string) => void }) {
  const [found, setFound] = useState<{ found: FoundServer[]; problems: FoundProblem[] } | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState('');
  const [importError, setImportError] = useState<Record<string, string>>({});

  const scan = useCallback(() => {
    setError('');
    api.get<{ found: FoundServer[]; problems: FoundProblem[] }>('settings/mcp-servers/found')
      .then(setFound)
      .catch((e: unknown) => { setError(`Could not read the agents' settings: ${reason(e, 'the desktop did not answer')}.`); setFound((f) => f ?? { found: [], problems: [] }); });
  }, [api]);
  useEffect(scan, [scan]);

  const importOne = async (f: FoundServer) => {
    setBusy(f.key);
    setImportError((m) => ({ ...m, [f.key]: '' }));
    try {
      const r = await api.post<{ server: McpServer }>('settings/mcp-servers/import', { key: f.key });
      onImported(r.server.name);
      scan();
    } catch (e) {
      setImportError((m) => ({ ...m, [f.key]: `Could not import ${f.name}: ${reason(e, 'the desktop did not answer')}.` }));
    } finally {
      setBusy('');
    }
  };

  return (
    <Group title="Found in your agents' settings">
      <Row title="Servers your agents already have" desc="Read from Claude Code, Codex, Antigravity, Gemini CLI and OpenCode settings on this computer, from .mcp.json in your projects, and from plugins you turned on. Importing copies a server into Noyce; the agent's file is never changed.">
        <button type="button" className="btn outline" onClick={scan} disabled={found === null}>Scan again</button>
      </Row>
      {found === null && !error && <Row title="Reading settings..." />}
      {error && <p className="error mcp-pad" role="alert">{error}</p>}
      {found && found.found.length === 0 && found.problems.length === 0 && !error && <Row title="None found" desc="No agent on this computer has MCP servers in its settings yet." />}
      {found?.found.map((f) => (
        <div key={f.key}>
          <Row title={f.name} desc={<>
            <span className="desc-line">{f.origin}</span>
            <span className="desc-line"><span className="mcp-kind">{kindLabel(f.transport.type)}</span> <code className="mcp-target">{transportSummary(f.transport)}</code></span>
            {keysOf(f.transport).length > 0 && <span className="desc-line">{f.transport.type === 'stdio' ? 'Variables' : 'Headers'}: {keysOf(f.transport).join(', ')} (values are copied, not shown)</span>}
            <span className="desc-line mcp-path">{f.path}</span>
            {f.notes.map((n) => <span key={n} className="desc-line status warn">{n}</span>)}
          </>}>
            {f.noyce ? <span className="status">Noyce's own tools</span>
              : f.managed_as ? <span className="status ok">In Noyce as {f.managed_as}</span>
                : <button type="button" className="btn outline sm" disabled={busy === f.key} onClick={() => { void importOne(f); }}>{busy === f.key ? 'Importing...' : 'Import'}</button>}
            {f.disabled && !f.noyce && <span className="status">Off in {f.agent_label}</span>}
          </Row>
          {importError[f.key] && <p className="error mcp-pad" role="alert">{importError[f.key]}</p>}
        </div>
      ))}
      {found?.problems.map((p) => (
        <Row key={p.path} title={`Could not read ${folderName(p.path)}`} desc={<><span className="desc-line mcp-path">{p.path}</span><span className="desc-line status fail">{p.message}</span></>} />
      ))}
    </Group>
  );
}
