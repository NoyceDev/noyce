// Settings > Slack: connect with a Slack bot token (xoxb) or incoming webhook URL,
// pick a default channel and per-project overrides, and toggle metadata-only events.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { DesktopApi } from '../data/source';
import { Icon } from '../ui/Icon';
import { PasswordInput } from '../ui/PasswordInput';
import { SkRows } from '../ui/Skeleton';
import { Row, Segmented, Switch } from './Settings';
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
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (!wrapRef.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    window.addEventListener('pointerdown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('pointerdown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [open]);

  const filtered = useMemo(() => filterSlackChannels(channels, query), [channels, query]);

  return (
    <div className="slack-picker" ref={wrapRef}>
      <button
        type="button"
        className="btn outline slack-picker-btn"
        disabled={disabled}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => setOpen((prev) => !prev)}
      >
        <span className="slack-picker-label">
          {selected ? `#${selected.name}` : placeholder}
        </span>
        <Icon name="chevronDown" size={14} />
      </button>
      {open && (
        <div className="menu slack-picker-menu" role="listbox" aria-label="Slack channels">
          <div className="slack-search-wrap">
            <input
              type="text"
              className="slack-search"
              placeholder="Search channels..."
              aria-label="Search Slack channels"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              autoFocus
            />
          </div>
          {filtered.length === 0 ? (
            <div className="foot">No matching channels found.</div>
          ) : (
            <div className="slack-channel-list">
              {filtered.map((ch) => (
                <button
                  key={ch.id}
                  type="button"
                  role="option"
                  aria-selected={selected?.id === ch.id}
                  data-active={selected?.id === ch.id ? 'true' : undefined}
                  className="menu-item"
                  onClick={() => {
                    onSelect({ id: ch.id, name: ch.name });
                    setOpen(false);
                    setQuery('');
                  }}
                >
                  <span className="grow">
                    <strong>#{ch.name}</strong>
                    {ch.is_private && <span className="slack-badge">Private</span>}
                    {!ch.is_member && <span className="sub"> (run /invite)</span>}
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
  const [settings, setSettings] = useState<SlackSettingsState | null>(null);
  const [secretInput, setSecretInput] = useState('');
  const [channels, setChannels] = useState<SlackChannel[]>([]);
  const [channelsLoading, setChannelsLoading] = useState(false);
  const [newProjectKey, setNewProjectKey] = useState('');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ kind: 'ok' | 'err'; text: string } | null>(null);

  const loadSettings = useCallback(async () => {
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
      setNotice({
        kind: 'err',
        text: err instanceof Error ? err.message : 'Could not load Slack settings from the desktop daemon.',
      });
    }
  }, [api]);

  const loadChannels = useCallback(async () => {
    setChannelsLoading(true);
    try {
      const res = await api.get<{ channels?: SlackChannel[]; message?: string }>('settings/slack/channels');
      setChannels(res.channels ?? []);
    } catch (err) {
      setNotice({
        kind: 'err',
        text: err instanceof Error ? err.message : 'Could not load Slack channels.',
      });
    } finally {
      setChannelsLoading(false);
    }
  }, [api]);

  useEffect(() => {
    void loadSettings();
  }, [loadSettings]);

  useEffect(() => {
    if (settings?.has_secret && settings.mode === 'bot_token') {
      void loadChannels();
    }
  }, [settings?.has_secret, settings?.mode, loadChannels]);

  if (!settings) return <SkRows n={4} />;

  const persist = async (next: SlackSettingsState, newSecret?: string) => {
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
      setNotice({ kind: 'ok', text: 'Slack settings saved.' });
      if (saved.has_secret && saved.mode === 'bot_token') {
        void loadChannels();
      }
    } catch (err) {
      setNotice({
        kind: 'err',
        text: err instanceof Error ? err.message : 'Could not save Slack settings.',
      });
    } finally {
      setBusy(false);
    }
  };

  const handleTestConnection = async () => {
    const validationErr = validateSlackCredentialInput(settings.mode, secretInput, settings.has_secret);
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
          mode: settings.mode,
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
          text: res.workspace_name
            ? `Connection verified for ${res.workspace_name}.`
            : 'Slack connection verified.',
        });
      } else {
        setNotice({ kind: 'err', text: res.message ?? 'Slack connection test failed.' });
      }
    } catch (err) {
      setNotice({
        kind: 'err',
        text: err instanceof Error ? err.message : 'Could not reach the desktop daemon to test Slack.',
      });
    } finally {
      setBusy(false);
    }
  };

  const handleSaveConnection = async () => {
    const validationErr = validateSlackCredentialInput(settings.mode, secretInput, settings.has_secret);
    if (validationErr) {
      setNotice({ kind: 'err', text: validationErr });
      return;
    }
    await persist({ ...settings, enabled: true }, secretInput);
  };

  const handleDisconnect = async () => {
    setBusy(true);
    setNotice(null);
    try {
      await api.del('settings/slack');
      setSettings(EMPTY_SETTINGS);
      setSecretInput('');
      setChannels([]);
      setNotice({ kind: 'ok', text: 'Slack disconnected and credentials removed from OS keychain.' });
    } catch (err) {
      setNotice({
        kind: 'err',
        text: err instanceof Error ? err.message : 'Could not disconnect Slack.',
      });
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
        setNotice({ kind: 'ok', text: 'Test message sent to Slack.' });
      } else {
        setNotice({ kind: 'err', text: res.message ?? 'Could not send test message.' });
      }
    } catch (err) {
      setNotice({
        kind: 'err',
        text: err instanceof Error ? err.message : 'Could not send test message.',
      });
    } finally {
      setBusy(false);
    }
  };

  const projectOverrides = Object.entries(settings.project_channels);

  return (
    <>
      <section className="set-group">
        <h2>Connection</h2>
        <div className="set-card">
          <Row
            title="Status"
            desc={
              settings.has_secret
                ? 'Credentials are stored in your OS keychain and never written to plain files.'
                : 'Connect a Slack bot token or incoming webhook to receive agent notifications.'
            }
          >
            <span className={`slack-status${settings.has_secret ? ' connected' : ''}`}>
              {formatSlackStatusLabel(settings)}
            </span>
          </Row>
          <Row title="Connection method" desc="Bot token lets you pick channels; incoming webhook posts to one fixed channel.">
            <Segmented<SlackMode>
              label="Slack connection method"
              value={settings.mode}
              options={[
                ['bot_token', 'Bot token (xoxb)'],
                ['webhook', 'Incoming webhook'],
              ]}
              onChange={(mode) => setSettings({ ...settings, mode })}
            />
          </Row>
          <div className="set-form">
            <label htmlFor="slack-secret-input">
              {settings.mode === 'bot_token' ? 'Bot User OAuth Token' : 'Incoming Webhook URL'}
            </label>
            <PasswordInput
              id="slack-secret-input"
              placeholder={
                settings.has_secret
                  ? 'Stored in OS keychain (enter a new value to replace)'
                  : settings.mode === 'bot_token'
                    ? 'xoxb-...'
                    : 'https://hooks.slack.com/services/...'
              }
              value={secretInput}
              onChange={(e) => setSecretInput(e.target.value)}
              autoComplete="off"
            />
            <div className="slack-actions">
              <button type="button" className="btn outline" disabled={busy} onClick={() => void handleTestConnection()}>
                Test connection
              </button>
              <button type="button" className="btn primary" disabled={busy} onClick={() => void handleSaveConnection()}>
                Save
              </button>
              {settings.has_secret && (
                <button type="button" className="btn danger" disabled={busy} onClick={() => void handleDisconnect()}>
                  Disconnect
                </button>
              )}
            </div>
          </div>
        </div>
      </section>

      {notice && (
        <div className={`slack-notice ${notice.kind}`} role={notice.kind === 'err' ? 'alert' : 'status'}>
          {notice.text}
        </div>
      )}

      {settings.mode === 'bot_token' && (
        <section className="set-group">
          <h2>Channels</h2>
          <div className="set-card">
            <Row
              title="Default channel"
              desc="Channel used when a project does not have its own override."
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
                    className="btn outline"
                    disabled={channelsLoading || busy}
                    onClick={() => void loadChannels()}
                  >
                    Refresh
                  </button>
                )}
              </div>
            </Row>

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
                    className="btn danger"
                    disabled={busy}
                    onClick={() => {
                      const next = { ...settings.project_channels };
                      delete next[projectKey];
                      void persist({ ...settings, project_channels: next });
                    }}
                  >
                    Remove
                  </button>
                </div>
              </div>
            ))}

            <div className="set-form">
              <label htmlFor="slack-project-override">Add project override</label>
              <div className="slack-actions">
                <input
                  id="slack-project-override"
                  type="text"
                  placeholder="Project name or path (e.g. gnomcode)"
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
        </section>
      )}

      <section className="set-group">
        <h2>Notifications</h2>
        <div className="set-card">
          <Row
            title="Enable Slack notifications"
            desc="Only event metadata is sent (project, agent, status, and link). Chat content, prompts, and file contents are never sent."
          >
            <Switch
              label="Enable Slack notifications"
              on={settings.enabled}
              disabled={!settings.has_secret || busy}
              onChange={(enabled) => void persist({ ...settings, enabled })}
            />
          </Row>
          <Row title="Agent finished" desc="Notify when an agent completes a turn or task.">
            <Switch
              label="Notify when agent finishes"
              on={settings.events.agent_finished}
              disabled={!settings.has_secret || busy}
              onChange={(agent_finished) =>
                void persist({ ...settings, events: { ...settings.events, agent_finished } })
              }
            />
          </Row>
          <Row title="Agent needs input or approval" desc="Notify when an agent pauses waiting for your reply or approval.">
            <Switch
              label="Notify when agent needs input or approval"
              on={settings.events.agent_needs_input}
              disabled={!settings.has_secret || busy}
              onChange={(agent_needs_input) =>
                void persist({ ...settings, events: { ...settings.events, agent_needs_input } })
              }
            />
          </Row>
          <Row title="Agent errored" desc="Notify when an agent exits with an error or fails a run.">
            <Switch
              label="Notify when agent errors"
              on={settings.events.agent_errored}
              disabled={!settings.has_secret || busy}
              onChange={(agent_errored) =>
                void persist({ ...settings, events: { ...settings.events, agent_errored } })
              }
            />
          </Row>
          <Row title="PR opened or merged by an agent" desc="Notify when an agent opens or merges a pull request.">
            <Switch
              label="Notify on agent PR opened or merged"
              on={settings.events.pr_activity}
              disabled={!settings.has_secret || busy}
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
      </section>
    </>
  );
}
