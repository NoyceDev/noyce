// Settings > Slack: the app-level token that lets people ask the Slack bot (Socket Mode), with a
// Test that opens a real Socket Mode connection and reports the bot user and workspace.
import { useEffect, useState } from 'react';
import type { DesktopApi } from '../../data/source';
import { PasswordInput } from '../../ui/PasswordInput';

type Result = { ok: boolean; message?: string; recovery?: string };
type Setup = { slack: { app_token_saved: boolean; bot_token_saved: boolean; scopes: string[]; events: string[] } };

export function SlackSocketSettings({ api }: { api: DesktopApi }) {
  const [setup, setSetup] = useState<Setup | null>(null);
  const [token, setToken] = useState('');
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<Result | null>(null);
  const refresh = () => api.get<Setup>('bots/setup').then(setSetup).catch(() => undefined);
  useEffect(() => { void refresh(); }, [api]);

  const act = async (what: 'save' | 'test' | 'remove') => {
    setBusy(true); setResult(null);
    try {
      if (what === 'remove') {
        await api.post('bots/secret', { name: 'slack_app', value: '' });
        setResult({ ok: true, message: 'The app-level token was removed. The Slack bot stops listening.' });
      } else {
        if (token.trim()) {
          await api.post('bots/secret', { name: 'slack_app', value: token.trim() });
          setToken('');
        }
        setResult(what === 'test' ? await api.post<Result>('bots/test', { kind: 'slack' }) : { ok: true, message: 'Saved. Choose Test connection to check it.' });
      }
    } catch (e) {
      setResult({ ok: false, message: (e as Error).message || 'Noyce did not answer.', recovery: 'Check that Noyce is running, then try again.' });
    } finally {
      setBusy(false);
      void refresh();
    }
  };

  const saved = Boolean(setup?.slack.app_token_saved);
  return (
    <section className="set-group" aria-labelledby="slack-socket-title">
      <h2 id="slack-socket-title">Let people ask a bot</h2>
      <div className="set-card">
        <div className="set-form">
          <p className="set-desc">
            So people can mention the bot or message it, Noyce opens a Socket Mode connection to Slack. It needs no public address.
            Turn on Socket Mode in your Slack app, create an app-level token with the <code>connections:write</code> scope, and paste it here.
            The bot replies with the bot token above, which needs these scopes: {(setup?.slack.scopes ?? []).map((scope) => <code key={scope}>{scope} </code>)}
            Subscribe to the bot events {(setup?.slack.events ?? []).map((name) => <code key={name}>{name} </code>)}. Then add the Slack bot in Automations, Bots.
          </p>
          <label htmlFor="slack-app-token">App-level token</label>
          <PasswordInput id="slack-app-token" autoComplete="off" placeholder={saved ? 'Stored in OS keychain (enter a new value to replace)' : 'xapp-...'} value={token} onChange={(e) => setToken(e.target.value)} />
          <div className="slack-actions">
            <button type="button" className="btn outline" disabled={busy || (!saved && !token.trim())} onClick={() => void act('test')}>Test connection</button>
            <button type="button" className="btn primary" disabled={busy || !token.trim()} onClick={() => void act('save')}>Save</button>
            {saved && <button type="button" className="btn danger" disabled={busy} onClick={() => void act('remove')}>Remove token</button>}
          </div>
          {result && (
            <p className={result.ok ? 'set-desc' : 'error'} role={result.ok ? 'status' : 'alert'}>
              {result.message}{!result.ok && result.recovery ? ` ${result.recovery}` : ''}
            </p>
          )}
        </div>
      </div>
    </section>
  );
}
