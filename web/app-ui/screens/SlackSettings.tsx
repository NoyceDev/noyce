// Settings > Slack: a guided setup for the person's own Slack app (bot token xoxb and app-level
// token xapp), with a pasted token or incoming webhook under "Other ways to connect". Then a
// default channel, per-project overrides, and metadata-only events.
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { useKept } from '../data/kept';
import type { DesktopApi } from '../data/source';
import { Icon } from '../ui/Icon';
import { EmptyState } from '../ui/Primitives';
import { PasswordInput } from '../ui/PasswordInput';
import { Field, IntegrationActions, IntegrationStatus } from '../ui/Integration';
import { SkRows } from '../ui/Skeleton';
import { explainServiceError } from '../ui/service-error';
import { Row, Segmented, Switch } from './Settings';
import { SlackGuidedSetup } from './SlackGuidedSetup';
import {
  DEFAULT_SLACK_EVENTS as DEFAULT_EVENTS,
  EMPTY_SLACK_SETTINGS as EMPTY_SETTINGS,
  filterSlackChannels,
  formatSlackStatusLabel,
  validateSlackCredentialInput,
  type SlackChannel,
  type SlackChannelRef,
  type SlackMode,
  type SlackSettingsState,
} from '../ui/slack-helpers';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';

type NoticeArea = 'connection' | 'channels' | 'notifications';

