// Settings > Discord: the bot token, which computer runs the bot, and notifications. Works the
// same on the desktop and on a phone over Remote. The token goes straight to the desktop's
// system credential store; Noyce only ever shows whether one is set, never the value.
import { useCallback, useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { PasswordInput } from '../ui/PasswordInput';
import { SkRows } from '../ui/Skeleton';
import { Switch } from './Settings';

type Notice = { ok: boolean; text: string };
type Lease = { role: 'checking' | 'active' | 'standby' | 'free' | 'switching'; machine: string; other?: string | null; message?: string | null; recovery?: string | null };
type Status = { state?: string; detail?: string; last_error?: string; recovery?: string; note?: string };
type Notifications = { enabled: boolean; channel_id: string; agent_finished: boolean; agent_needs_input: boolean; agent_errored: boolean; pr_activity: boolean };
type Overview = {
  type: 'discord_settings';
  token_saved: boolean;
  install_url?: string | null;
  permissions: string[];
  status?: Status | null;
  lease: Lease;
  notifications: Notifications;
};
type TestReply = { type: 'discord_test'; message: string; install_url?: string };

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

  const load = useCallback(async () => {
    const next = await source.command({ type: 'discord_settings' }, 'discord_settings') as unknown as Overview;
    setData(next);
    setChannel((current) => current || next.notifications.channel_id);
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
  const test = () => act({ type: 'discord_test' }, 'discord_test', (answer) => {
    const reply = answer as unknown as TestReply;
    if (reply.install_url) setInstallUrl(reply.install_url);
    return reply.message;
  });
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
                <p className="set-desc">Saved in {phone ? "the connected computer's" : "this computer's"} credential store, never in Noyce's files or logs.</p>
                <div className="slack-actions">
                  <button type="button" className="btn primary" disabled={busy || !token.trim()} onClick={() => void save()}>Save</button>
                  {editing && <button type="button" className="btn outline" disabled={busy} onClick={() => { setEditing(false); setToken(''); }}>Cancel</button>}
                </div>
              </>
            ) : (
              <>
                <p className="set-desc" id="discord-token">Set. Stored in the credential store.</p>
                {confirmRemove ? (
                  <div className="slack-actions" role="group" aria-label="Remove the bot token">
                    <span className="set-desc">Remove the token? The Discord bot stops listening.</span>
                    <button type="button" className="btn danger" disabled={busy} onClick={() => void remove()}>Remove</button>
                    <button type="button" className="btn outline" disabled={busy} onClick={() => setConfirmRemove(false)}>Cancel</button>
                  </div>
                ) : (
                  <div className="slack-actions">
                    <button type="button" className="btn outline" disabled={busy} onClick={() => void test()}>{busy ? 'Working...' : 'Test connection'}</button>
                    <button type="button" className="btn outline" disabled={busy} onClick={() => { setEditing(true); setNotice(null); }}>Replace</button>
                    <button type="button" className="btn danger" disabled={busy} onClick={() => setConfirmRemove(true)}>Remove</button>
                  </div>
                )}
              </>
            )}
            {notice && <p className={notice.ok ? 'set-desc' : 'error'} role={notice.ok ? 'status' : 'alert'}>{notice.text}</p>}
            {saved && status?.state === 'error' && <p className="error" role="alert">{status.last_error} {status.recovery}</p>}
            {saved && status?.state === 'connected' && <p className="set-desc">{status.detail}{status.note ? `. ${status.note}` : ''}</p>}
            {link && (
              <p className="set-desc">
                <a href={link} target="_blank" rel="noreferrer">Add the bot to a server</a>. The link asks for these permissions:{' '}
                {(data?.permissions ?? []).join(', ')}, and the <code>applications.commands</code> scope for <code>/noyce</code>.
              </p>
            )}
          </div>
        </div>
      </section>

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
