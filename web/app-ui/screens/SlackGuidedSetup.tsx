// Settings > Slack, "Create the Slack app": each person runs their own Slack app. Noyce fills in
// the app manifest (Socket Mode on, exactly the scopes and events the bot uses), then the person
// pastes the bot token (xoxb) and the app-level token (xapp), and Test checks each one on its own.
import { useCallback, useEffect, useState } from 'react';
import type { DesktopApi } from '../data/source';
import { copyText } from '../ui/Copy';
import { GuideStep as Step } from '../ui/GuideStep';
import { Icon } from '../ui/Icon';
import { PasswordInput } from '../ui/PasswordInput';
import { explainServiceError } from '../ui/service-error';
import {
  slackManifestUrl,
  validateSlackAppToken,
  validateSlackBotToken,
  type SlackSettingsState,
} from '../ui/slack-helpers';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';

type Setup = {
  slack: {
    app_token_saved: boolean;
    bot_token_saved: boolean;
    scopes: string[];
    name_scope?: string;
    events: string[];
    manifest?: Record<string, unknown>;
  };
};
type BotsTest = { ok: boolean; message?: string; recovery?: string };
type TokenTest = { ok: boolean; workspace_name?: string | null; bot_user?: string | null; message?: string };
type Note = { ok: boolean; text: string };

function NoteLine({ note }: { note: Note | null }) {
  if (!note) return null;
  return <p className={note.ok ? 'set-desc' : 'error'} role={note.ok ? 'status' : 'alert'}>{note.text}</p>;
}

