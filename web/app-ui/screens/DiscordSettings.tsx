// Settings > Discord: guided setup of the person's own Discord bot (Application ID, bot token,
// install link with exactly the permissions the bot uses, Test), which computer runs the bot, and
// notifications. Works the same on the desktop and on a phone over Remote. The token goes
// straight to the desktop's system credential store; Noyce only shows whether one is set.
import { useCallback, useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { PasswordInput } from '../ui/PasswordInput';
import { GuideStep as Step } from '../ui/GuideStep';
import { DISCORD_PORTAL as PORTAL, discordAppIdProblem as appIdProblem } from '../ui/discord-helpers';
import { Field, IntegrationActions, IntegrationCard, IntegrationStatus } from '../ui/Integration';
import { SkRows } from '../ui/Skeleton';
import { Switch } from './Settings';

type Notice = { ok: boolean; text: string };
type Lease = { role: 'checking' | 'active' | 'standby' | 'free' | 'switching'; machine: string; other?: string | null; message?: string | null; recovery?: string | null };
type Status = { state?: string; detail?: string; last_error?: string; recovery?: string; note?: string };
type Notifications = { enabled: boolean; channel_id: string; agent_finished: boolean; agent_needs_input: boolean; agent_errored: boolean; pr_activity: boolean };
type Overview = {
  type: 'discord_settings';
  token_saved: boolean;
  app_id?: string | null;
  install_url?: string | null;
  permissions: string[];
  permission_bits?: string;
  status?: Status | null;
  lease: Lease;
  notifications: Notifications;
};
type TestReply = { type: 'discord_test'; message: string; install_url?: string; warning?: string };

const EVENTS: [keyof Notifications, string][] = [
  ['agent_finished', 'An agent finished'],
  ['agent_needs_input', 'An agent needs input or approval'],
  ['agent_errored', 'An agent hit an error'],
  ['pr_activity', 'A pull request was opened'],
];

function leaseWords(lease: Lease, phone: boolean): string {
  const here = phone ? `the computer this phone is connected to (${lease.machine})` : `this computer (${lease.machine})`;
  switch (lease.role) {
    case 'active': return `Active on ${here}.`;
    case 'standby': return `Active on ${lease.other || 'another computer'}. ${phone ? 'The connected computer' : 'This computer'} does not answer.`;
    case 'switching': return `Switching to ${here}. Waiting for ${lease.other || 'the other computer'} to stop, which takes up to a minute.`;
    case 'free': return 'Not running on any computer.';
    default: return 'Checking which computer runs this bot.';
  }
}

export function DiscordSettings({ source }: { source: Source }) {
  const phone = source.kind === 'account';
  const [data, setData] = useState<Overview | null>(null);
  const [token, setToken] = useState('');
  const [editing, setEditing] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [installUrl, setInstallUrl] = useState<string | null>(null);
  const [channel, setChannel] = useState('');
  const [appId, setAppId] = useState('');
  const [appIdNote, setAppIdNote] = useState<{ ok: boolean; text: string } | null>(null);
  const [tested, setTested] = useState(false);

  const load = useCallback(async () => {
    const next = await source.command({ type: 'discord_settings' }, 'discord_settings') as unknown as Overview;
    setData(next);
    setChannel((current) => current || next.notifications.channel_id);
    setAppId((current) => current || next.app_id || '');
    return next;
  }, [source]);
  useEffect(() => {
    void load().catch((e: Error) => setNotice({ ok: false, text: e.message || 'Noyce did not answer. Check that it is running, then reopen Settings.' }));
    const timer = window.setInterval(() => { void load().catch(() => undefined); }, 5000);
    return () => window.clearInterval(timer);
  }, [load]);

  const act = async (request: Record<string, unknown>, reply: string, done?: (answer: Record<string, unknown>) => string | null) => {
    setBusy(true); setNotice(null);
    try {
      const answer = await source.command(request, reply, 30000) as unknown as Record<string, unknown>;
      if (answer.type === 'discord_settings') setData(answer as unknown as Overview);
      const text = done?.(answer);
      if (text) setNotice({ ok: true, text });
    } catch (e) {
      setNotice({ ok: false, text: (e as Error).message || 'Noyce did not answer. Check that it is running, then try again.' });
    } finally {
      setBusy(false);
    }
  };
  const save = () => act({ type: 'discord_token_save', value: token.trim() }, 'discord_settings', () => {
    setToken(''); setEditing(false);
    return 'Saved. Choose Test connection to check it.';
  });
  const remove = () => act({ type: 'discord_token_remove' }, 'discord_settings', () => {
    setConfirmRemove(false);
    return 'The bot token was removed. The Discord bot stops listening.';
  });
  const saveAppId = async () => {
    const problem = appIdProblem(appId);
    if (problem) { setAppIdNote({ ok: false, text: problem }); return; }
    setBusy(true); setAppIdNote(null); setNotice(null);
    try {
      const answer = await source.command({ type: 'discord_app_id_save', value: appId.trim() }, 'discord_settings', 30000) as unknown as Overview;
      setData(answer);
      setInstallUrl(null);
      setAppIdNote({ ok: true, text: appId.trim() ? 'Application ID saved. The invite link in step 5 is ready.' : 'Application ID cleared.' });
    } catch (e) {
      setAppIdNote({ ok: false, text: (e as Error).message || 'Noyce did not answer. Check that it is running, then try again.' });
    } finally {
      setBusy(false);
    }
  };
  const test = async () => {
    setBusy(true); setNotice(null);
    try {
      const reply = await source.command({ type: 'discord_test' }, 'discord_test', 30000) as unknown as TestReply;
      if (reply.install_url && !reply.warning) setInstallUrl(reply.install_url);
      setTested(!reply.warning);
      setNotice(reply.warning ? { ok: false, text: reply.warning } : { ok: true, text: reply.message });
      void load().then((next) => setAppId(next.app_id || '')).catch(() => undefined);
    } catch (e) {
      setTested(false);
      setNotice({ ok: false, text: (e as Error).message || 'Noyce did not answer. Check that it is running, then try again.' });
    } finally {
      setBusy(false);
    }
  };
  const takeOver = () => act({ type: 'discord_take_over' }, 'discord_settings', () => (phone ? 'The connected computer is taking over the bot.' : 'This computer is taking over the bot.'));
  const saveNotifications = (patch: Partial<Notifications>) => act({ type: 'discord_notifications_save', ...patch }, 'discord_settings', () => 'Notification settings saved.');
  const testNotification = () => act({ type: 'discord_notify_test' }, 'discord_notify_test', () => 'Test notification sent.');

  const saved = Boolean(data?.token_saved);
  const showInput = !saved || editing;
  const link = installUrl || data?.install_url || null;
  const status = data?.status;
  const lease = data?.lease;
  const notifications = data?.notifications;

  if (!data && !notice) {
    return (
      <section className="set-group" aria-labelledby="discord-title">
        <h2 id="discord-title">Discord bot</h2>
        <div className="set-card"><SkRows n={3} /></div>
      </section>
    );
  }

  return (
    <>
      <IntegrationStatus connected={saved} />
      <IntegrationCard
        title="Discord bot"
        intro={<>People mention the bot, message it directly, or type <code>/noyce run</code>, and it replies in a thread for each request. The bot is your own Discord app, and Noyce connects out to Discord, so it needs no public address.</>}
      >
        <ol className="guide-steps">
          <Step n={1} title="Create the app" done={Boolean(data?.app_id) || saved}>
            <p className="set-desc">Open the Discord Developer Portal, choose <b>New Application</b>, name it (for example Noyce), and accept the terms.</p>
            <div className="int-actions">
              <a className="btn outline" href={PORTAL} target="_blank" rel="noreferrer">Open the Developer Portal</a>
            </div>
          </Step>
          <Step n={2} title="Copy the Application ID" done={Boolean(data?.app_id)}>
            <p className="set-desc">On <b>General Information</b>, copy <b>Application ID</b>. It is not a secret.</p>
            <Field label="Application ID" htmlFor="discord-app-id">
              <input id="discord-app-id" inputMode="numeric" autoComplete="off" placeholder="123456789012345678" value={appId} onChange={(e) => { setAppId(e.target.value); setAppIdNote(null); }} aria-invalid={Boolean(appIdNote && !appIdNote.ok)} />
            </Field>
            <IntegrationActions>
              <button type="button" className="btn primary" disabled={busy || appId.trim() === (data?.app_id ?? '')} onClick={() => void saveAppId()}>Save ID</button>
            </IntegrationActions>
            {appIdNote && <p className={appIdNote.ok ? 'set-desc' : 'error'} role={appIdNote.ok ? 'status' : 'alert'}>{appIdNote.text}</p>}
          </Step>
          <Step n={3} title="Paste the bot token" done={saved}>
            <p className="set-desc">Open <b>Bot</b>, choose <b>Reset Token</b>, confirm, and copy the token. Discord shows it once.</p>
            {showInput ? (
              <>
                <Field label="Bot token" htmlFor="discord-token" hint={`Saved in ${phone ? "the connected computer's" : "this computer's"} credential store, never in Noyce's files or logs.`}>
                  <PasswordInput id="discord-token" autoComplete="off" placeholder="Paste the token from the Bot page" value={token} onChange={(e) => setToken(e.target.value)} />
                </Field>
                <IntegrationActions>
                  <button type="button" className="btn primary" disabled={busy || !token.trim()} onClick={() => void save()}>Save</button>
                  {editing && <button type="button" className="btn outline" disabled={busy} onClick={() => { setEditing(false); setToken(''); }}>Cancel</button>}
                </IntegrationActions>
              </>
            ) : (
              <>
                <Field label="Bot token"><p className="set-desc" id="discord-token">Set. Stored in the credential store.</p></Field>
                {confirmRemove ? (
                  <div className="int-actions" role="group" aria-label="Remove the bot token">
                    <span className="set-desc">Remove the token? The Discord bot stops listening.</span>
                    <button type="button" className="btn outline" disabled={busy} onClick={() => setConfirmRemove(false)}>Cancel</button>
                    <button type="button" className="btn danger" disabled={busy} onClick={() => void remove()}>Remove</button>
                  </div>
                ) : (
                  <IntegrationActions>
                    <button type="button" className="btn outline" disabled={busy} onClick={() => { setEditing(true); setNotice(null); }}>Replace</button>
                    <button type="button" className="btn danger" disabled={busy} onClick={() => setConfirmRemove(true)}>Remove</button>
                  </IntegrationActions>
                )}
              </>
            )}
          </Step>
          <Step n={4} title="Leave Message Content Intent off" done={saved}>
            <p className="set-desc">On the <b>Bot</b> page, under Privileged Gateway Intents, nothing needs turning on. Discord sends the text of mentions, direct messages and <code>/noyce</code> commands without it.</p>
          </Step>
          <Step n={5} title="Invite the bot to your server" done={tested}>
            {link ? (
              <>
                <div className="int-actions">
                  <a className="btn outline" href={link} target="_blank" rel="noreferrer">Add the bot to a server</a>
                </div>
                <p className="set-desc">
                  Asks for {(data?.permissions ?? []).join(', ')}{data?.permission_bits ? ` (permissions ${data.permission_bits})` : ''}, and the <code>applications.commands</code> scope for <code>/noyce</code>. Nothing more.
                </p>
              </>
            ) : (
              <p className="set-desc">Save the Application ID in step 2 to get the invite link.</p>
            )}
          </Step>
          <Step n={6} title="Test" done={tested}>
            <p className="set-desc">Logs in as the bot and reports which servers it is in.</p>
            <IntegrationActions>
              <button type="button" className="btn outline" disabled={busy || !saved} onClick={() => void test()}>{busy ? 'Working...' : 'Test connection'}</button>
            </IntegrationActions>
            {!saved && <p className="set-desc">Paste the bot token in step 3 first.</p>}
          </Step>
        </ol>
        {notice && <p className={notice.ok ? 'set-desc' : 'error'} role={notice.ok ? 'status' : 'alert'}>{notice.text}</p>}
        {saved && status?.state === 'error' && <p className="error" role="alert">{status.last_error} {status.recovery}</p>}
        {saved && status?.state === 'connected' && <p className="set-desc">{status.detail}{status.note ? `. ${status.note}` : ''}</p>}
      </IntegrationCard>

      {saved && lease && (
        <section className="set-group" aria-labelledby="discord-machine-title">
          <h2 id="discord-machine-title">Which computer runs the bot</h2>
          <div className="set-card">
            <div className="set-form">
              <p className="set-desc">A bot runs on one computer at a time, so each request is answered once.</p>
              <p className="set-desc" role="status" data-testid="discord-lease">{leaseWords(lease, phone)}</p>
              {lease.message && <p className="error" role="alert">{lease.message} {lease.recovery}</p>}
              {(lease.role === 'standby' || lease.role === 'free') && (
                <div className="slack-actions">
                  <button type="button" className="btn primary" disabled={busy} onClick={() => void takeOver()}>Use on this machine</button>
                </div>
              )}
            </div>
          </div>
        </section>
      )}

      {saved && notifications && (
        <section className="set-group" aria-labelledby="discord-notify-title">
          <h2 id="discord-notify-title">Notifications</h2>
          <div className="set-card">
            <div className="set-form">
              <div className="bots-switch-row">
                <span className="grow">Post agent updates to a channel</span>
                <Switch on={notifications.enabled} label="Post agent updates to a channel" onChange={(on) => void saveNotifications({ enabled: on, channel_id: channel.trim() })} />
              </div>
              <p className="set-desc">Project, agent and what happened, with a pull request link. Never chat text. Only the computer running the bot sends them.</p>
              <label htmlFor="discord-channel">Channel ID</label>
              <input id="discord-channel" value={channel} placeholder="Right-click the channel, Copy Channel ID" onChange={(e) => setChannel(e.target.value)} onBlur={() => { if (channel.trim() !== notifications.channel_id) void saveNotifications({ channel_id: channel.trim() }); }} />
              {EVENTS.map(([key, label]) => (
                <div className="bots-switch-row" key={key}>
                  <span className="grow">{label}</span>
                  <Switch on={Boolean(notifications[key])} label={label} onChange={(on) => void saveNotifications({ [key]: on })} />
                </div>
              ))}
              <div className="slack-actions">
                <button type="button" className="btn outline" disabled={busy || !notifications.channel_id} onClick={() => void testNotification()}>Send a test notification</button>
              </div>
            </div>
          </div>
        </section>
      )}
    </>
  );
}
