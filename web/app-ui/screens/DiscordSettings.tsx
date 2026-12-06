// Settings > Discord: the bot token for the Discord bot. The token goes straight to the system
// credential store; Noyce only ever shows whether one is set, never the value.
import { useEffect, useState } from 'react';
import type { DesktopApi } from '../data/source';
import { PasswordInput } from '../ui/PasswordInput';

type Result = { ok: boolean; message?: string; recovery?: string; install_url?: string };
type Status = { state?: string; detail?: string; last_error?: string; recovery?: string; note?: string };
type Setup = {
  discord?: { token_saved: boolean; install_url?: string | null; permissions: string[] };
  status?: Record<string, Status>;
};

export function DiscordSettings({ api }: { api: DesktopApi }) {
  const [setup, setSetup] = useState<Setup | null>(null);
  const [token, setToken] = useState('');
  const [editing, setEditing] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<Result | null>(null);
  const refresh = () => api.get<Setup>('bots/setup').then(setSetup).catch(() => undefined);
  useEffect(() => { void refresh(); }, [api]);

  const saved = Boolean(setup?.discord?.token_saved);
  const showInput = !saved || editing;
  const installUrl = result?.install_url || setup?.discord?.install_url || null;
  const status = setup?.status?.discord;

  const run = async (work: () => Promise<Result>) => {
    setBusy(true); setResult(null);
    try {
      setResult(await work());
    } catch (e) {
      setResult({ ok: false, message: (e as Error).message || 'Noyce did not answer.', recovery: 'Check that Noyce is running, then try again.' });
    } finally {
      setBusy(false);
      void refresh();
    }
  };
  const save = () => run(async () => {
    await api.post('bots/secret', { name: 'discord', value: token.trim() });
    setToken(''); setEditing(false);
    return api.post<Result>('bots/test', { kind: 'discord' });
  });
  const remove = () => run(async () => {
    await api.post('bots/secret', { name: 'discord', value: '' });
    setConfirmRemove(false);
    return { ok: true, message: 'The bot token was removed. The Discord bot stops listening.' };
  });
  const test = () => run(() => api.post<Result>('bots/test', { kind: 'discord' }));

  return (
    <section className="set-group" aria-labelledby="discord-title">
      <h2 id="discord-title">Discord bot</h2>
      <div className="set-card">
        <div className="set-form">
          <p className="set-desc">
            People mention the bot, message it directly, or type <code>/noyce run</code>, and it replies in a thread for each request.
            Noyce connects out to Discord, so it needs no public address. In the Discord developer portal, create an application,
            open its Bot page and choose Reset Token. The Message Content intent can stay off. Then add the bot in Automations, Bots.
          </p>
          <label htmlFor="discord-token">Bot token</label>
          {showInput ? (
            <>
              <PasswordInput id="discord-token" autoComplete="off" placeholder="Paste the token from the Bot page" value={token} onChange={(e) => setToken(e.target.value)} />
              <p className="set-desc">Saved in this computer's credential store, never in Noyce's files or logs.</p>
              <div className="slack-actions">
                <button type="button" className="btn primary" disabled={busy || !token.trim()} onClick={() => void save()}>{busy ? 'Saving...' : 'Save and test'}</button>
                {editing && <button type="button" className="btn outline" disabled={busy} onClick={() => { setEditing(false); setToken(''); }}>Cancel</button>}
              </div>
            </>
          ) : (
            <>
              <p className="set-desc" id="discord-token">Set. Stored in this computer's credential store.</p>
              {confirmRemove ? (
                <div className="slack-actions" role="group" aria-label="Remove the bot token">
                  <span className="set-desc">Remove the token? The Discord bot stops listening.</span>
                  <button type="button" className="btn danger" disabled={busy} onClick={() => void remove()}>Remove</button>
                  <button type="button" className="btn outline" disabled={busy} onClick={() => setConfirmRemove(false)}>Cancel</button>
                </div>
              ) : (
                <div className="slack-actions">
                  <button type="button" className="btn outline" disabled={busy} onClick={() => void test()}>{busy ? 'Testing...' : 'Test connection'}</button>
                  <button type="button" className="btn outline" disabled={busy} onClick={() => { setEditing(true); setResult(null); }}>Replace</button>
                  <button type="button" className="btn danger" disabled={busy} onClick={() => setConfirmRemove(true)}>Remove</button>
                </div>
              )}
            </>
          )}
          {result && (
            <p className={result.ok ? 'set-desc' : 'error'} role={result.ok ? 'status' : 'alert'}>
              {result.message}{!result.ok && result.recovery ? ` ${result.recovery}` : ''}
            </p>
          )}
          {saved && status?.state === 'error' && !result && (
            <p className="error" role="alert">{status.last_error} {status.recovery}</p>
          )}
          {saved && status?.state === 'connected' && <p className="set-desc">{status.detail}{status.note ? `. ${status.note}` : ''}</p>}
          {installUrl && (
            <p className="set-desc">
              <a href={installUrl} target="_blank" rel="noreferrer">Add the bot to a server</a>. The link asks for these permissions:{' '}
              {(setup?.discord?.permissions ?? []).join(', ')}, and the <code>applications.commands</code> scope for <code>/noyce</code>.
            </p>
          )}
        </div>
      </div>
    </section>
  );
}