export function SlackGuidedSetup({
  api,
  settings,
  onSaved,
}: {
  api: DesktopApi;
  settings: SlackSettingsState;
  onSaved: (next: SlackSettingsState) => void;
}) {
  const [setup, setSetup] = useState<Setup | null>(null);
  const [setupError, setSetupError] = useState('');
  const [botToken, setBotToken] = useState('');
  const [appToken, setAppToken] = useState('');
  const [busy, setBusy] = useState<'' | 'bot' | 'app' | 'test'>('');
  const [botNote, setBotNote] = useState<Note | null>(null);
  const [appNote, setAppNote] = useState<Note | null>(null);
  const toast = useTransientNotice();
  const [, say] = toast;
  const [copyNote, setCopyNote] = useState<Note | null>(null);
  const [checks, setChecks] = useState<Note[] | null>(null);

  const refresh = useCallback(async () => {
    try {
      setSetup(await api.get<Setup>('bots/setup?slack=true'));
      setSetupError('');
    } catch (err) {
      setSetupError(explainServiceError(err, 'Noyce', 'Noyce could not load the Slack app manifest. Check that Noyce is running, then reopen Settings.').text);
    }
  }, [api]);
  useEffect(() => { void refresh(); }, [refresh, settings.has_secret, settings.mode]);

  const manifest = setup?.slack.manifest;
  const manifestUrl = manifest ? slackManifestUrl(manifest) : null;
  const webhookSaved = settings.has_secret && settings.mode === 'webhook';
  const botSaved = Boolean(setup?.slack.bot_token_saved) || (settings.has_secret && settings.mode === 'bot_token');
  const appSaved = Boolean(setup?.slack.app_token_saved);

  const copyManifest = async () => {
    if (!manifest) return;
    const ok = await copyText(JSON.stringify(manifest, null, 2));
    setCopyNote(ok
      ? { ok: true, text: 'Manifest copied. In Slack choose Create New App, then From a manifest, pick your workspace, and paste it.' }
      : { ok: false, text: 'Could not copy. Your system blocked the clipboard. Use Open Slack instead, or try again.' });
  };

  const saveBot = async () => {
    const problem = validateSlackBotToken(botToken);
    if (problem) { setBotNote({ ok: false, text: problem }); return; }
    setBusy('bot'); setBotNote(null); setChecks(null);
    try {
      const saved = await api.post<SlackSettingsState>('settings/slack', { ...settings, mode: 'bot_token', enabled: true, secret: botToken.trim() });
      onSaved(saved);
      setBotToken('');
      say('Bot token saved in this computer\'s credential store.');
      void refresh();
    } catch (err) {
      setBotNote({ ok: false, text: explainServiceError(err, 'Slack', 'Noyce could not save the bot token. Try again.').text });
    } finally {
      setBusy('');
    }
  };

  const saveApp = async () => {
    const problem = validateSlackAppToken(appToken);
    if (problem) { setAppNote({ ok: false, text: problem }); return; }
    setBusy('app'); setAppNote(null); setChecks(null);
    try {
      await api.post('bots/secret', { name: 'slack_app', value: appToken.trim() });
      setAppToken('');
      say('App-level token saved in this computer\'s credential store.');
      void refresh();
    } catch (err) {
      setAppNote({ ok: false, text: explainServiceError(err, 'Slack', 'Noyce could not save the app-level token. Try again.').text });
    } finally {
      setBusy('');
    }
  };

  const testBoth = async () => {
    setBusy('test'); setChecks(null);
    const bot: Promise<Note> = !botSaved
      ? Promise.resolve({ ok: false, text: webhookSaved
        ? 'Bot token (xoxb): not saved. The saved connection is an incoming webhook, which cannot answer people. Paste the bot token in step 2.'
        : 'Bot token (xoxb): not saved yet. Paste it in step 2 and choose Save bot token.' })
      : api.post<TokenTest>('settings/slack/test-connection', { mode: 'bot_token' })
        .then((res): Note => res.ok
          ? { ok: true, text: `Bot token (xoxb) works: connected to ${res.workspace_name || 'your workspace'}${res.bot_user ? ` as @${res.bot_user}` : ''}.` }
          : { ok: false, text: `Bot token (xoxb) failed: ${res.message || 'Slack did not accept it.'} Copy the Bot User OAuth Token again from OAuth & Permissions and save it in step 2.` })
        .catch((err): Note => ({ ok: false, text: `Bot token (xoxb) failed: ${explainServiceError(err, 'Slack', 'Slack did not accept it. Copy the Bot User OAuth Token again from OAuth & Permissions and save it in step 2.').text}` }));
    const app: Promise<Note> = !appSaved
      ? Promise.resolve({ ok: false, text: 'App-level token (xapp): not saved yet. Create it in step 3 and choose Save app token.' })
      : api.post<BotsTest>('bots/test', { kind: 'slack', app_only: true })
        .then((res): Note => res.ok
          ? { ok: true, text: 'App-level token (xapp) works: Socket Mode connected, so Noyce hears mentions and direct messages.' }
          : { ok: false, text: `App-level token (xapp) failed: ${[res.message, res.recovery].filter(Boolean).join(' ') || 'Slack did not accept it.'}` })
        .catch((err): Note => ({ ok: false, text: `App-level token (xapp) failed: ${explainServiceError(err, 'Slack', 'Noyce could not run the test. Check that Noyce is running, then try again.').text}` }));
    setChecks(await Promise.all([bot, app]));
    setBusy('');
  };

  const allOk = checks?.every((check) => check.ok);

  return (
    <section className="set-group" aria-labelledby="slack-guide-title">
      <h2 id="slack-guide-title">Create the Slack app</h2>
      <div className="set-card">
        <div className="int-body">
          <p className="set-desc">
            Noyce uses a Slack app that you own, so messages go straight between Slack and this computer. Four steps, about two minutes.
          </p>
          {setupError && <p className="error" role="alert">{setupError}</p>}
          <Toast of={toast} />
          <ol className="guide-steps">
            <Step n={1} title="Create the app from a manifest" done={botSaved && appSaved}>
              <p className="set-desc">Open Slack, pick your workspace, check what Noyce filled in, and choose Create.</p>
              <div className="int-actions">
                {manifestUrl
                  ? <a className="btn primary" href={manifestUrl} target="_blank" rel="noreferrer">Open Slack</a>
                  : <button type="button" className="btn primary" disabled>Open Slack</button>}
                <button type="button" className="btn outline" disabled={!manifest} onClick={() => void copyManifest()}>Copy manifest</button>
              </div>
              <NoteLine note={copyNote} />
              {setup && (
                <details className="guide-more">
                  <summary>What the app can do</summary>
                  <p className="set-desc">
                    Bot scopes: {[...setup.slack.scopes, ...(setup.slack.name_scope ? [setup.slack.name_scope] : [])].map((scope) => <code key={scope}>{scope}</code>)}
                  </p>
                  <p className="set-desc">Events: {setup.slack.events.map((name) => <code key={name}>{name}</code>)}. Socket Mode is on, so Noyce needs no public address.</p>
                </details>
              )}
            </Step>
            <Step n={2} title="Install it and paste the bot token" done={botSaved}>
              <p className="set-desc">In your new app open <b>Install App</b>, choose <b>Install to Workspace</b>, then <b>Allow</b>. Copy the <b>Bot User OAuth Token</b>.</p>
              {webhookSaved && <p className="set-desc">Your saved connection is an incoming webhook. Saving a bot token replaces it.</p>}
              <div className="int-field">
                <label htmlFor="slack-guide-bot-token">Bot token (xoxb)</label>
                <PasswordInput id="slack-guide-bot-token" autoComplete="off" placeholder={botSaved ? 'Saved. Paste a new one to replace it' : 'xoxb-...'} value={botToken} onChange={(e) => setBotToken(e.target.value)} />
              </div>
              <div className="int-actions">
                <button type="button" className="btn primary" disabled={Boolean(busy) || !botToken.trim()} onClick={() => void saveBot()}>{busy === 'bot' ? 'Saving...' : 'Save bot token'}</button>
              </div>
              <NoteLine note={botNote} />
            </Step>
            <Step n={3} title="Create an app-level token and paste it" done={appSaved}>
              <p className="set-desc">Open <b>Basic Information</b>, find <b>App-Level Tokens</b>, and choose <b>Generate Token and Scopes</b>. Name it, add the <code>connections:write</code> scope, choose <b>Generate</b>, and copy the token.</p>
              <div className="int-field">
                <label htmlFor="slack-guide-app-token">App-level token (xapp)</label>
                <PasswordInput id="slack-guide-app-token" autoComplete="off" placeholder={appSaved ? 'Saved. Paste a new one to replace it' : 'xapp-...'} value={appToken} onChange={(e) => setAppToken(e.target.value)} />
              </div>
              <div className="int-actions">
                <button type="button" className="btn primary" disabled={Boolean(busy) || !appToken.trim()} onClick={() => void saveApp()}>{busy === 'app' ? 'Saving...' : 'Save app token'}</button>
              </div>
              <NoteLine note={appNote} />
            </Step>
            <Step n={4} title="Test" done={allOk}>
              <p className="set-desc">Checks each token with Slack and says which one needs fixing.</p>
              <div className="int-actions">
                <button type="button" className="btn outline" disabled={Boolean(busy)} onClick={() => void testBoth()}>{busy === 'test' ? 'Testing...' : 'Test both tokens'}</button>
              </div>
              {checks && (
                <ul className="guide-checks" aria-label="Test results">
                  {checks.map((check) => (
                    <li key={check.text} className={check.ok ? 'ok' : 'err'}>
                      <Icon name={check.ok ? 'check' : 'close'} size={14} />
                      <span>{check.text}</span>
                    </li>
                  ))}
                </ul>
              )}
              {allOk && <p className="set-desc" role="status">All set. Add a Slack bot in Automations, Bots, and invite the app to each channel where people will mention it with <code>/invite @Noyce</code>.</p>}
            </Step>
          </ol>
        </div>
      </div>
    </section>
  );
}
