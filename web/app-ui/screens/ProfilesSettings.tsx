import { useCallback, useEffect, useState } from 'react';
import { Icon } from '../ui/Icon';
import { announceChange, useDataChanged } from '../data/changes';
import { useKept } from '../data/kept';
import {
  PROFILE_AGENTS,
  PROFILE_COLORS,
  activateUnifiedProfile,
  deleteUnifiedProfile,
  listUnifiedProfiles,
  saveUnifiedProfile,
  setUnifiedProfileAgentEnabled,
  unlinkUnifiedProfileAgent,
  type AccountMode,
  type ProfileAgentConfig,
  type ProfileCopyOptions,
  type UnifiedProfile,
} from '../data/profiles';
import type { Source } from '../data/source';
import { Confirm } from '../ui/Confirm';
import { Select, SelectOption } from '../ui/Select';
import { LoadingState, SkRows } from '../ui/Skeleton';
import { Row, Switch } from './Settings';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';

const DEFAULT_COPY: ProfileCopyOptions = {
  source_profile_id: 'default',
  agents: true,
  git_forges: false,
  issue_trackers: false,
  bots_and_chat: false,
  mcp_servers: false,
};

function defaultAgentsMap(mode: AccountMode['mode'] = 'shared'): Record<string, ProfileAgentConfig> {
  const out: Record<string, ProfileAgentConfig> = {};
  for (const a of PROFILE_AGENTS) {
    out[a.id] = {
      enabled: true,
      account_mode: mode === 'isolated' ? { mode: 'isolated' } : { mode: 'shared' },
      default_model: null,
    };
  }
  return out;
}

function parseRules(raw: string): string[] {
  return raw
    .split(/[\n,]+/)
    .map((s) => s.trim())
    .filter(Boolean);
}

function modeLabel(mode?: AccountMode): string {
  if (!mode || mode.mode === 'shared') return 'Shared host credentials';
  if (mode.mode === 'isolated') return 'Isolated credential home';
  return `Custom folder: ${mode.path}`;
}