function ChannelPicker({
  channels,
  selected,
  placeholder,
  disabled,
  onSelect,
}: {
  channels: SlackChannel[];
  selected: SlackChannelRef | null;
  placeholder: string;
  disabled?: boolean;
  onSelect: (channel: SlackChannelRef) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const wrapRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const listId = useId();

  const close = (refocus: boolean) => {
    setOpen(false);
    setQuery('');
    setActive(0);
    if (refocus) triggerRef.current?.focus();
  };

  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (!wrapRef.current?.contains(e.target as Node)) setOpen(false);
    };
    // Capture phase so Escape closes only the list, not the Settings dialog behind it.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      close(true);
    };
    window.addEventListener('pointerdown', onDown);
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('pointerdown', onDown);
      window.removeEventListener('keydown', onKey, true);
    };
  }, [open]);

  const filtered = useMemo(() => filterSlackChannels(channels, query), [channels, query]);

  const choose = (ch: SlackChannel) => {
    onSelect({ id: ch.id, name: ch.name });
    close(true);
  };

  const onSearchKey = (e: React.KeyboardEvent) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActive((i) => Math.min(i + 1, Math.max(filtered.length - 1, 0)));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive((i) => Math.max(i - 1, 0));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const ch = filtered[active];
      if (ch) choose(ch);
    }
  };

  useEffect(() => {
    if (!open) return;
    document.getElementById(`${listId}-${active}`)?.scrollIntoView?.({ block: 'nearest' });
  }, [open, active, listId]);

  return (
    <div className="slack-picker" ref={wrapRef}>
      <button
        ref={triggerRef}
        type="button"
        className="btn outline slack-picker-btn"
        disabled={disabled}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => (open ? close(false) : setOpen(true))}
      >
        <span className="slack-picker-label">
          {selected ? `#${selected.name}` : placeholder}
        </span>
        <Icon name="chevronDown" size={14} />
      </button>
      {open && (
        <div className="menu slack-picker-menu">
          <div className="slack-search-wrap">
            <input
              type="text"
              className="slack-search"
              placeholder="Search channels..."
              aria-label="Search Slack channels"
              role="combobox"
              aria-expanded="true"
              aria-controls={`${listId}-list`}
              aria-activedescendant={filtered[active] ? `${listId}-${active}` : undefined}
              value={query}
              onKeyDown={onSearchKey}
              onChange={(e) => {
                setQuery(e.target.value);
                setActive(0);
              }}
              autoFocus
            />
          </div>
          {filtered.length === 0 ? (
            <EmptyState size="inline" title={query.trim() ? 'No channels match.' : 'No channels to show.'} />
          ) : (
            <div className="slack-channel-list" role="listbox" id={`${listId}-list`} aria-label="Slack channels">
              {filtered.map((ch, i) => (
                <button
                  key={ch.id}
                  id={`${listId}-${i}`}
                  type="button"
                  role="option"
                  tabIndex={-1}
                  aria-selected={selected?.id === ch.id}
                  data-active={selected?.id === ch.id || i === active ? 'true' : undefined}
                  className="menu-item"
                  onMouseEnter={() => setActive(i)}
                  onClick={() => choose(ch)}
                >
                  <span className="grow">
                    <strong>#{ch.name}</strong>
                    {ch.is_private && <span className="slack-badge icon-badge" title="Private channel"><Icon name="lock" size={12} /><span className="sr-only">Private</span></span>}
                    {!ch.is_member && (
                      <span className="sub slack-invite">Bot not in this channel. Invite it in Slack first with /invite.</span>
                    )}
                  </span>
                </button>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export function SlackSettings({ api }: { api: DesktopApi }) {
  const [settings, setSettings] = useKept<SlackSettingsState | null>(api, 'slack', null);
  const [secretInput, setSecretInput] = useState('');
  const [channels, setChannels] = useState<SlackChannel[]>([]);
  const [channelsLoading, setChannelsLoading] = useState(false);
  const [newProjectKey, setNewProjectKey] = useState('');
  const [busy, setBusy] = useState(false);
  const [notice, setNoticeState] = useState<{ text: string; area: NoticeArea; retry?: () => void } | null>(null);
  const [channelNote, setChannelNote] = useState('');
  const [draftMode, setDraftMode] = useState<SlackMode>('bot_token');
  const [confirmDisconnect, setConfirmDisconnect] = useState(false);
  // "Other ways to connect" starts open only for someone already using a webhook.
  const [otherOpen, setOtherOpen] = useState<boolean | null>(null);
  const toast = useTransientNotice();
  const [, say] = toast;
  const setNotice = useCallback(
    (n: { kind: 'ok' | 'err'; text: string; area?: NoticeArea; retry?: () => void } | null) => {
      say(n?.kind === 'ok' ? n.text : '');
      setNoticeState(n?.kind === 'err' ? { ...n, area: n.area ?? 'connection' } : null);
    },
    [say],
  );
  const failNotice = useCallback(
    (err: unknown, fallback: string, area: NoticeArea, retry: () => void) => {
      const explained = explainServiceError(err, 'Slack', fallback);
      setNotice({ kind: 'err', text: explained.text, area, ...(explained.retryable ? { retry } : {}) });
    },
    [setNotice],
  );

  const loadSettings = useCallback(async (): Promise<void> => {
    try {
      const data = await api.get<SlackSettingsState>('settings/slack');
      setSettings({
        ...EMPTY_SETTINGS,
        ...data,
        events: { ...DEFAULT_EVENTS, ...(data.events ?? {}) },
        project_channels: data.project_channels ?? {},
      });
    } catch (err) {
      setSettings(EMPTY_SETTINGS);
      failNotice(err, 'Could not load Slack settings from the desktop daemon.', 'connection', () => void loadSettings());
    }
  }, [api, failNotice, setSettings]);

  const loadChannels = useCallback(async (): Promise<void> => {
    setChannelsLoading(true);
    try {
      const res = await api.get<{ channels?: SlackChannel[]; note?: string | null }>('settings/slack/channels');
      setChannels(res.channels ?? []);
      setChannelNote(res.note ?? '');
    } catch (err) {
      failNotice(err, 'Could not load Slack channels.', 'channels', () => void loadChannels());
    } finally {
      setChannelsLoading(false);
    }
  }, [api, failNotice]);

  useEffect(() => {
    void loadSettings();
  }, [loadSettings]);

  useEffect(() => {
    if (settings) setDraftMode(settings.mode);
  }, [settings?.mode]);

  useEffect(() => {
    if (settings?.has_secret && settings.mode === 'bot_token') {
      void loadChannels();
    }
  }, [settings?.has_secret, settings?.mode, loadChannels]);

  if (!settings) return <SkRows n={4} />;

  const persist = async (next: SlackSettingsState, newSecret?: string, area: NoticeArea = 'notifications') => {
    setBusy(true);
    setNotice(null);
    try {
      const saved = await api.post<SlackSettingsState>('settings/slack', {
        ...next,
        secret: newSecret?.trim() ? newSecret.trim() : undefined,
      });
      setSettings({
        ...EMPTY_SETTINGS,
        ...saved,
        events: { ...DEFAULT_EVENTS, ...(saved.events ?? {}) },
        project_channels: saved.project_channels ?? {},
      });
      if (newSecret?.trim()) {
        setSecretInput('');
      }
      setNotice({ kind: 'ok', text: 'Slack settings saved.', area });
      if (saved.has_secret && saved.mode === 'bot_token') {
        void loadChannels();
      }
    } catch (err) {
      failNotice(err, 'Could not save Slack settings.', area, () => void persist(next, newSecret, area));
    } finally {
      setBusy(false);
    }
  };

  const modeChanged = draftMode !== settings.mode;
  // A stored credential only counts for the method it was saved under.
  const storedFits = settings.has_secret && !modeChanged;

  const handleTestConnection = async () => {
    const validationErr = validateSlackCredentialInput(draftMode, secretInput, storedFits);
    if (validationErr) {
      setNotice({ kind: 'err', text: validationErr });
      return;
    }
    setBusy(true);
    setNotice(null);
    try {
      const res = await api.post<{ ok: boolean; workspace_name?: string | null; bot_user?: string | null; message?: string }>(
        'settings/slack/test-connection',
        {
          mode: draftMode,
          secret: secretInput.trim() || undefined,
        },
      );
      if (res.ok) {
        const next: SlackSettingsState = {
          ...settings,
          workspace_name: res.workspace_name ?? settings.workspace_name,
          bot_user: res.bot_user ?? settings.bot_user,
        };
        setSettings(next);
        setNotice({
          kind: 'ok',
          text: draftMode === 'webhook'
            ? 'The URL format looks valid. Use Send test message to confirm Slack actually receives posts.'
            : res.workspace_name
              ? `Connection verified for ${res.workspace_name}.`
              : 'Slack connection verified.',
        });
      } else {
        setNotice({ kind: 'err', text: res.message ?? 'Slack connection test failed.' });
      }
    } catch (err) {
      failNotice(err, 'Could not reach the desktop daemon to test Slack.', 'connection', () => void handleTestConnection());
    } finally {
      setBusy(false);
    }
  };

  const handleSaveConnection = async () => {
    const validationErr = validateSlackCredentialInput(draftMode, secretInput, storedFits);
    if (validationErr) {
      setNotice({ kind: 'err', text: validationErr });
      return;
    }
    await persist({ ...settings, mode: draftMode, enabled: true }, secretInput, 'connection');
  };

  const handleDisconnect = async () => {
    setConfirmDisconnect(false);
    setBusy(true);
    setNotice(null);
    try {
      await api.del('settings/slack');
      setSettings(EMPTY_SETTINGS);
      setSecretInput('');
      setChannels([]);
      setNotice({ kind: 'ok', text: 'Slack disconnected and credentials removed from OS keychain.' });
    } catch (err) {
      failNotice(err, 'Could not disconnect Slack.', 'connection', () => void handleDisconnect());
    } finally {
      setBusy(false);
    }
  };

  const handleSendTestMessage = async () => {
    setBusy(true);
    setNotice(null);
    try {
      const res = await api.post<{ ok: boolean; message?: string }>('settings/slack/test-message', {
        channel: settings.default_channel ?? undefined,
      });
      if (res.ok) {
        setNotice({ kind: 'ok', text: 'Test message sent to Slack.', area: 'notifications' });
      } else {
        setNotice({ kind: 'err', text: res.message ?? 'Could not send test message.', area: 'notifications' });
      }
    } catch (err) {
      failNotice(err, 'Could not send test message.', 'notifications', () => void handleSendTestMessage());
    } finally {
      setBusy(false);
    }
  };

  const renderNotice = (area: NoticeArea) =>
    notice && notice.area === area ? (
      <div className="slack-notice err" role="alert">
        <span>{notice.text}</span>
        {notice.retry && (
          <button type="button" className="btn outline" disabled={busy || channelsLoading} onClick={notice.retry}>Retry</button>
        )}
      </div>
    ) : null;

  const eventsOff = !settings.has_secret || busy || !settings.enabled;

  const projectOverrides = Object.entries(settings.project_channels);

  return (
    <>
      <Toast of={toast} />
      <SlackGuidedSetup api={api} settings={settings} onSaved={(saved) => {
        setSettings({
          ...EMPTY_SETTINGS,
          ...saved,
          events: { ...DEFAULT_EVENTS, ...(saved.events ?? {}) },
          project_channels: saved.project_channels ?? {},
        });
        if (saved.has_secret && saved.mode === 'bot_token') void loadChannels();
      }} />

      <section className="set-group" aria-labelledby="slack-connection-title">
        <h2 id="slack-connection-title">Connection</h2>
        <div className="set-card">
          <div className="int-body">
            <IntegrationStatus connected={settings.has_secret} detail={settings.has_secret ? formatSlackStatusLabel(settings) : undefined} />
            <p className="set-desc">
              {settings.has_secret
                ? 'Credentials are stored in your OS keychain and never written to plain files.'
                : 'Create the Slack app above, or use one of the other ways to connect.'}
            </p>
            <details
              className="guide-more slack-other"
              open={otherOpen ?? (settings.has_secret && settings.mode === 'webhook')}
              onToggle={(e) => setOtherOpen(e.currentTarget.open)}
            >
              <summary>Other ways to connect</summary>
              <p className="set-desc">Paste a bot token from a Slack app you already have, or use an incoming webhook to post notifications to one channel. A webhook cannot answer people.</p>
              <Field label="Connection method" hint="Bot token lets you pick channels; incoming webhook posts to one fixed channel.">
                <Segmented<SlackMode>
                  label="Slack connection method"
                  value={draftMode}
                  options={[
                    ['bot_token', 'Bot token (xoxb)'],
                    ['webhook', 'Incoming webhook'],
                  ]}
                  onChange={(mode) => setDraftMode(mode)}
                />
              </Field>
              <Field label={draftMode === 'bot_token' ? 'Bot User OAuth Token' : 'Incoming Webhook URL'} htmlFor="slack-secret-input">
                <PasswordInput
                  id="slack-secret-input"
                  placeholder={
                    storedFits
                      ? 'Stored in OS keychain (enter a new value to replace)'
                      : draftMode === 'bot_token'
                        ? 'xoxb-...'
                        : 'https://hooks.slack.com/services/...'
                  }
                  value={secretInput}
                  onChange={(e) => setSecretInput(e.target.value)}
                  autoComplete="off"
                />
              </Field>
              {modeChanged && (
                <p className="set-desc slack-hint" role="status">
                  {settings.has_secret
                    ? `The saved credential is for ${settings.mode === 'bot_token' ? 'a bot token' : 'an incoming webhook'}. Paste a ${draftMode === 'bot_token' ? 'bot token' : 'webhook URL'} and press Save to switch. Nothing changes until you save.`
                    : 'Nothing changes until you press Save.'}
                </p>
              )}
              <IntegrationActions>
                <button type="button" className="btn primary" disabled={busy} onClick={() => void handleSaveConnection()}>
                  Save
                </button>
                <button type="button" className="btn outline" disabled={busy} onClick={() => void handleTestConnection()}>
                  Test connection
                </button>
              </IntegrationActions>
            </details>
            {settings.has_secret && !confirmDisconnect && (
              <IntegrationActions>
                <button type="button" className="btn danger" disabled={busy} onClick={() => setConfirmDisconnect(true)}>
                  Disconnect
                </button>
              </IntegrationActions>
            )}
            {confirmDisconnect && (
              <div className="slack-confirm" role="alertdialog" aria-label="Confirm disconnect">
                <p className="set-desc">
                  Remove the stored Slack credential and clear these settings? Notifications stop immediately, and you will need to paste a token or webhook URL again to reconnect.
                </p>
                <div className="slack-actions">
                  <button type="button" className="btn danger" disabled={busy} onClick={() => void handleDisconnect()}>
                    Yes, disconnect
                  </button>
                  <button type="button" className="btn outline" onClick={() => setConfirmDisconnect(false)}>
                    Keep connected
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
        {renderNotice('connection')}
      </section>

      {settings.mode === 'bot_token' && (
        <section className="set-group">
          <h2>Channels</h2>
          <div className="set-card">
            <Row
              title="Default channel"
              desc={settings.has_secret ? 'Channel used when a project does not have its own override.' : 'Connect Slack above first, then choose where messages go.'}
            >
              <div className="slack-actions">
                <ChannelPicker
                  channels={channels}
                  selected={settings.default_channel}
                  placeholder={channelsLoading ? 'Loading channels...' : 'Select channel'}
                  disabled={!settings.has_secret || busy}
                  onSelect={(ch) => void persist({ ...settings, default_channel: ch })}
                />
                {settings.has_secret && (
                  <button
                    type="button"
                    className="icon-btn"
                    aria-label="Refresh channels"
                    title="Refresh channels"
                    disabled={channelsLoading || busy}
                    onClick={() => void loadChannels()}
                  >
                    <Icon name="refresh" size={16} />
                  </button>
                )}
              </div>
            </Row>
            {channelNote && <p className="set-desc slack-channel-note" role="note">{channelNote}</p>}

            <div className="set-row slack-override-header">
              <div className="grow">
                <div>Per-project channel override</div>
                <div className="set-desc">Route a specific project or repository to a different Slack channel.</div>
              </div>
            </div>

            {projectOverrides.map(([projectKey, ch]) => (
              <div key={projectKey} className="set-row slack-override-row">
                <div className="grow">
                  <div className="slack-project-key">{projectKey}</div>
                </div>
                <div className="slack-actions">
                  <ChannelPicker
                    channels={channels}
                    selected={ch}
                    placeholder="Select channel"
                    disabled={busy}
                    onSelect={(nextCh) =>
                      void persist({
                        ...settings,
                        project_channels: { ...settings.project_channels, [projectKey]: nextCh },
                      })
                    }
                  />
                  <button
                    type="button"
                    className="icon-btn danger"
                    aria-label={`Remove the channel for ${projectKey}`}
                    title="Remove"
                    disabled={busy}
                    onClick={() => {
                      const next = { ...settings.project_channels };
                      delete next[projectKey];
                      void persist({ ...settings, project_channels: next });
                    }}
                  >
                    <Icon name="trash" size={15} />
                  </button>
                </div>
              </div>
            ))}

            <div className="set-form slack-override-form">
              <label htmlFor="slack-project-override">Add project override</label>
              <div className="slack-actions">
                <input
                  id="slack-project-override"
                  type="text"
                  placeholder="Project name or full folder path (e.g. noyce)"
                  value={newProjectKey}
                  onChange={(e) => setNewProjectKey(e.target.value)}
                  disabled={!settings.has_secret || busy}
                />
                <ChannelPicker
                  channels={channels}
                  selected={null}
                  placeholder="Pick channel"
                  disabled={!settings.has_secret || !newProjectKey.trim() || busy}
                  onSelect={(ch) => {
                    const key = newProjectKey.trim();
                    if (!key) return;
                    setNewProjectKey('');
                    void persist({
                      ...settings,
                      project_channels: { ...settings.project_channels, [key]: ch },
                    });
                  }}
                />
              </div>
            </div>
          </div>
          {renderNotice('channels')}
        </section>
      )}

      <section className="set-group">
        <h2>Notifications</h2>
        <div className="set-card">
          <Row
            title="Enable Slack notifications"
            desc={`${settings.has_secret ? '' : 'Connect Slack above first. '}Sends the project, agent, status and a link. Your chats and files are never sent.`}
          >
            <Switch
              label="Enable Slack notifications"
              on={settings.enabled}
              disabled={!settings.has_secret || busy}
              onChange={(enabled) => void persist({ ...settings, enabled })}
            />
          </Row>
          {!settings.enabled && (
            <p className="set-desc slack-hint">
              {settings.has_secret
                ? 'Turn on Enable Slack notifications to choose which events are sent.'
                : 'Connect Slack above to choose which events are sent.'}
            </p>
          )}
          <Row title="Agent finished" desc="Notify when an agent completes a turn or task.">
            <Switch
              label="Notify when agent finishes"
              on={settings.events.agent_finished}
              disabled={eventsOff}
              onChange={(agent_finished) =>
                void persist({ ...settings, events: { ...settings.events, agent_finished } })
              }
            />
          </Row>
          <Row title="Agent needs input or approval" desc="Notify when an agent pauses waiting for your reply or approval.">
            <Switch
              label="Notify when agent needs input or approval"
              on={settings.events.agent_needs_input}
              disabled={eventsOff}
              onChange={(agent_needs_input) =>
                void persist({ ...settings, events: { ...settings.events, agent_needs_input } })
              }
            />
          </Row>
          <Row title="Agent errored" desc="Notify when an agent exits with an error or fails a run.">
            <Switch
              label="Notify when agent errors"
              on={settings.events.agent_errored}
              disabled={eventsOff}
              onChange={(agent_errored) =>
                void persist({ ...settings, events: { ...settings.events, agent_errored } })
              }
            />
          </Row>
          <Row title="PR opened by an agent" desc="Notify when an agent opens a pull request.">
            <Switch
              label="Notify on agent PR opened"
              on={settings.events.pr_activity}
              disabled={eventsOff}
              onChange={(pr_activity) =>
                void persist({ ...settings, events: { ...settings.events, pr_activity } })
              }
            />
          </Row>
          <Row title="Verify delivery" desc="Send a short metadata-only test notification to confirm Slack receives messages.">
            <button
              type="button"
              className="btn outline"
              disabled={!settings.has_secret || busy}
              onClick={() => void handleSendTestMessage()}
            >
              Send test message
            </button>
          </Row>
        </div>
        {renderNotice('notifications')}
      </section>
    </>
  );
}