export function ProfilesSettings({ source }: { source: Source }) {
  const [profiles, setProfiles] = useKept<UnifiedProfile[] | null>(source, 'profiles', null);
  const [activeId, setActiveId] = useKept(source, 'active profile', 'default');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const toast = useTransientNotice();
  const [, setNotice] = toast;
  const [problem, setProblem] = useState('');
  const [editing, setEditing] = useState<UnifiedProfile | null>(null);
  const [creating, setCreating] = useState(false);

  const [name, setName] = useState('');
  const [color, setColor] = useState(PROFILE_COLORS[0]);
  const [repoRulesText, setRepoRulesText] = useState('');
  const [folderRulesText, setFolderRulesText] = useState('');
  const [isolation, setIsolation] = useState<'shared' | 'isolated'>('shared');
  const [copyEnabled, setCopyEnabled] = useState(false);
  const [copyOpts, setCopyOpts] = useState<ProfileCopyOptions>(DEFAULT_COPY);
  const [saving, setSaving] = useState(false);

  const [confirmDelete, setConfirmDelete] = useState<UnifiedProfile | null>(null);
  const [deleteIsolatedHomes, setDeleteIsolatedHomes] = useState(false);
  const [confirmUnlink, setConfirmUnlink] = useState<{ profileId: string; agentId: string; label: string } | null>(null);
  const [busyKey, setBusyKey] = useState('');

  const load = useCallback(async () => {
    setLoading(true);
    setError('');
    try {
      const res = await listUnifiedProfiles(source);
      setProfiles(res.profiles);
      setActiveId(res.activeProfileId);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load profiles.');
      setProfiles((prev) => prev ?? []);
    } finally {
      setLoading(false);
    }
  }, [source, setProfiles, setActiveId]);

  useEffect(() => {
    void load();
  }, [load]);

  useDataChanged(source, ['profiles'], () => { void load(); });

  const openCreate = () => {
    setEditing(null);
    setCreating(true);
    setName('');
    setColor(PROFILE_COLORS[1]);
    setRepoRulesText('');
    setFolderRulesText('');
    setIsolation('isolated');
    setCopyEnabled(true);
    setCopyOpts({ ...DEFAULT_COPY, source_profile_id: activeId || 'default' });
    setNotice(''); setProblem('');
  };

  const openEdit = (profile: UnifiedProfile) => {
    setCreating(false);
    setEditing(profile);
    setName(profile.name);
    setColor(profile.color || PROFILE_COLORS[0]);
    setRepoRulesText((profile.repo_rules || []).join('\n'));
    setFolderRulesText((profile.folder_rules || []).join('\n'));
    setNotice(''); setProblem('');
  };

  const closeForm = () => {
    setCreating(false);
    setEditing(null);
  };

  const submitForm = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) {
      setProblem('Enter a profile name.');
      return;
    }
    setSaving(true);
    setNotice(''); setProblem('');
    try {
      const payload = creating
        ? {
            name: trimmed,
            color,
            repo_rules: parseRules(repoRulesText),
            folder_rules: parseRules(folderRulesText),
            agents: copyEnabled ? undefined : defaultAgentsMap(isolation),
            copy: copyEnabled ? copyOpts : undefined,
          }
        : {
            id: editing?.id,
            name: trimmed,
            color,
            repo_rules: parseRules(repoRulesText),
            folder_rules: parseRules(folderRulesText),
            agents: editing?.agents,
          };
      const saved = await saveUnifiedProfile(source, payload);
      setNotice(`Saved profile "${saved.profile.name}".`);
      closeForm();
      announceChange(source, ['profiles', 'settings', 'chats']);
      await load();
    } catch (err) {
      setProblem(err instanceof Error ? err.message : 'Could not save profile.');
    } finally {
      setSaving(false);
    }
  };

  const handleActivate = async (profile: UnifiedProfile) => {
    setBusyKey(`activate:${profile.id}`);
    setNotice(''); setProblem('');
    try {
      const next = await activateUnifiedProfile(source, profile.id);
      setActiveId(next);
      announceChange(source, ['profiles', 'settings', 'chats']);
      setNotice(`Active profile switched to ${profile.name}.`);
    } catch (err) {
      setProblem(err instanceof Error ? err.message : 'Could not switch profile.');
    } finally {
      setBusyKey('');
    }
  };

  const handleToggleAgent = async (profile: UnifiedProfile, agentId: string, enabled: boolean) => {
    setBusyKey(`agent:${profile.id}:${agentId}`);
    setNotice(''); setProblem('');
    try {
      await setUnifiedProfileAgentEnabled(source, profile.id, agentId, enabled);
      announceChange(source, ['profiles', 'settings']);
      await load();
    } catch (err) {
      setProblem(err instanceof Error ? err.message : 'Could not update agent state.');
    } finally {
      setBusyKey('');
    }
  };

  const handleUnlinkConfirmed = async () => {
    if (!confirmUnlink) return;
    const { profileId, agentId, label } = confirmUnlink;
    setConfirmUnlink(null);
    setBusyKey(`unlink:${profileId}:${agentId}`);
    setNotice(''); setProblem('');
    try {
      await unlinkUnifiedProfileAgent(source, profileId, agentId);
      announceChange(source, ['profiles', 'settings']);
      setNotice(`Unlinked ${label} for this profile.`);
      await load();
    } catch (err) {
      setProblem(err instanceof Error ? err.message : 'Could not unlink agent.');
    } finally {
      setBusyKey('');
    }
  };

  const handleDeleteConfirmed = async () => {
    if (!confirmDelete) return;
    const target = confirmDelete;
    const wipeHomes = deleteIsolatedHomes;
    setConfirmDelete(null);
    setDeleteIsolatedHomes(false);
    setBusyKey(`delete:${target.id}`);
    setNotice(''); setProblem('');
    try {
      await deleteUnifiedProfile(source, target.id, wipeHomes);
      announceChange(source, ['profiles', 'settings', 'chats']);
      setNotice(`Deleted profile "${target.name}".`);
      await load();
    } catch (err) {
      setProblem(err instanceof Error ? err.message : 'Could not delete profile.');
    } finally {
      setBusyKey('');
    }
  };

  return (
    <div className="profiles-settings">
      <div className="set-group-head">
        <div>
          <p className="set-desc" style={{ marginTop: 0 }}>
            Profiles isolate agent credentials, Git forges, issue trackers, MCP servers, bots, and Browser sessions per workspace or client.
          </p>
        </div>
        {!creating && !editing && (
          <button type="button" className="btn primary" onClick={openCreate}>New profile</button>
        )}
      </div>

      {problem && <p className="error" role="alert">{problem}</p>}
      <Toast of={toast} />

      <LoadingState loading={loading && !profiles} error={error} what="profiles" onRetry={() => void load()} skeleton={<SkRows n={3} />} />

      {(creating || editing) && (
        <form className="set-group profile-editor" onSubmit={(e) => void submitForm(e)}>
          <h3>{creating ? 'Create profile' : `Edit ${editing?.name}`}</h3>
          <div className="set-row">
            <label className="grow">
              <div className="small faint">Profile name</div>
              <input
                className="set-input"
                type="text"
                maxLength={40}
                value={name}
                placeholder="Work, Client Acme..."
                onChange={(e) => setName(e.target.value)}
              />
            </label>
          </div>
          <div className="set-row">
            <div className="grow">
              <div>Accent color</div>
              <div className="profile-swatches" role="radiogroup" aria-label="Profile accent color">
                {PROFILE_COLORS.map((hex) => (
                  <button
                    key={hex}
                    type="button"
                    role="radio"
                    aria-checked={color === hex}
                    aria-label={`Color ${hex}`}
                    className={`profile-swatch${color === hex ? ' selected' : ''}`}
                    style={{ background: hex }}
                    onClick={() => setColor(hex)}
                  />
                ))}
              </div>
            </div>
          </div>

          {creating && (
            <>
              <Row title="Copy settings from an existing profile" desc="Selectively carry over accounts, integrations, MCP servers, or bots.">
                <Switch on={copyEnabled} label="Copy settings from an existing profile" onChange={setCopyEnabled} />
              </Row>
              {copyEnabled ? (
                <div className="profile-copy-panel">
                  <label className="profile-copy-from">
                    <span className="small faint">Copy from</span>
                    <Select
                      className="set-input"
                      aria-label="Copy from"
                      value={copyOpts.source_profile_id}
                      onValueChange={(value) => setCopyOpts({ ...copyOpts, source_profile_id: value })}
                    >
                      {(profiles || []).map((p) => (
                        <SelectOption key={p.id} value={p.id}>{p.name}</SelectOption>
                      ))}
                    </Select>
                  </label>
                  <div className="profile-copy-grid">
                    {([
                      ['agents', 'AI accounts & defaults'],
                      ['git_forges', 'GitLab & Bitbucket forges'],
                      ['issue_trackers', 'Jira & Linear keys'],
                      ['mcp_servers', 'MCP servers'],
                      ['bots_and_chat', 'Slack & Discord bots'],
                    ] as const).map(([key, label]) => (
                      <label key={key} className="check-item">
                        <input
                          type="checkbox"
                          className="control-check"
                          checked={copyOpts[key]}
                          onChange={(e) => setCopyOpts({ ...copyOpts, [key]: e.target.checked })}
                        />
                        <span>{label}</span>
                      </label>
                    ))}
                  </div>
                </div>
              ) : (
                <Row title="Credential isolation" desc="Isolated separates logins into its own folder; Shared uses the host login directories.">
                  <Select
                    className="set-input"
                    aria-label="Credential isolation"
                    value={isolation}
                    onValueChange={(value) => setIsolation(value === 'isolated' ? 'isolated' : 'shared')}
                  >
                    <SelectOption value="isolated">Isolated accounts</SelectOption>
                    <SelectOption value="shared">Shared host accounts</SelectOption>
                  </Select>
                </Row>
              )}
            </>
          )}

          <div className="set-row" style={{ alignItems: 'flex-start' }}>
            <label className="grow">
              <div>Repository rules</div>
              <div className="set-desc">Git remote globs, one per line (for example github.com/acme/*).</div>
              <textarea
                className="set-input"
                rows={2}
                value={repoRulesText}
                placeholder="github.com/acme/*"
                onChange={(e) => setRepoRulesText(e.target.value)}
              />
            </label>
          </div>

          <div className="set-row" style={{ alignItems: 'flex-start' }}>
            <label className="grow">
              <div>Folder rules</div>
              <div className="set-desc">Workspace paths or globs, one per line.</div>
              <textarea
                className="set-input"
                rows={2}
                value={folderRulesText}
                placeholder="~/work/*"
                onChange={(e) => setFolderRulesText(e.target.value)}
              />
            </label>
          </div>

          <div className="row-actions" style={{ padding: '12px 16px' }}>
            <button type="submit" className="btn primary" disabled={saving}>
              {saving ? 'Saving...' : creating ? 'Create profile' : 'Save changes'}
            </button>
            <button type="button" className="btn outline" disabled={saving} onClick={closeForm}>Cancel</button>
          </div>
        </form>
      )}

      {profiles?.map((profile) => {
        const isActive = profile.id === activeId;
        const ruleSummary = [
          profile.repo_rules.length ? `${profile.repo_rules.length} repo ${profile.repo_rules.length === 1 ? 'rule' : 'rules'}` : '',
          profile.folder_rules.length ? `${profile.folder_rules.length} folder ${profile.folder_rules.length === 1 ? 'rule' : 'rules'}` : '',
        ].filter(Boolean).join(' · ') || 'Manual selection only';
        return (
          <section key={profile.id} className="set-group profile-card" aria-label={`Profile ${profile.name}`}>
            <div className="set-card">
              <div className="set-row">
                <span className="profile-dot lg" style={{ background: profile.color }} aria-hidden="true" />
                <div className="grow">
                  <div className="profile-title-row">
                    <strong>{profile.name}</strong>
                    {isActive && <span className="status ok">Active</span>}
                    {profile.is_default && <span className="faint small">Default</span>}
                  </div>
                  <div className="set-desc">{ruleSummary}</div>
                </div>
                <div className="profile-card-actions">
                  {!isActive && (
                    <button
                      type="button"
                      className="btn outline"
                      disabled={busyKey !== ''}
                      onClick={() => void handleActivate(profile)}
                    >
                      {busyKey === `activate:${profile.id}` ? 'Activating...' : 'Activate'}
                    </button>
                  )}
                  <button type="button" className="icon-btn" aria-label={`Edit ${profile.name}`} title="Edit" onClick={() => openEdit(profile)}><Icon name="pencil" size={15} /></button>
                  {!profile.is_default && (
                    <button
                      type="button"
                      className="icon-btn danger"
                      aria-label={`Delete ${profile.name}`}
                      title="Delete"
                      disabled={busyKey !== ''}
                      onClick={() => { setDeleteIsolatedHomes(false); setConfirmDelete(profile); }}
                    >
                      <Icon name="trash" size={15} />
                    </button>
                  )}
                </div>
              </div>

              {PROFILE_AGENTS.map(({ id: agentId, label }) => {
                const cfg = profile.agents?.[agentId] || { enabled: true, account_mode: { mode: 'shared' as const } };
                const signIn = profile.agent_statuses?.[agentId]?.sign_in;
                return (
                  <div key={agentId} className="set-row profile-agent-row">
                    <div className="grow">
                      <div>{label}</div>
                      <div className="set-desc">
                        {modeLabel(cfg.account_mode)}{signIn ? ` · ${signIn.replace(/_/g, ' ')}` : ''}
                      </div>
                    </div>
                    <div className="profile-card-actions">
                      {cfg.account_mode?.mode === 'isolated' && (
                        <button
                          type="button"
                          className="btn outline sm"
                          disabled={busyKey !== ''}
                          onClick={() => setConfirmUnlink({ profileId: profile.id, agentId, label })}
                        >
                          Unlink
                        </button>
                      )}
                      <Switch
                        on={cfg.enabled}
                        label={`Enable ${label} in ${profile.name}`}
                        disabled={busyKey !== ''}
                        onChange={(next) => void handleToggleAgent(profile, agentId, next)}
                      />
                    </div>
                  </div>
                );
              })}
            </div>
          </section>
        );
      })}

      {confirmDelete && (
        <Confirm
          title={`Delete ${confirmDelete.name}?`}
          body="Existing chats remain intact and fall back to Personal."
          action="Delete profile"
          onCancel={() => { setConfirmDelete(null); setDeleteIsolatedHomes(false); }}
          onConfirm={() => void handleDeleteConfirmed()}
        >
          <label className="menu-item check-item confirm-check">
            <input
              type="checkbox"
              className="control-check"
              checked={deleteIsolatedHomes}
              onChange={(e) => setDeleteIsolatedHomes(e.target.checked)}
            />
            <span className="grow">Also delete isolated agent credential folders for this profile</span>
          </label>
        </Confirm>
      )}

      {confirmUnlink && (
        <Confirm
          title={`Unlink ${confirmUnlink.label}?`}
          body={`Clear the isolated ${confirmUnlink.label} credentials stored under this profile. Other profiles and host logins stay untouched.`}
          action="Unlink agent"
          onCancel={() => setConfirmUnlink(null)}
          onConfirm={() => void handleUnlinkConfirmed()}
        />
      )}
    </div>
  );
}
