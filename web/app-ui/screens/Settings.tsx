// Settings: a modal over the app on desktop and web, a pushed screen on phone. Each row is a
// title, one line of description and one control. Risky actions sit at the end, never first.
import { StayConnected } from '../ui/StayConnected';
import { ConnectionSignIn } from './ConnectionSignIn';
import { AgentToolsRow, type AgentToolProvider } from './AgentToolsRow';
import { onRovingKey } from '../ui/roving';
import { useFocusTrap } from '../ui/focus-trap';
import { Select, SelectOption } from '../ui/Select';
import { Fragment, type ReactNode, type Ref, createContext, useCallback, useContext, useEffect, useRef, useState } from 'react';
import type { DesktopApi, RemoteToggleState, Source } from '../data/source';
import { PHONE_CHATS, phoneChatsText, REMOTE_ON_LOCK, REMOTE_SWITCH } from '../ui/remote-toggle';
import { ProjectTrustList } from '../ui/ProjectTrust';
import { openSetup } from '../ui/Onboarding';
import { settingsSlug } from '../ui/deep-link';
import { Icon } from '../ui/Icon';
import { PasswordInput } from '../ui/PasswordInput';
import { LoadingState, SkInline, SkRows, SkSettings } from '../ui/Skeleton';
import { BrandIcon } from '../ui/BrandIcon';
import { usePref } from '../ui/prefs';
import { AppLockSettings } from './AppLockSettings';
import {
  OFFLINE_CAP_OPTIONS_MB,
  clearAllOfflineHistory,
  getOfflineCapMb,
  isOfflineHistoryEnabled,
  offlineChatStore,
  onOfflineHistoryChange,
  setOfflineCapMb,
  setOfflineHistoryEnabled,
  type OfflineStorageBreakdown,
} from '../data/offline-history';
import { deviceNotificationsOn, disableDeviceNotifications, getNotificationPermission, requestNotificationPermission, triggerServerPushTest } from '../../lib/notifications';
import { ago, bytes, reason } from '../ui/format';
import { notifyDesktopAccountChanged, onDesktopAccountChanged } from '../ui/account-status';
import { AskButton, Confirm, useUndo } from '../ui/Confirm';
import { TidySettings } from './TidySettings';
import { TurnFilesSetting } from './TurnFilesSetting';
import { CopyButton } from '../ui/Copy';
import { InstallButton } from '../ui/AgentInstall';
import { checkRank, checkStatus, codeSegments, limitsRow, limitsStatus, placeLines, stepAction, stepState, type LimitsOverviewRow, type LimitsSource, type SetupStep } from '../ui/setup-steps';
import { autoUpdateCopy, describeUpdate, type UpdateStatus } from '../ui/update-status';
import { describeShellUpdate, runShellUpdate } from '../ui/shell-update';
import { useShellUpdate } from '../ui/UpdateNotice';
import { ChatCopiesRows, GoBackConfirm, useChatCopies } from '../ui/ChatCopies';
import { findCopy } from '../ui/chat-copies';
import { remoteTiming } from '../data/remote-timing';
import { GenericCliSettings } from './GenericCliSettings';
import { Appearance } from './AppearanceSettings';
import { KeyboardSettings } from './KeyboardSettings';
import { PluginsPanel } from './PluginsSettings';
import { WorkersSettings } from './WorkersSettings';
import { MachinesSettings } from './MachinesSettings';
import { SignInSync } from './SignInSync';
import { ReportProblem } from './ReportProblem';
import { AccountDevices } from './AccountDevices';
import { LostDevice, WaitingHere } from './LostDevice';
import { Clock, Count, JakeSettings } from './JakeSettings';
import { SlackSettings } from './SlackSettings';
import { DiscordSettings } from './DiscordSettings';
import { ProfilesSettings } from './ProfilesSettings';
import { McpServersSettings } from './McpServersSettings';
import { ComputerUseSettings } from './ComputerUseSettings';
import { ClaudeTokenSettings } from './ClaudeTokenSettings';
import { useDataChanged, type ChangeFeed } from '../data/changes';
import { useKept } from '../data/kept';
import { deleteAccount, exportAccountData } from '../data/account-privacy';
import { saveToDevice } from '../ui/save';

import { explainServiceError } from '../ui/service-error';
import { EmptyState, ListRow } from '../ui/Primitives';
import { Field, IntegrationActions, IntegrationCard, IntegrationStatus, TOKEN_STORAGE } from '../ui/Integration';
import { isValidJiraProjectKey, isValidJiraSiteUrl, type JiraConfigPublic, type JiraIssue, type JiraProjectTransitions, type JiraTestResult, type JiraTransition } from '../ui/jira';
import { SpotifySettings } from './SpotifySettings';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';
/** Where account requests go when the app cannot do them (matches the privacy notice). */
const PRIVACY_EMAIL = 'privacy@noyce.dev';
/** Every settings page, in the groups the nav shows. A page belongs to exactly one group. */
const GROUPS = [
  { name: 'General', sections: ['General', 'Jake', 'Profiles', 'Appearance', 'Keyboard', 'Notifications'] },
  { name: 'Agents', sections: ['Agents', 'Machines', 'Agent habits', 'Quick actions', 'MCP servers', 'Computer use', 'Plugins'] },
  { name: 'Integrations', sections: ['GitHub', 'GitLab', 'Bitbucket', 'Jira', 'Linear', 'Slack', 'Discord', 'Spotify'] },
  { name: 'Phone and account', sections: ['Devices and phone', 'Account', 'Security'] },
  { name: 'Advanced', sections: ['Advanced', 'Diagnostics'] },
  { name: 'Help', sections: ['Report a problem', 'About'] },
] as const;
export type SettingsSection = (typeof GROUPS)[number]['sections'][number];
type Section = SettingsSection;
const SECTIONS: readonly Section[] = GROUPS.flatMap((g) => g.sections);
/** The settings page a link names (`#/settings/mcp-servers`), when there is one. */
export const sectionOf = (slug?: string) => SECTIONS.find((s) => settingsSlug(s) === slug);
/** What the website and phone can change; the rest is set on the desktop itself. */
const ACCOUNT_SECTIONS: Section[] = ['Account', 'Jake', 'Profiles', 'Devices and phone', 'Appearance', 'Keyboard', 'Notifications', 'Quick actions', 'Computer use', 'Security', 'GitHub', 'GitLab', 'Bitbucket', 'Jira', 'Linear', 'Slack', 'Discord', 'About'];
/** Integrations the phone shows read-only (whether connected, and Agent tools); they are connected on the desktop. */
const PHONE_INTEGRATIONS: Partial<Record<Section, AgentToolProvider>> = { GitHub: 'github', GitLab: 'gitlab', Bitbucket: 'bitbucket', Jira: 'jira', Linear: 'linear', Slack: 'slack' };
/** Words each page answers to in the settings search, besides its own and its group's name. */
const SECTION_TERMS: Record<Section, string> = {
  General: 'phone model models limit runs out fallback order switch agent warn hibernate hibernation idle sessions open at login startup noyce command handoff summary brief size long chats switching agents ai summary tokens tidy chat list archive finished chats remove merged worktrees delete old worktrees review disk space changes per turn keep files git edit from here go back undo',
  Jake: 'assistant tickets linear github jira ci watch start automatically trust without asking merge deploy claude code token cap alert phone',
  Profiles: 'profile workspace identity color rules repo folder isolate shared copy wizard unlink credentials browser partition',
  Appearance: 'theme mode light dark system high contrast font text size preset background foreground hex accent color colour sidebar scratch temp archived projects plugin themes status bar media music playing',
  Keyboard: 'shortcuts shortcut keys keybindings hotkeys bindings ctrl cmd command search quick open find reset',
  Notifications: 'phone mobile desktop alerts error stopped budget reset approvals needs you finished limit push this device send a test only chats started in noyce jake quiet hours stay connected background battery status bar live update',
  Agents: 'setup install sign in hook exact limits noyce tools web search browser pane control devices android ios simulator phone tap swipe click type scroll claude token long-lived setup-token login expired signed out keep signed in bots schedules unattended wsl project trust trusted folders terminal agents cli profiles workers thresholds stop suggested messages suggestion next message tab grey',
  Machines: 'ssh remote server host computer machine runs on vm devbox test rename port forward tunnel tmux worktrees sign-in sync credentials login token copy',
  'Agent habits': 'instructions check limits project overrides',
  'Quick actions': 'saved prompts slash commands review',
  'MCP servers': 'mcp tools servers',
  'Computer use': 'desktop screen mouse keyboard apps windows control click type permission allow routines pointer lock stop',
  Plugins: 'add plugin extensions install update remove',
  GitHub: 'gh cli issues pull requests tasks sign in auth login forge agent tools writes ask first allow',
  Linear: 'tickets issues api key tasks LINEAR_API_KEY agent tools writes ask first allow',
  GitLab: 'merge requests personal access token host forge agent tools writes ask first allow',
  Bitbucket: 'pull requests workspace api token atlassian forge agent tools writes ask first allow',
  Jira: 'issues site api token transitions atlassian agent tools writes ask first allow',
  Slack: 'bot channels messages workspace events agent tools writes ask first allow',
  Discord: 'bot gateway server guild threads slash commands approval buttons token computer agent tools writes ask first allow',
  Spotify: 'spotify music playback connect client id pkce oauth devices playlists queue',
  'Devices and phone': 'remote phone pair paired devices use this desktop from your phone',
  Account: 'sign in sign out github email publish usage back up history keep awake export delete data',
  Security: 'app lock passcode lock this device',
  Advanced: 'plans model prices price subscription export usage csv re-read agent logs chat attachments data',
  Diagnostics: 'doctor checks problems handoff evals',
  'Report a problem': 'bug feedback logs support',
  About: 'release notes docs documentation licence license source code github version updates update automatically check for updates timing latency remote copy copies of chats backup go back restore older version disk space',
};
/** The pages that match a search, in nav order; an empty query matches every page. */
function matchSections(query: string, sections: readonly Section[]): Set<Section> {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return new Set(sections.filter((s) => {
    const group = GROUPS.find((g) => (g.sections as readonly Section[]).includes(s))?.name || '';
    const text = `${s} ${group} ${SECTION_TERMS[s]}`.toLowerCase();
    return words.every((w) => text.includes(w));
  }));
}
const phone = () => typeof window !== 'undefined' && window.matchMedia('(max-width: 760px)').matches;

export function Row({ title, desc, children }: { title: string; desc?: ReactNode; children?: ReactNode }) {
  return (
    <div className="set-row">
      <div className="grow"><div>{title}</div>{desc && <div className="set-desc">{desc}</div>}</div>
      {children}
    </div>
  );
}

export function Switch({ on, label, onChange, disabled }: { on: boolean; label: string; /** While what it answers is on its way, the switch shows what was pressed, whatever is read meanwhile. */ onChange: (on: boolean) => unknown; disabled?: boolean }) {
  const [held, setHeld] = useState<{ on: boolean } | null>(null);
  const shown = held?.on ?? on;
  const press = () => {
    const saves = onChange(!shown);
    if (!(saves instanceof Promise)) return;
    const mine = { on: !shown };
    setHeld(mine);
    const over = () => setHeld((now) => (now === mine ? null : now));
    saves.then(over, over);
  };
  return <button type="button" role="switch" aria-checked={shown} aria-label={label} className="switch" disabled={disabled} onClick={press}><span /></button>;
}

export function Segmented<T extends string>({ value, options, label, onChange, disabled }: { value: T; options: readonly (readonly [T, string, string?])[]; label: string; onChange: (v: T) => void; disabled?: boolean }) {
  return (
    <div role="radiogroup" aria-label={label} className={`segmented${options.reduce((n, [, text]) => n + text.length, 0) > 28 ? ' segmented-long' : options.length <= 3 && options.every(([, text, icon]) => icon || text.length <= 8) ? ' segmented-short' : ''}`} onKeyDown={(e) => onRovingKey(e, (i) => onChange(options[i][0]))}>
      {options.map(([v, text, icon]) => <button key={v} type="button" className="segment-btn" role="radio" aria-label={icon && text} title={icon && text} aria-checked={value === v} tabIndex={value === v || !options.some(([o]) => o === value) ? 0 : -1} disabled={disabled} onClick={() => onChange(v)}>{icon ? <Icon name={icon} /> : text}</button>)}
    </div>
  );
}

const HIBERNATE_STEPS: [string, string][] = [['15', '15 min'], ['30', '30 min'], ['60', '60 min'], ['120', '2 hr']];
/** The presets, plus the saved value when it came from elsewhere (an older build or the API). */
function hibernationOptions(minutes: number): [string, string][] {
  if (HIBERNATE_STEPS.some(([v]) => v === String(minutes))) return HIBERNATE_STEPS;
  const label = minutes % 60 === 0 ? `${minutes / 60} hr` : `${minutes} min`;
  return ([...HIBERNATE_STEPS, [String(minutes), label]] as [string, string][]).sort((a, b) => Number(a[0]) - Number(b[0]));
}

export function Group({ title, headingRef, note, children }: { title?: string; /** Set when focus can be sent to the heading. */ headingRef?: Ref<HTMLHeadingElement>; /** Words under the card. */ note?: ReactNode; children: ReactNode }) {
  return (
    <section className="set-group">
      {title && <h2 ref={headingRef} tabIndex={headingRef ? -1 : undefined}>{title}</h2>}
      <div className="set-card">{children}</div>
      {note && <p className="set-desc">{note}</p>}
    </section>
  );
}

const SearchQueryContext = createContext('');
type LinearSetup = { profile_id: string; linear: { key_saved: boolean; env_key: boolean } };

/** Collapsed Advanced area at the bottom of a Settings page for diagnostic or rarely changed rows. */
export function AdvancedArea({ children, label = 'Advanced', open = false }: { children: ReactNode; label?: string; open?: boolean }) {
  const query = useContext(SearchQueryContext);
  const ref = useRef<HTMLDetailsElement>(null);
  // Opens once something inside it is in use (a saved token), and stays as the person left it.
  useEffect(() => { if (open && ref.current) ref.current.open = true; }, [open]);
  useEffect(() => {
    const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
    if (!words.length || !ref.current) return;
    const text = (ref.current.textContent || '').toLowerCase();
    if (words.every((w) => text.includes(w))) ref.current.open = true;
  }, [query]);
  return (
    <details ref={ref} className="set-advanced">
      <summary className="set-advanced-toggle"><Icon name="chevronRight" size={14} /><span>{label}</span></summary>
      <div className="set-advanced-body">{children}</div>
    </details>
  );
}

/** Step-by-step setup guides on noyce.dev for the integration sections. */
const INTEGRATION_GUIDES: Record<string, string> = { Slack: 'slack-integration', Discord: 'discord-integration', Jira: 'jira-integration', GitLab: 'gitlab-integration', Bitbucket: 'bitbucket-integration', 'MCP servers': 'mcp-servers' };

/** Where each integration settles, read from the same settings the pages use; a failed read shows nothing. */
function useIntegrationStatus(api: DesktopApi | null, section: Section | null, source?: Source) {
  const [status, setStatus] = useState<Partial<Record<Section, string>>>({});
  // Which sections should show their token form open: a token is saved, or sign-in is unavailable.
  const [pasted, setPasted] = useState<Partial<Record<Section, boolean>>>({});
  // Sections changed by hand while a read was out: that read is older, so it leaves them alone.
  const touched = useRef(new Set<Section>());
  useEffect(() => {
    if (!api) return;
    let live = true;
    touched.current.clear();
    const read = async <T,>(path: string, connected: (v: T) => boolean) => {
      try { return connected(await api.get<T>(path)) ? 'Connected' : 'Not connected'; } catch { return undefined; }
    };
    // Read again when the page changes, so a connection made on one page shows once you move on.
    // The saved settings answer at once; the sign-in service can be slow, so its answer comes on top.
    const keep = (read: Partial<Record<Section, string | undefined>>) => {
      for (const changed of touched.current) delete read[changed];
      return read;
    };
    const local = Promise.all([
      read<{ configured?: boolean }>('settings/gitlab', (v) => Boolean(v?.configured)),
      read<{ configured?: boolean }>('settings/bitbucket', (v) => Boolean(v?.configured)),
      read<JiraConfigPublic>('jira/config', (v) => Boolean(v?.site_url && v?.has_token)),
      read<{ has_secret?: boolean }>('settings/slack', (v) => Boolean(v?.has_secret)),
      read<{ connected?: boolean }>('spotify/config', (v) => Boolean(v?.connected)),
      // Without asking the GitHub CLI, which takes seconds and holds up the rest.
      read<LinearSetup>('bots/setup?slack=true', (v) => Boolean(v.linear?.key_saved || v.linear?.env_key)),
    ]);
    const signIns = api.get<{ items: { provider: string; connection: { status: string } | null; sign_in_available: boolean | null }[] }>('connections').catch(() => null);
    void local.then(([gitlab, bitbucket, jira, slack, spotify, linear]) => {
      if (!live) return;
      setStatus((prev) => {
        // Sign-in can still make a section Connected, so this first answer only fills blanks or upgrades.
        const first = keep({ GitLab: gitlab, Bitbucket: bitbucket, Jira: jira, Linear: linear });
        for (const [key, value] of Object.entries(first) as [Section, string | undefined][]) if (prev[key] && value !== 'Connected') delete first[key];
        return { ...prev, ...first, ...keep({ Slack: slack, Spotify: spotify }) };
      });
    });
    void Promise.all([local, signIns]).then(([[gitlab, bitbucket, jira, , , linear], connections]) => {
      if (!live) return;
      // The token form opens on its own when a token is saved, or when signing in cannot be used
      // right now (the desktop or the sign-in service did not answer, or it is not set up).
      const noSignIn = (provider: string) => !connections || connections.items.find((i) => i.provider === provider)?.sign_in_available !== true;
      const pastedNow: Partial<Record<Section, boolean>> = { GitLab: gitlab === 'Connected' || noSignIn('gitlab'), Bitbucket: bitbucket === 'Connected' || noSignIn('bitbucket'), Jira: jira === 'Connected' || noSignIn('jira'), Linear: linear === 'Connected' || noSignIn('linear') };
      const signedIn = (provider: string) => connections?.items.some((i) => i.provider === provider && i.connection?.status === 'ok') ?? false;
      const either = (pastedState: string | undefined, provider: string) => (signedIn(provider) ? 'Connected' : pastedState);
      setPasted(pastedNow);
      setStatus((prev) => ({ ...prev, GitHub: signedIn('github') ? 'Connected' : prev.GitHub, ...keep({ GitLab: either(gitlab, 'gitlab'), Bitbucket: either(bitbucket, 'bitbucket'), Jira: either(jira, 'jira'), Linear: either(linear, 'linear') }) }));
    });
    return () => { live = false; };
  }, [api, section]);
  useEffect(() => {
    if (!source) return;
    let live = true;
    // Discord answers over the source's command channel, so the phone sees it too.
    source.command({ type: 'discord_settings' }, 'discord_settings')
      .then((r) => { if (live) setStatus((prev) => ({ ...prev, Discord: (r as { token_saved?: boolean }).token_saved ? 'Connected' : 'Not connected' })); })
      .catch(() => undefined);
    // The phone has no desktop settings API: the desktop says which integrations are connected.
    if (source.kind === 'account') {
      source.command({ type: 'integrations' }, 'integrations')
        .then((r) => {
          const connected = (r as { connected?: Record<string, boolean> }).connected;
          if (!live || !connected) return;
          const next: Partial<Record<Section, string>> = {};
          for (const [s, id] of Object.entries(PHONE_INTEGRATIONS) as [Section, string][]) if (id in connected) next[s] = connected[id] ? 'Connected' : 'Not connected';
          setStatus((prev) => ({ ...prev, ...next }));
        })
        .catch(() => undefined);
    }
    return () => { live = false; };
  }, [source, section]);
  const setLinearConnected = (connected: boolean) => {
    touched.current.add('Linear');
    setStatus((prev) => ({ ...prev, Linear: connected ? 'Connected' : 'Not connected' }));
  };
  return { status, pasted, setLinearConnected };
}

/** Loads a desktop setting and offers a save that reloads it; errors show inline. */
export function useSetting<T>(api: DesktopApi | null, path: string) {
  const [value, setValue] = useKept<T | null>(api, `setting ${path}`, null);
  const [error, setError] = useState('');
  const [loadReason, setLoadReason] = useState('');
  const [saved, setSaved] = useState(false);
  const savedTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(savedTimer.current), []);
  // Only the newest read may land: an older answer arriving late would show a value from before the save.
  const latest = useRef(0);
  const fetchValue = useCallback(async () => {
    if (!api) return;
    const ticket = ++latest.current;
    const next = await api.get<T>(path);
    if (ticket === latest.current) setValue(next);
  }, [api, path, setValue]);
  const load = useCallback(async () => {
    if (!api) return;
    setError(''); setLoadReason('');
    await fetchValue().catch((e: unknown) => {
      const why = e instanceof Error && e.message ? e.message : 'the desktop did not answer';
      setLoadReason(why);
      setError(`Could not load this setting: ${why}.`);
    });
  }, [api, fetchValue]);
  useEffect(() => { void load(); }, [load]);
  const save = async (fn: () => Promise<unknown>) => {
    setError('');
    try {
      await fn();
      await load();
      setSaved(true);
      window.clearTimeout(savedTimer.current);
      savedTimer.current = window.setTimeout(() => setSaved(false), 2000);
    } catch (e) {
      setSaved(false);
      setError(e instanceof Error ? e.message : 'Could not save.');
      // A failed action can still have changed part of the setting: show what the desktop holds now.
      fetchValue().catch(() => undefined);
    }
  };
  // These settings are saved as a whole: each change builds on the one before it, also when that
  // one is still being saved. A read from before it no longer counts.
  const newest = useRef(value);
  newest.current = value;
  const change = (patch: Partial<T>) => {
    latest.current++;
    const next = { ...newest.current, ...patch } as T;
    newest.current = next;
    setValue(next);
    return save(() => api!.post(path, next));
  };
  return { value, setValue, error, loadReason, saved, save, change, reload: load };
}

export function Settings({ source, onClose, initial, onLaunched, onOpenJira, onOpenInsights, onOpenJake, onSwitchComputer }: { source: Source; onClose: () => void; initial?: Section; onLaunched?: (id: string) => void; onOpenJira?: () => void; onOpenInsights?: () => void; onOpenJake?: () => void; onSwitchComputer?: (id: string) => void }) {
  const sections = source.kind === 'account' ? ACCOUNT_SECTIONS : SECTIONS.filter((s) => s !== 'Security');
  const first = initial && sections.includes(initial) ? initial : sections[0];
  // On a phone the list is its own screen; a section opens from it with Back.
  const [section, setSection] = useState<Section | null>(() => (initial || !phone() ? first : null));
  const [query, setQuery] = useState('');
  const dialog = useRef<HTMLDivElement>(null);
  const api = source.desktop;
  const shown = matchSections(query, sections);
  // Opened from a link or another page, the list shows where it is.
  useEffect(() => { dialog.current?.querySelector('.set-nav .nav-row[aria-current]')?.scrollIntoView({ block: 'nearest' }); }, [section]);
  const firstShown = sections.find((s) => shown.has(s));
  // On the phone the sign-in cannot come back to this computer's local address.
  const remote = source.kind === 'account';
  const { status: integrations, pasted, setLinearConnected } = useIntegrationStatus(source.kind === 'account' ? null : api, section, source);

  useEffect(() => {
    if (typeof window === 'undefined' || !window.matchMedia) return;
    const mq = window.matchMedia('(max-width: 760px)');
    const onChange = () => { if (!mq.matches) setSection((curr) => curr ?? first); };
    mq.addEventListener?.('change', onChange);
    return () => mq.removeEventListener?.('change', onChange);
  }, [first]);

  useFocusTrap(dialog);
  // A ref, so a new onClose from the parent does not move focus back to the dialog.
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    dialog.current?.focus();
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') close.current(); };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      before?.focus();
    };
  }, []);

  return (
    <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className={`modal settings${section ? ' has-section' : ''}`} role="dialog" aria-modal="true" aria-labelledby={section ? 'settings-title' : 'settings-nav-title'} ref={dialog} tabIndex={-1}>
        <div className="set-side">
        <button type="button" className="set-exit" onClick={onClose}><Icon name="back" size={16} />Back</button>
        <nav className="set-nav" aria-label="Settings sections">
          <div className="set-nav-label">Settings</div>
          <div className="set-nav-head"><h1 id="settings-nav-title">Settings</h1><button type="button" className="icon-btn" aria-label="Close settings" onClick={onClose}><Icon name="close" size={18} /></button></div>
          <div className="set-search">
            <Icon name="search" size={14} />
            <input
              type="search" aria-label="Search settings" placeholder="Search" value={query} autoComplete="off" spellCheck={false}
              aria-describedby={shown.size === 0 ? 'settings-no-match' : undefined}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && firstShown) { e.preventDefault(); setSection(firstShown); }
                // Escape clears the search first; a second Escape closes Settings.
                if (e.key === 'Escape' && query) { e.preventDefault(); e.stopPropagation(); e.nativeEvent.stopImmediatePropagation(); setQuery(''); }
              }}
            />
          </div>
          {shown.size === 0 && <div id="settings-no-match" role="status"><EmptyState size="inline" title={`No settings match "${query.trim()}".`} reason="Try a shorter word, like token or theme." /></div>}
          {onOpenInsights && !query.trim() && (
            <div className="set-nav-group set-mobile-insights" role="group" aria-label="Usage and spend">
              <h2>Usage</h2>
              <button type="button" className="nav-row" onClick={() => { onClose(); onOpenInsights(); }}>
                <span className="grow ellipsis">Insights &amp; spend</span>
                <Icon name="chevronRight" size={14} />
              </button>
            </div>
          )}
          {GROUPS.map((g) => {
            const list = (g.sections as readonly Section[]).filter((s) => sections.includes(s) && shown.has(s));
            if (list.length === 0) return null;
            return (
              <div key={g.name} className="set-nav-group" role="group" aria-labelledby={`set-group-${g.name.replace(/\W+/g, '-')}`}>
                <h2 id={`set-group-${g.name.replace(/\W+/g, '-')}`}>{g.name}</h2>
                {list.map((s) => {
                  const status = integrations[s];
                  const statusId = status ? `set-status-${s.replace(/\W+/g, '-')}` : undefined;
                  return (
                    <button key={s} type="button" className="nav-row" aria-describedby={statusId} aria-current={s === section ? 'page' : undefined} onClick={() => setSection(s)}>
                      {g.name === 'Integrations' && <BrandIcon brand={s} size={16} />}
                      <span className="grow ellipsis">{s}</span>
                      {status && <span className="nav-status" id={statusId} aria-hidden="true" title={status} data-on={status === 'Connected' ? true : undefined}><span className="sr-only">{status}</span></span>}
                      <Icon name="chevronRight" size={14} />
                    </button>
                  );
                })}
              </div>
            );
          })}
          {source.kind === 'account' && <p className="set-desc set-nav-note">Agents and advanced settings are changed in Noyce on your desktop.</p>}
        </nav>
        </div>
        {section && <SearchQueryContext.Provider value={query}><div className="set-body">
          <div className="set-head">
            <button type="button" className="icon-btn set-back" data-back aria-label="Back to settings" onClick={() => setSection(null)}><Icon name="back" size={18} /></button>
            <h1 id="settings-title">{section}</h1>
            {INTEGRATION_GUIDES[section] && (
              // Opens in the person's browser (the desktop app routes target=_blank links there).
              <a className="btn outline set-guide" href={`https://noyce.dev/docs/${INTEGRATION_GUIDES[section]}`} target="_blank" rel="noopener noreferrer" aria-label={`${section} setup guide, opens in your browser`}>
                <Icon name="external" size={14} />Setup guide
              </a>
            )}
            <button type="button" className="icon-btn set-close" aria-label="Close settings" onClick={onClose}><Icon name="close" size={18} /></button>
          </div>
          {section === 'Account' && source.account && <AccountWeb source={source} onSwitchComputer={onSwitchComputer} />}
          {section === 'Profiles' && <ProfilesSettings source={source} />}
          {section === 'Notifications' && source.kind === 'account' && <><DevicePush /><StayConnected /></>}
          {section === 'Security' && (source.kind === 'account' ? (
            <>
              <AppLockSettings />
              <OfflineHistorySettings />
            </>
          ) : <p className="set-desc">Your desktop is protected by your computer's sign-in. App lock is available in the phone app and website.</p>)}
          {section === 'Devices and phone' && source.kind === 'account' && <AccountDevices source={source} />}
          {section === 'About' && source.kind === 'account' && <RemoteAbout />}
          {section === 'Jake' && <JakeSettings source={source} onMeet={() => onOpenJake?.()} connected={integrations} onOpen={setSection} />}
          {section === 'Quick actions' && <QuickActions source={source} />}
          {section === 'Machines' && <MachinesSettings source={source} />}
          {section === 'Plugins' && <PluginsPanel source={source} />}
          {section === 'Discord' && <><DiscordSettings source={source} /><AgentToolsRow source={source} provider="discord" name="Discord" /></>}
          {section === 'Computer use' && <ComputerUseSettings source={source} />}
          {section === 'Notifications' && <Notifications source={source} />}
          {remote && PHONE_INTEGRATIONS[section] && <>
            <p className="set-desc">{integrations[section] === 'Connected' ? `${section} is connected on your desktop.` : integrations[section] === 'Not connected' ? `${section} is not connected on your desktop.` : `Could not read whether ${section} is connected on your desktop.`} To sign in or change it, open Noyce on your desktop, then Settings, {section}.</p>
            <AgentToolsRow source={source} provider={PHONE_INTEGRATIONS[section]!} name={section} />
          </>}
          {(remote && PHONE_INTEGRATIONS[section]) || ['Security', 'Jake', 'Profiles', 'Quick actions', 'Notifications', 'Plugins', 'Discord', 'Machines', 'Computer use'].includes(section) || (section === 'Account' && source.account) || (section === 'Devices and phone' && source.kind === 'account') || (section === 'About' && source.kind === 'account') ? null : !api && section !== 'Appearance' && section !== 'Keyboard' ? (
            <p className="set-desc">Open Noyce on your desktop, or connect to it, to change this.</p>
          ) : (
            <>
              {section === 'General' && api && <General api={api} />}
              {section === 'Agent habits' && api && <AgentHabits api={api} />}
              {section === 'Agents' && api && <><Agents api={api} />{source.kind === 'local' && onLaunched && <GenericCliSettings api={api} source={source} onLaunched={onLaunched} />}{source.kind === 'local' && <WorkersSettings source={source} />}</>}
              {section === 'Slack' && api && <><SlackSettings api={api} /><AgentToolsRow source={source} provider="slack" name="Slack" /></>}
              {section === 'MCP servers' && api && <McpServersSettings api={api} source={source} />}
              {section === 'Bitbucket' && api && <><ConnectionSignIn api={api} provider="bitbucket" name="Bitbucket" remote={remote} /><AgentToolsRow source={source} provider="bitbucket" name="Bitbucket" /><AdvancedArea label="Use an API token instead" open={remote || pasted.Bitbucket}><BitbucketSettings api={api} /></AdvancedArea></>}
              {section === 'Devices and phone' && api && <Devices api={api} source={source} onOpenAccount={() => setSection('Account')} />}
              {section === 'Account' && api && <Account api={api} />}
              {section === 'Appearance' && <Appearance source={source} />}
              {section === 'Keyboard' && <KeyboardSettings />}
              {section === 'GitHub' && api && <><ConnectionSignIn api={api} provider="github" name="GitHub" remote={remote} /><AgentToolsRow source={source} provider="github" name="GitHub" /></>}
              {section === 'GitHub' && <ConnectionNote name="GitHub CLI" how={<>Without a sign-in here, Noyce uses the GitHub CLI&apos;s own login. Run <code>gh auth login</code> in a terminal on the computer or WSL distro the project lives in.</>} used="Used by the Tasks list, pull request panes and merging." />}
              {section === 'Linear' && api && <><ConnectionSignIn api={api} provider="linear" name="Linear" remote={remote} onChange={(on) => { if (on) setLinearConnected(true); }} /><AgentToolsRow source={source} provider="linear" name="Linear" /><AdvancedArea label="Use an API key instead" open={remote || pasted.Linear}><LinearSettings api={api} onKeyChanged={setLinearConnected} /></AdvancedArea></>}
              {section === 'GitLab' && api && <><ConnectionSignIn api={api} provider="gitlab" name="GitLab" remote={remote} /><AgentToolsRow source={source} provider="gitlab" name="GitLab" /><AdvancedArea label="Use a token or self-hosted GitLab instead" open={remote || pasted.GitLab}><GitLabSettings api={api} /></AdvancedArea></>}
              {section === 'Jira' && api && <><ConnectionSignIn api={api} provider="jira" name="Jira" remote={remote} /><AgentToolsRow source={source} provider="jira" name="Jira" /><AdvancedArea label="Use an API token instead" open={remote || pasted.Jira}><JiraSettings api={api} onOpenIssues={onOpenJira} /></AdvancedArea></>}
              {section === 'Spotify' && api && <SpotifySettings api={api} />}
              {section === 'Advanced' && api && <Advanced api={api} />}
              {section === 'Diagnostics' && api && <Diagnostics api={api} />}
              {section === 'Report a problem' && api && <ReportProblem api={api} />}
              {section === 'About' && api && <About api={api} />}
            </>
          )}
        </div></SearchQueryContext.Provider>}
      </div>
    </div>
  );
}

function AccountWeb({ source, onSwitchComputer }: { source: Source; onSwitchComputer?: (id: string) => void }) {
  const [email, setEmail] = useState<string | null | undefined>(undefined);
  const [busy, setBusy] = useState(false);
  const [data, setData] = useState<{ error?: string; fallback?: boolean }>({});
  const toast = useTransientNotice();
  const [, say] = toast;
  const [confirming, setConfirming] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [typed, setTyped] = useState('');
  const [deleted, setDeleted] = useState(false);
  const link = source.connection;
  useEffect(() => { source.account?.email().then(setEmail).catch(() => setEmail(null)); }, [source]);
  const exportData = async () => {
    setBusy(true); setData({});
    try {
      const name = `noyce-account-${new Date().toISOString().slice(0, 10)}.json`;
      const saved = await saveToDevice(name, { text: await exportAccountData() });
      if (saved === 'failed') setData({ error: 'Your data was read but this device could not save the file. Try again, or use another browser.' });
      if (saved === 'saved') say(`Saved ${name} to your downloads.`);
    } catch (e) {
      setData({ error: `Could not export your data: ${e instanceof Error ? e.message : 'unknown error'}. Check your connection and try again.` });
    } finally { setBusy(false); }
  };
  const remove = async () => {
    if (!email) return;
    setBusy(true); setData({});
    const result = await deleteAccount(typed.trim());
    setBusy(false); setConfirming(false); setTyped('');
    if (!result.ok) { setData({ error: result.error, fallback: result.fallback }); return; }
    setDeleted(true);
  };
  const STATE: Record<string, string> = { ready: 'Connected', connecting: 'Connecting', finding: 'Looking for your desktop', approving: 'Waiting for your desktop to accept this device', offline: 'Offline, showing the last update', 'no-desktop': 'No desktop shared yet', 'signed-out': 'Not signed in' };
  if (deleted) return (
    <Group title="Account deleted">
      <Row title="Your account and its data were deleted" desc="This device is signed out. Noyce on your desktop keeps its own local history; sign out there too.">
        <button type="button" className="btn primary" onClick={() => window.location.assign('/')}>Done</button>
      </Row>
    </Group>
  );
  if (email === undefined) return <LoadingState loading what="account details" skeleton={<SkSettings rows={2} />} />;
  if (!email) return (
    <Group title="Sign in">
      <div className="set-row"><div className="grow"><div>Not signed in</div><div className="set-desc">Sign in with the account you use in Noyce on your desktop.</div></div><a className="btn primary" href="/auth">Sign in</a></div>
    </Group>
  );
  const unsent = source.outbox?.items.length ?? 0;
  const signOut = async () => { setBusy(true); try { await source.account?.signOut(); } finally { window.location.assign('/auth'); } };
  return (
    <>
      {leaving && <Confirm title={unsent === 1 ? 'Sign out and drop a waiting message?' : `Sign out and drop ${unsent} waiting messages?`} body="They were written while your computer could not be reached and have not been sent. Signing out removes them from this device." action="Sign out" onCancel={() => setLeaving(false)} onConfirm={signOut} />}
      <Group title="Signed in">
        <div className="set-row"><div className="grow"><div className="ellipsis">{email}</div></div>
          <button type="button" className="btn outline" disabled={busy} onClick={() => { if (unsent) setLeaving(true); else void signOut(); }}>Sign out</button>
        </div>
      </Group>
      {link && <Group title="Your computers">
        <div className="set-row">
          <div className="grow">
            <div>{link.desktopName || 'Your desktop'}</div>
            <div className="set-desc">
              {STATE[link.state] || link.state}
            </div>
          </div>
        </div>
        {(link.hosts || []).map((host) => (
          <div key={host.id} className="set-row">
            <div className="grow">
              <div>{host.name}</div>
              <div className="set-desc">{host.online ? 'Online' : 'Offline'}{!host.remoteEnabled ? ' · Remote off' : ''}</div>
            </div>
            {host.id === link.desktopId ? (
              <span className="badge icon-badge" title="This is the computer your phone uses now"><Icon name="check" size={13} /><span className="sr-only">Active</span></span>
            ) : (
              <button type="button" className="btn outline" disabled={!host.remoteEnabled} onClick={() => onSwitchComputer?.(host.id)}>Switch</button>
            )}
          </div>
        ))}
      </Group>}
      <LostDevice source={source} />
      {link?.state === 'ready' && <SignInSync source={source} host={link.desktopName || 'your desktop'} />}
      <Group title="Your data">
        <Row title="Export my data" desc="Download a copy of everything your account holds: desktops, paired devices, desktop summaries, usage backup, notification addresses and encrypted sign-in sync data.">
          <button type="button" className="btn outline" disabled={busy} onClick={() => void exportData()}>{busy && !confirming ? 'Working...' : 'Export'}</button>
        </Row>
        <Row title="Delete my account" desc="Deletes your account and everything above from Noyce's servers, and signs out here. Chats and history on your desktop stay there.">
          <button type="button" className="btn outline danger" disabled={busy} onClick={() => { setData({}); setTyped(''); setConfirming(true); }}>Delete account</button>
        </Row>
        <FormResult error={data.error} toast={toast} />
        {data.fallback && <Row title="Delete by email instead" desc={<>Email <a href={`mailto:${PRIVACY_EMAIL}`}>{PRIVACY_EMAIL}</a> from {email} and your account will be deleted within 30 days.</>} />}
      </Group>
      {confirming && (
        <Confirm
          title="Delete your account?"
          body="Your account, desktops, paired devices, desktop summaries, usage backup and notification addresses are deleted for good. Every phone and browser loses access to your desktops. This cannot be undone."
          action={busy ? 'Deleting...' : 'Delete account'}
          disabled={busy || typed.trim().toLowerCase() !== email.toLowerCase()}
          onConfirm={() => void remove()}
          onCancel={() => { if (!busy) setConfirming(false); }}
        >
          <label className="confirm-field">Type {email} to confirm
            <input type="email" autoComplete="off" spellCheck={false} value={typed} onChange={(e) => setTyped(e.target.value)} />
          </label>
        </Confirm>
      )}
    </>
  );
}

const AGENT_NAMES: Record<string, string> = { 'claude-code': 'Claude Code', codex: 'Codex', antigravity: 'Antigravity' };

type CliStatus = { supported: boolean; installed: boolean; linkPath: string; other: string | null };

function General({ api }: { api: DesktopApi }) {
  const routing = useSetting<{ policy: string; fallback_order: string[]; fallback_models?: Record<string, string>; handoff_summary?: string; handoff_brief_tokens?: number | null }>(api, 'routing/policy');
  const catalog = useSetting<{ providers?: { agent: string; models?: { model: string; display_name: string }[] }[] }>(api, 'model-catalog');
  const notify = useSetting<Record<string, boolean | number>>(api, 'settings/notifications');
  const hibernation = useSetting<{ enabled: boolean; idle_minutes: number }>(api, 'settings/hibernation');
  const [login, setLogin] = useState<boolean | null>(null);
  const [loginError, setLoginError] = useState('');
  const bridge = (window as { noyceDesktop?: { getLoginItem?: () => Promise<boolean>; setLoginItem?: (on: boolean) => Promise<boolean>; cliStatus?: () => Promise<CliStatus>; installCli?: () => Promise<CliStatus> } }).noyceDesktop;
  const [cli, setCli] = useState<CliStatus | null>(null);
  const [cliBusy, setCliBusy] = useState(false);
  const [cliError, setCliError] = useState('');
  useEffect(() => { bridge?.cliStatus?.().then(setCli).catch(() => setCli(null)); }, [bridge]);
  const [loginReadError, setLoginReadError] = useState('');
  useEffect(() => { bridge?.getLoginItem?.().then(setLogin).catch((e: Error) => setLoginReadError(`Could not read the Open at login setting: ${reason(e, 'the system refused')}.`)); }, [bridge]);
  if (routing.value === null) return <LoadingState loading={!routing.error} error={routing.loadReason} what="general settings" onRetry={routing.reload} skeleton={<SkSettings rows={4} />} />;

  const order = routing.value?.fallback_order?.length ? routing.value.fallback_order : ['claude-code', 'codex', 'antigravity'];
  const saveRouting = (policy: string, next: string[]) => routing.save(() => api.post('routing/policy', { policy, fallback_order: next }));
  const picks = routing.value?.fallback_models || {};
  const modelsFor = (agent: string) => (catalog.value?.providers || [])
    .filter((p) => (p.agent === 'claude' ? 'claude-code' : p.agent) === agent)
    .flatMap((p) => p.models || [])
    .filter((m) => m.model !== '@default');
  const pick = (agent: string, model: string) => {
    const next = { ...picks };
    if (model) next[agent] = model; else delete next[agent];
    routing.save(() => api.post('routing/policy', { policy: routing.value?.policy || 'ask_first', fallback_models: next }));
  };
  const move = (i: number, by: number) => {
    const next = [...order];
    const [item] = next.splice(i, 1);
    next.splice(i + by, 0, item);
    saveRouting(routing.value?.policy || 'ask_first', next);
  };

  return (
    <>
      <Group title="When a limit runs out">
        <Row title="Switch to the next agent" desc="Automatically hands off an idle chat at 5% or less when a fallback has capacity. The next message carries the conversation to that agent.">
          <Segmented label="Switch to the next agent" value={routing.value?.policy || 'ask_first'} options={[['ask_first', 'Ask me'], ['automatic', 'Automatically'], ['deny_cross_provider', 'Never']]} onChange={(p) => saveRouting(p, order)} />
        </Row>
        <Row title="Fallback order" desc="The first one with enough left is suggested, on the model you pick for it. You can still change the model in any chat.">
          <ol className="order">
            {order.map((p, i) => (
              <li key={p}>
                <span className="faint">{i + 1}</span><span className="grow">{AGENT_NAMES[p] || p}</span>
                <span className="order-controls">
                <Select className="order-model" aria-label={`Model to switch to on ${AGENT_NAMES[p] || p}`} value={picks[p] || ''} onValueChange={(nextValue) => pick(p, nextValue)}>
                  <SelectOption value="">Agent default</SelectOption>
                  {picks[p] && !modelsFor(p).some((m) => m.model === picks[p]) && <SelectOption value={picks[p]}>{picks[p]}</SelectOption>}
                  {modelsFor(p).map((m) => <SelectOption key={m.model} value={m.model}>{m.display_name}</SelectOption>)}
                </Select>
                <button type="button" className="icon-btn" aria-label={`Move ${AGENT_NAMES[p] || p} up`} disabled={i === 0} onClick={() => move(i, -1)}><Icon name="chevronUp" size={14} /></button>
                <button type="button" className="icon-btn" aria-label={`Move ${AGENT_NAMES[p] || p} down`} disabled={i === order.length - 1} onClick={() => move(i, 1)}><Icon name="chevronDown" size={14} /></button>
                </span>
              </li>
            ))}
          </ol>
        </Row>
        <Row title="Warn 30 minutes before" desc="Once per limit window, on desktop and phone.">
          {notify.value ? (
            <Switch label="Warn 30 minutes before a limit runs out" on={Boolean(notify.value.limit_running_out)} onChange={(on) => notify.change({ limit_running_out: on })} />
          ) : notify.error ? (
            <button type="button" className="btn outline" onClick={notify.reload}>Retry</button>
          ) : <SkInline w={44} />}
        </Row>
      </Group>
      <Group title="Switching agents">
        <Row title="Long chats" desc="A chat too long to carry over whole goes to the next agent as a brief: what is open, what changed, what failed and the latest conversation. An added summary uses tokens from the outgoing agent's plan.">
          <Segmented
            label="Long chats"
            value={routing.value?.handoff_summary || 'ask'}
            options={[['ask', 'Show the brief first'], ['ai', 'Add a summary'], ['noyce', 'Switch right away']]}
            onChange={(handoff_summary) => routing.save(() => api.post('routing/policy', { policy: routing.value?.policy || 'ask_first', handoff_summary }))}
          />
        </Row>
        <Row title="Brief size" desc="The most a brief may take of the next agent's context. A larger one keeps more of the conversation.">
          <Segmented
            label="Brief size"
            value={String(routing.value?.handoff_brief_tokens ?? 0)}
            options={[['3000', 'Small'], ['0', 'Standard'], ['12000', 'Large']]}
            onChange={(tokens) => routing.save(() => api.post('routing/policy', { policy: routing.value?.policy || 'ask_first', handoff_brief_tokens: Number(tokens) }))}
          />
        </Row>
      </Group>
      {(login !== null || loginReadError) && (
        <Group title="Desktop">
          <Row title="Open at login" desc="Start Noyce when you sign in to this computer.">
            <Switch label="Open at login" disabled={login === null} on={Boolean(login)} onChange={(on) => { setLoginError(''); bridge?.setLoginItem?.(on).then(setLogin).catch((e: Error) => setLoginError(`Could not change Open at login: ${reason(e, 'the system refused')}.`)); }} />
          </Row>
          {cli?.supported && (
            <Row title="noyce command" desc={cli.installed ? `Installed at ${cli.linkPath}. Run noyce in a new terminal window.` : cli.other ? `${cli.linkPath} already points to ${cli.other}. Adding replaces that link with this app's command.` : `Adds the noyce command at ${cli.linkPath} so you can run it in a terminal.`}>
              {cli.installed ? <span className="muted small">Added</span> : (
                <button type="button" className="btn outline sm" disabled={cliBusy} onClick={() => { setCliBusy(true); setCliError(''); bridge?.installCli?.().then(setCli).catch((e: Error) => setCliError(`Could not add the noyce command: ${reason(e, 'the system refused')}`)).finally(() => setCliBusy(false)); }}>{cliBusy ? 'Adding' : 'Add command'}</button>
              )}
            </Row>
          )}
          {cliError && <p className="error small" role="alert">{cliError}</p>}
          {loginReadError && <p className="error small" role="alert">{loginReadError}</p>}
          {loginError && <p className="error small" role="alert">{loginError}</p>}
        </Group>
      )}
      <TidySettings api={api} />
      <TurnFilesSetting api={api} />
      <AdvancedArea>
        <Group title="Session hibernation">
          <Row title="Auto-hibernate idle sessions" desc="Stops idle agents to free memory. Working sessions, pending approvals and queued messages are never stopped. Send or clear a draft before you step away.">
            {hibernation.value ? (
              <Switch
                label="Auto-hibernate idle sessions"
                on={Boolean(hibernation.value.enabled)}
                onChange={(enabled) => hibernation.change({ enabled })}
              />
            ) : hibernation.error ? (
              <button type="button" className="btn outline" onClick={hibernation.reload}>Retry</button>
            ) : <SkInline w={44} />}
          </Row>
          <Row title="Hibernate after" desc="Idle time before a managed session is hibernated.">
            <Segmented
              label="Hibernate after"
              value={String(hibernation.value?.idle_minutes ?? 30)}
              disabled={hibernation.value ? !hibernation.value.enabled : false}
              options={hibernationOptions(hibernation.value?.idle_minutes ?? 30)}
              onChange={(v) => hibernation.change({ idle_minutes: Number(v) })}
            />
          </Row>
          {hibernation.error && <p className="error small" role="alert">{hibernation.error}</p>}
        </Group>
      </AdvancedArea>
      {(routing.error || notify.error) && <p className="error" role="alert">{routing.error || notify.error}</p>}
      <p className="saved-note" role="status" aria-live="polite">{routing.saved && !routing.error ? 'Saved' : ''}</p>
    </>
  );
}

type Step = SetupStep;
type ProviderStatus = { name: string; provider: string; ready: boolean; account?: string | null; steps: Step[] };

function Agents({ api }: { api: DesktopApi }) {
  const status = useSetting<{ providers: ProviderStatus[] }>(api, 'onboarding/status');
  const approvals = useSetting<{ projects: string[] }>(api, 'approvals');
  const features = useSetting<Record<string, boolean>>(api, 'settings/features');
  const exact = useSetting<{ providers: LimitsSource[] }>(api, 'limits');
  const overview = useSetting<LimitsOverviewRow[]>(api, 'providers/overview');
  const [limitsBusy, setLimitsBusy] = useState('');
  const [limitsError, setLimitsError] = useState('');
  const setExact = async (id: string, on: boolean) => {
    setLimitsBusy(id); setLimitsError('');
    try {
      exact.setValue(await api.post<{ providers: LimitsSource[] }>(`limits/${id}`, { enabled: on }));
      overview.reload();
    } catch (e) {
      setLimitsError(`Could not change exact limits: ${reason(e, 'the desktop did not answer')}. Try again.`);
      exact.reload();
    } finally {
      setLimitsBusy('');
    }
  };
  if (status.value === null) return <LoadingState loading={!status.error} error={status.loadReason} what="agent settings" onRetry={status.reload} skeleton={<SkSettings rows={3} />} />;
  return (
    <>
      <Group>
        <Row title="Setup" desc="Check your agents, pick a project and connect your phone, step by step.">
          <button type="button" className="btn outline" onClick={() => openSetup()}>Run setup again</button>
        </Row>
      </Group>
      {(status.value?.providers || []).map((p) => {
        const limits = limitsRow(p.provider, p.name, overview.value || [], exact.value?.providers || []);
        return (
        <Group key={p.provider} title={p.name}>
          {/* Exact limits have their own Limits row below, with the switch, its terms and each place's state. */}
          {p.steps.filter((s) => s.id !== 'limits').map((s) => {
            const action = stepAction(s, p.name);
            const state = stepState(s);
            return (
              <Row key={s.id} title={s.label} desc={<>
                {s.note && <span className="desc-line">{s.note}</span>}
                {action.kind === 'command' && (
                  <span className="setup-cmd">
                    <span className="setup-cmd-line"><code>{action.command}</code><CopyButton text={action.command} label={`Copy ${action.command}`} /></span>
                    <span>{action.what}</span>
                  </span>
                )}
                {action.kind === 'link' && <span className="setup-cmd">{action.what}</span>}
              </>}>
                {/* Once on, the step waits for its first reading: show that, not the Turn on button again. */}
                {action.kind === 'limits' ? (
                  <button type="button" className="btn outline" onClick={() => status.save(() => api.post(`limits/${p.provider}`, { enabled: true }))}>Turn on</button>
                ) : action.kind === 'link' ? (
                  <a className="btn outline" data-external href={action.href} target="_blank" rel="noopener noreferrer" aria-label={`Download ${p.name}, opens in your browser`}>Open download page <Icon name="external" size={14} /></a>
                ) : (
                  <>
                    <span className={`status ${state.tone}`}>{state.label}</span>
                    {s.id === 'installed' && action.kind === 'command' && <InstallButton agent={p.provider} name={p.name} command={action.command} kind={s.missing ? 'reinstall' : 'install'} onChanged={status.reload} />}
                    {s.update && <InstallButton agent={p.provider} name={p.name} command={s.update} kind="update" onChanged={status.reload} />}
                  </>
                )}
              </Row>
            );
          })}
          {overview.value && exact.value && (() => {
            const src = exact.value.providers.find((x) => x.id === p.provider);
            const state = src && limitsStatus(src, ago);
            return (
              <Row title="Limits" desc={<>
                <span className="desc-line" data-testid={`agent-limits-${p.provider}`}>{limits.text}</span>
                {src?.enabled && placeLines(src.places).map((line) => <span key={line.text} className="desc-line">{line.text}</span>)}
                {src?.enabled && src.issue && !src.places?.length && <span className="desc-line" role="status" data-testid={`limits-issue-${src.id}`}>{src.issue}</span>}
                {src && <span className="desc-line" data-testid={`limits-terms-${src.id}`}>Exact limits: your {src.name} sign-in is used by Noyce, not by {src.name}&apos;s own app, to read your limits every minute, even when no {src.name} agent runs. Never a model request. The provider may not allow that, and it could affect your account. Without this, Noyce estimates your limits.</span>}
                {limitsError && limitsBusy === '' && src && <span className="desc-line error" role="alert">{limitsError}</span>}
              </>}>
                {state && <span className={`status ${state.tone}`}>{state.text}</span>}
                {src && <Switch label={`Exact ${src.name} limits`} on={src.enabled} disabled={limitsBusy !== ''} onChange={(on) => setExact(src.id, on)} />}
              </Row>
            );
          })()}
        </Group>
        );
      })}
      <ClaudeTokenSettings api={api} />
      {(status.value?.providers || []).some((p) => !p.ready || p.steps.some((s) => s.state !== 'done')) && (
        <Group>
          <Row title="Ran a setup command?" desc="Commands run in your own terminal, so Noyce cannot see them finish. Check again to update the steps above.">
            <button type="button" className="btn outline" onClick={status.reload}>Check again</button>
          </Row>
        </Group>
      )}
      <Group>
        <Row title="Give agents Noyce tools" desc="Agents started from Noyce can check limits, propose a handoff and use the browser pane. Their own settings files are not changed.">
          <Switch label="Give agents Noyce tools" disabled={features.value === null} on={features.value?.agent_tools_enabled !== false} onChange={(on) => features.change({ agent_tools_enabled: on })} />
        </Row>
        <Row title="Let agents use the web" desc={<>
          <span className="desc-line">Agents started from Noyce can search the web and read web pages, in chats and in scheduled tasks.</span>
          <span className="desc-line">Turning this off works for Claude Code and Codex, and keeps the browser pane to pages on this computer. Antigravity can always search, and OpenCode and terminal agents follow their own settings.</span>
        </>}>
          <Switch label="Let agents use the web" disabled={features.value === null} on={features.value?.agent_web_enabled !== false} onChange={(on) => features.change({ agent_web_enabled: on })} />
        </Row>
        <Row title="Suggested messages" desc={<>
          <span className="desc-line">When Claude Code finishes, the next message it suggests shows in grey in the empty message box. Press Tab to edit it, or Escape to hide it. It is never sent by itself.</span>
          <span className="desc-line">Claude Code writes each suggestion with a short extra request of its own, which counts toward your plan's usage or API cost, also when you are close to a limit. Turning this off stops those requests in chats started from Noyce.</span>
          <span className="desc-line">Applies when a chat starts or resumes. If you turned suggestions off in Claude Code, they stay off. Chats on SSH machines do not show them, and Codex and Antigravity do not suggest messages.</span>
        </>}>
          <Switch label="Suggested messages" disabled={features.value === null} on={features.value?.suggested_messages_enabled !== false} onChange={(on) => features.change({ suggested_messages_enabled: on })} />
        </Row>
        <Row title="Let agents control the browser pane" desc={<>
          <span className="desc-line">Agents can click, type and scroll in the browser pane of their own chat, for example to test a web app. You see every action and can stop it.</span>
          <span className="desc-line">Agents can act in any account signed in to that browser, and a page can contain text meant to mislead them. They never type into payment, bank or verification-code fields, and what they type is never shown.</span>
        </>}>
          <Switch label="Let agents control the browser pane" disabled={features.value === null} on={features.value?.agent_browser_control_enabled !== false} onChange={(on) => features.change({ agent_browser_control_enabled: on })} />
        </Row>
        <Row title="Let agents control devices" desc={<>
          <span className="desc-line">Agents can tap, type, swipe, install and launch your target app on the Android device or iOS Simulator bound to their chat.</span>
          <span className="desc-line">Turning this off keeps read-only tools (list, screenshot, UI tree and logs) available.</span>
        </>}>
          <Switch label="Let agents control devices" disabled={features.value === null} on={features.value?.agent_device_control_enabled !== false} onChange={(on) => features.change({ agent_device_control_enabled: on })} />
        </Row>
        {features.error && <p className="error">{features.error}</p>}
      </Group>
      <WslDistros api={api} />
      <Group title="Project trust">
        <ProjectTrustList api={api} />
        {/* Folders an older version allowed everything in, from a held approval: removable only. */}
        {(approvals.value?.projects || []).map((path) => (
          <Row key={path} title={`${path.split(/[\\/]/).filter(Boolean).pop() || path} · allows all requests (older setting)`} desc={path}>
            <button type="button" className="icon-btn danger" aria-label={`Remove ${path} from trusted projects`} title="Remove" onClick={() => approvals.save(() => api.del('approvals/projects', { path }).catch((e: unknown) => { throw new Error(`Could not remove ${path} from trusted projects: ${reason(e, 'the desktop did not answer')}. Try again, and restart Noyce if it keeps failing.`); }))}><Icon name="trash" size={15} /></button>
          </Row>
        ))}
        {approvals.error && <p className="error" role="alert">{approvals.error}</p>}
      </Group>
      {status.error && <p className="error">{status.error}</p>}
    </>
  );
}

type Habits = {
  check_limits: boolean;
  use_workers?: boolean;
  enforce_check_limits?: boolean;
  enforce_forbidden_commands?: boolean;
  forbidden_commands?: string[];
  enforce_protected_files?: boolean;
  protected_files?: string[];
};
type HabitSettings = { defaults: Habits; projects: Record<string, Habits> };
type HabitView = { settings: HabitSettings; projects: string[]; resolved: Habits; project: string; tools_enabled: boolean };

function parsePatterns(raw: string): string[] {
  return raw.split(/[,\n]/).map((s) => s.trim()).filter(Boolean);
}

function AgentHabits({ api }: { api: DesktopApi }) {
  const [project, setProject] = useState('');
  const path = `settings/agent-habits${project ? `?project=${encodeURIComponent(project)}` : ''}`;
  const habits = useSetting<HabitView>(api, path);
  const [busy, setBusy] = useState(false);
  const value = habits.value?.project === project ? habits.value : null;
  const settings = value?.settings;
  const override = project ? settings?.projects[project] : undefined;
  const current = override ?? (project ? value?.resolved : settings?.defaults);
  const [cmdDraft, setCmdDraft] = useState<string | null>(null);
  const [fileDraft, setFileDraft] = useState<string | null>(null);
  useEffect(() => { setCmdDraft(null); setFileDraft(null); }, [project, value]);
  const save = async (next: HabitSettings) => {
    if (busy || !value) return;
    setBusy(true);
    await habits.save(async () => {
      await api.post('settings/agent-habits', next).catch((e: unknown) => {
        throw new Error(`Could not save agent habits: ${reason(e, 'the desktop did not answer')}. Try again.`);
      });
      habits.setValue(await api.get<HabitView>(path));
    });
    setBusy(false);
  };
  const updateHabits = (patch: Partial<Habits>) => {
    if (!settings || !current) return;
    const next = { ...current, ...patch };
    void save(project ? { ...settings, projects: { ...settings.projects, [project]: next } } : { ...settings, defaults: next });
  };
  const disabled = busy || (!!project && !override);
  return <Group>
    <Row title="Instructions for agents" desc="Sent to chats Noyce starts and to agents using Noyce tools. Running chats get changes when they restart. Opt-in checks flag a note in chat after a turn without blocking the agent." />
    {value?.tools_enabled === false && <p className="set-desc" role="status">Turn on Give agents Noyce tools to deliver habits.</p>}
    {!value ? <LoadingState loading={!habits.error} error={habits.loadReason} what="agent habits" onRetry={habits.reload} skeleton={<SkSettings rows={2} />} /> : <>
      <Row title="Habits for" desc="Inherits the closest project override or All projects. Saved only in Noyce.">
        <Select aria-label="Habits for" value={project} disabled={busy} onValueChange={setProject}>
          <SelectOption value="">All projects</SelectOption>
          {value.projects.map((folder) => <SelectOption key={folder} value={folder}>{folder}</SelectOption>)}
        </Select>
      </Row>
      {project && <Row title="Use project habits" desc="Turn off to inherit habits again.">
        <Switch label="Use project habits" on={!!override} disabled={busy} onChange={(on) => {
          const projects = { ...value.settings.projects };
          if (on) projects[project] = { ...value.resolved };
          else delete projects[project];
          void save({ ...value.settings, projects });
        }} />
      </Row>}
      <Row title="Check limits before long work" desc="Ask agents to check remaining provider limits and propose a handoff when capacity is low.">
        <Switch label="Check limits before long work" on={current?.check_limits === true} disabled={disabled} onChange={(on) => updateHabits({ check_limits: on })} />
      </Row>
      <Row title="Use Noyce workers for work an agent hands off" desc="Ask agents to start Noyce workers instead of subagents of their own when they split up work. You can see, open and steer those workers. Quick lookups may stay with the agent, and a worker starts none itself.">
        <Switch label="Use Noyce workers for work an agent hands off" on={current?.use_workers !== false && !!current} disabled={disabled} onChange={(on) => updateHabits({ use_workers: on })} />
      </Row>
      <Row title="Flag when limits are not checked" desc="Show a note in chat after a long turn that did not check provider limits.">
        <Switch label="Flag when limits are not checked" on={current?.enforce_check_limits === true} disabled={disabled || current?.check_limits !== true} onChange={(on) => updateHabits({ enforce_check_limits: on })} />
      </Row>
      <Row title="Flag forbidden commands" desc={<>
        <span className="desc-line">Show a note in chat if a turn runs a matching command (comma-separated).</span>
        <input
          type="text"
          aria-label="Forbidden commands"
          placeholder="rm -rf, git push --force"
          disabled={disabled}
          value={cmdDraft ?? (current?.forbidden_commands ?? []).join(', ')}
          onChange={(e) => setCmdDraft(e.target.value)}
          onBlur={() => { if (cmdDraft !== null) { updateHabits({ forbidden_commands: parsePatterns(cmdDraft) }); setCmdDraft(null); } }}
        />
      </>}>
        <Switch label="Flag forbidden commands" on={current?.enforce_forbidden_commands === true} disabled={disabled} onChange={(on) => updateHabits({ enforce_forbidden_commands: on })} />
      </Row>
      <Row title="Flag protected files" desc={<>
        <span className="desc-line">Show a note in chat if a turn edits a matching file or path (comma-separated).</span>
        <input
          type="text"
          aria-label="Protected files"
          placeholder=".env, secrets/"
          disabled={disabled}
          value={fileDraft ?? (current?.protected_files ?? []).join(', ')}
          onChange={(e) => setFileDraft(e.target.value)}
          onBlur={() => { if (fileDraft !== null) { updateHabits({ protected_files: parsePatterns(fileDraft) }); setFileDraft(null); } }}
        />
      </>}>
        <Switch label="Flag protected files" on={current?.enforce_protected_files === true} disabled={disabled} onChange={(on) => updateHabits({ enforce_protected_files: on })} />
      </Row>
    </>}
    {habits.error && value && <p className="error" role="alert">{habits.error}</p>}
  </Group>;
}

type WslDistro = { name: string; label: string; running: boolean; claude_hook: 'integrated' | 'missing' | 'unknown' };

/** Each WSL distro is set up on its own: its Claude Code gets the hook and a status line tagged with it. */
function WslDistros({ api }: { api: DesktopApi }) {
  const list = useSetting<{ distros: WslDistro[] }>(api, 'wsl/distros');
  const [busy, setBusy] = useState('');
  const [notes, setNotes] = useState<Record<string, { ok: boolean; text: string }>>({});
  const distros = list.value?.distros || [];
  // Only Windows with WSL has distros: show nothing until the list says there are some, so other
  // systems never flash a WSL group that then disappears.
  if (!list.error && distros.length === 0) return null;
  const setUp = async (name: string) => {
    setBusy(name);
    try {
      const r = await api.post<{ ok: boolean; message: string }>('wsl/integrate', { distro: name });
      setNotes((n) => ({ ...n, [name]: { ok: r.ok, text: r.message } }));
      list.reload();
    } catch (e) {
      setNotes((n) => ({ ...n, [name]: { ok: false, text: `Could not set up ${name}: ${reason(e, 'the desktop did not answer')}. Try again.` } }));
    } finally {
      setBusy('');
    }
  };
  return (
    <Group title="WSL">
      {distros.map((d) => (
        <Row
          key={d.name}
          title={d.label}
          desc={notes[d.name]?.text || (!d.running ? 'Not running. Start it (open a terminal in it), then set it up here.' : d.claude_hook === 'integrated' ? 'Claude Code limits and approvals from this distro reach Noyce.' : d.claude_hook === 'missing' ? 'Claude Code here is not set up, or it points at a Noyce install that moved, so its limits and approvals do not reach Noyce. Set it up again to fix this.' : 'No Claude Code settings found yet. Run Claude once in this distro, then set it up.')}
        >
          {d.running && d.claude_hook !== 'integrated'
            ? <button type="button" className="btn outline" disabled={busy !== ''} onClick={() => void setUp(d.name)}>{busy === d.name ? 'Setting up...' : 'Set up'}</button>
            : <span className={`status ${d.claude_hook === 'integrated' ? 'ok' : ''}`}>{d.claude_hook === 'integrated' ? 'Set up' : 'Stopped'}</span>}
        </Row>
      ))}
      {list.error && <p className="error">{list.error} <button type="button" className="btn outline" onClick={list.reload}>Retry</button></p>}
    </Group>
  );
}

const NOTIFY: [string, string, string][] = [
  ['approval_waiting', 'An agent needs your approval', 'Commands and edits the agent asks about.'],
  ['needs_attention', 'An agent hit an error', 'When it stops and needs you.'],
  ['turn_finished', 'Long work finished', 'When a turn that took a while is done.'],
  ['session_stopped', 'An agent stopped', 'When a running chat ends.'],
  ['background_finished', 'A background task finished', 'A command or helper the agent left running.'],
  ['background_failed', 'A background task failed', 'The agent may already be dealing with it.'],
  ['limit_low', 'A limit is low', 'Once per limit window.'],
  ['limit_running_out', 'A limit runs out soon', 'When you use it faster than it lasts.'],
  ['limit_reset', 'A limit reset', 'When you can use that agent again.'],
  ['budget_alert', 'Budget warnings and limits', 'When an orchestration or session budget nears or hits its limit.'],
];

/** The alert types, grouped by what they are about, so a long list of switches is scannable. */
const NOTIFY_GROUPS: [string, string[]][] = [
  ['An agent needs you', ['approval_waiting', 'needs_attention']],
  ['Chats', ['turn_finished', 'session_stopped']],
  ['Background tasks', ['background_finished', 'background_failed']],
  ['Limits and budgets', ['limit_low', 'limit_running_out', 'limit_reset', 'budget_alert']],
];

/** Background notifications for this browser or phone (web push or the Android app). */
function DevicePush() {
  const [on, setOn] = useState(false);
  useEffect(() => { void deviceNotificationsOn().then(setOn); }, []);
  const [note, setNote] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;
  const tell = ({ ok, message }: { ok: boolean; message: string }) => { setNote(ok ? '' : message); say(ok ? message : ''); };
  const unsupported = getNotificationPermission() === 'unsupported';
  return (
    <Group title="This device">
      <Row title="Notifications on this device" desc={unsupported ? 'This browser cannot show notifications. Install the app or use another browser.' : 'Get alerts here when an agent needs you or a limit runs out.'}>
        <Switch label="Notifications on this device" disabled={unsupported} on={on} onChange={async (next) => {
          setNote('');
          if (next) {
            const granted = await requestNotificationPermission();
            if (!granted) { setNote('Notifications were not allowed. Allow them in your browser or phone settings.'); return; }
            const result = await triggerServerPushTest();
            setOn(result.ok);
            tell(result);
          } else {
            const off = await disableDeviceNotifications();
            setOn(!off);
            if (!off) setNote('Notifications are still on: the account did not answer. Check your connection, then try again.');
          }
        }} />
      </Row>
      {on && (
        <Row title="Send a test" desc="Checks that alerts reach this device.">
          <button type="button" className="btn outline" onClick={() => triggerServerPushTest().then(tell)}>Send test</button>
        </Row>
      )}
      {note && <Row title={note} />}
      <Toast of={toast} />
    </Group>
  );
}

type NotifySettings = Record<string, boolean | number | [string, string] | null>;

/** What the desktop notifies about. Same command on every platform, so the phone can change it. */
function Notifications({ source }: { source: Source }) {
  const [value, setValue] = useKept<NotifySettings | null>(source, 'notification settings', null);
  const [error, setError] = useState('');
  const load = useCallback(() => {
    setError('');
    source.command({ type: 'notification_settings' }, 'notification_settings').then((r) => setValue((r.settings as NotifySettings) || {})).catch((e: Error) => setError(e.message || 'the desktop did not answer'));
  }, [source, setValue]);
  useEffect(load, [load]);
  // Opened before the desktop answered: it fills in when the link is there.
  useDataChanged(source, [], load);
  const set = async (patch: NotifySettings) => {
    if (!value) return;
    const previous = value;
    const next = { ...value, ...patch };
    setValue(next); setError('');
    await source.command({ type: 'notification_settings', settings: next }, 'notification_settings').then((r) => setValue((r.settings as NotifySettings) || next)).catch((e: Error) => {
      setValue(previous);
      const to = Object.values(patch)[0];
      setError(`Could not save: ${reason(e, 'the desktop did not answer')}.${typeof to === 'boolean' ? ` Still ${to ? 'off' : 'on'}.` : ''}`);
    });
  };
  const n = { value, error };
  const quiet = Array.isArray(value?.quiet) ? value.quiet : null;
  if (!value) return <LoadingState loading={!error} error={error} what="notification settings" onRetry={load} skeleton={<SkSettings rows={4} />} />;
  return (
    <>
      {NOTIFY_GROUPS.map(([heading, keys]) => (
        <Group key={heading} title={heading}>
          {NOTIFY.filter(([key]) => keys.includes(key)).map(([key, title, desc]) => (
            <Fragment key={key}>
              <Row title={title} desc={desc}><Switch label={title} on={Boolean(n.value?.[key])} onChange={(on) => set({ [key]: on })} /></Row>
              {key === 'turn_finished' && value.turn_finished && (
                <Count title="Counts as long after" unit="minutes" value={Number(value.turn_finished_min_minutes ?? 2)} min={0} max={1440} onSave={(it) => set({ turn_finished_min_minutes: it })} />
              )}
            </Fragment>
          ))}
        </Group>
      ))}
      <Group title="What they say">
        <Row title="Show what the agent said" desc="The start of its answer or question. When off, only that it is done or asks.">
          <Switch label="Show what the agent said" on={value.preview !== false} onChange={(on) => set({ preview: on })} />
        </Row>
      </Group>
      <Group title="Jake">
        <Row title="Messages from Jake" desc="When you are not looking at his chat. Reminders you asked for always come.">
          <Switch label="Messages from Jake" on={n.value?.jake !== false} onChange={(on) => set({ jake: on })} />
        </Row>
      </Group>
      <Group title="Quiet hours">
        <Row title="Quiet hours" desc="Only your reminders come then. What Jake said meanwhile comes when they end.">
          <Switch label="Quiet hours" on={quiet !== null} onChange={(on) => set({ quiet: on ? ['22:00:00', '07:00:00'] : null })} />
        </Row>
        {quiet && <Row title="From"><Clock label="Quiet from" value={quiet[0].slice(0, 5)} onSave={(it) => set({ quiet: [`${it}:00`, quiet[1]] })} /></Row>}
        {quiet && <Row title="Until"><Clock label="Quiet until" value={quiet[1].slice(0, 5)} onSave={(it) => set({ quiet: [quiet[0], `${it}:00`] })} /></Row>}
      </Group>
      <Group title="Which chats">
        <Row title="Only chats started in Noyce" desc="Ignore chats you run directly in the agents' own apps.">
          <Switch label="Only chats started in Noyce" on={Boolean(n.value?.managed_only)} onChange={(on) => set({ managed_only: on })} />
        </Row>
      </Group>
      {n.error && <p className="error" role="alert">{n.error}</p>}
    </>
  );
}

type QuickAction = { id: string; label: string; prompt: string };

/** Saved prompts you insert by typing "/" in the message box. */
function QuickActions({ source }: { source: Source }) {
  const [list, setList] = useKept<QuickAction[] | null>(source, 'quick actions', null);
  const [label, setLabel] = useState('');
  const [prompt, setPrompt] = useState('');
  const [error, setError] = useState('');
  const [loadFailed, setLoadFailed] = useState('');
  const [saving, setSaving] = useState(false);
  // What the desktop holds, and the saves still on their way. Each save starts from the list the
  // one before it left, so two quick changes both stick instead of the second undoing the first.
  const saved = useRef<QuickAction[] | null>(list);
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const inFlight = useRef(0);
  const load = useCallback(() => {
    setLoadFailed('');
    source.command({ type: 'quick_actions', action: 'get' }, 'quick_actions')
      .then((r) => { if (inFlight.current) return; saved.current = (r.actions as QuickAction[]) || []; setList(saved.current); })
      .catch((e: Error) => { if (saved.current === null) setLoadFailed(reason(e, 'the desktop did not answer')); });
  }, [source, setList]);
  useEffect(load, [load]);
  // Saved on another window or device: show it, unless a save from here is still on its way.
  useDataChanged(source, ['settings'], load, 300);
  const save = (change: (current: QuickAction[]) => QuickAction[], what: string): Promise<boolean> => {
    setError('');
    inFlight.current += 1;
    setSaving(true);
    setList((shown) => shown && change(shown));
    const run = queue.current.then(async () => {
      const current = saved.current ?? [];
      const next = change(current);
      setList(next);
      try {
        const r = await source.command({ type: 'quick_actions', action: 'set', actions: next }, 'quick_actions');
        saved.current = (r.actions as QuickAction[]) || next;
        return true;
      } catch (e) {
        setError(`Could not ${what}: ${reason(e, 'the desktop did not answer')}. Nothing changed; try again.`);
        return false;
      } finally {
        inFlight.current -= 1;
        if (!inFlight.current) { setSaving(false); setList(saved.current); }
      }
    });
    queue.current = run;
    return run;
  };
  const undo = useUndo();
  if (list === null && loadFailed) return <LoadingState loading={false} error={loadFailed} what="quick actions" onRetry={load} skeleton={<SkRows n={3} icon={false} />} />;
  return (
    <>
      <p className="set-desc">Type / in the message box to insert one of these.</p>
      <Group>
        {list === null && <SkRows n={3} icon={false} />}
        {list?.length === 0 && <EmptyState title="No quick actions yet" reason="Add one below, for example Review this change." />}
        {list?.map((a) => (
          <ListRow key={a.id} title={a.label} meta={a.prompt}
            trail={<button type="button" className="icon-btn danger" aria-label={`Delete ${a.label}`} title="Delete" onClick={() => {
              const at = list.indexOf(a);
              void save((current) => current.filter((x) => x.id !== a.id), `delete ${a.label}`)
                .then((ok) => { if (ok) undo.offer(`Deleted ${a.label}.`, () => void save((current) => [...current.slice(0, at), a, ...current.slice(at)], `bring back ${a.label}`)); });
            }}><Icon name="trash" size={15} /></button>} />
        ))}
        {undo.line}
      </Group>
      <Group title="Add a quick action">
        <form className="set-row" style={{ flexDirection: 'column', alignItems: 'stretch', gap: 8 }} onSubmit={(e) => {
          e.preventDefault();
          if (saving || list === null) return;
          const added = { id: `qa-${Date.now().toString(36)}`, label: label.trim(), prompt: prompt.trim() };
          // The typed text stays until the desktop has saved it, so a failed save loses nothing.
          void save((current) => [...current, added], `add ${added.label}`).then((ok) => { if (ok) { setLabel(''); setPrompt(''); } });
        }}>
          <label htmlFor="qa-label" className="set-desc">Name</label>
          <input id="qa-label" value={label} onChange={(e) => setLabel(e.target.value)} placeholder="Review this change" />
          <label htmlFor="qa-prompt" className="set-desc">Message</label>
          <textarea id="qa-prompt" rows={3} value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder="Review the last change for bugs and explain any you find." />
          <button type="submit" className="btn primary" style={{ alignSelf: 'flex-end' }} disabled={!label.trim() || !prompt.trim() || saving || list === null}>{saving ? 'Saving...' : 'Add quick action'}</button>
        </form>
      </Group>
      {error && <p className="error" role="alert">{error}</p>}
    </>
  );
}

type Device = { id: string; label?: string; name?: string; kind?: string; last_seen_at?: string | null };

type DevicesView = { account_access: boolean; devices: Device[]; waiting?: { id: string; name: string; code: string }[]; unchecked?: boolean };

function Devices({ api, source, onOpenAccount }: { api: DesktopApi; source: Source; onOpenAccount: () => void }) {
  const d = useSetting<DevicesView>(api, 'remote/devices');
  // A phone that pairs, connects or is removed (here, on the phone or on the account) shows at once.
  useDataChanged(source, ['devices'], () => d.reload());
  const account = useSetting<{ paired: boolean }>(api, 'auth/session');
  // The one Remote switch; the title-bar cloud and the tray show and change the same setting.
  const toggle = useSetting<RemoteToggleState>(api, 'remote/toggle');
  const setToggle = (patch: { enabled?: boolean; auto_on_lock?: boolean; share_all?: boolean }) => toggle.save(async () => {
    toggle.setValue(await api.post<RemoteToggleState>('remote/toggle', patch));
    d.reload();
  });
  useDataChanged(source, ['devices'], () => toggle.reload());
  const [removing, setRemoving] = useState('');
  // The answer is the list after the change: show it at once, before the confirming reload.
  const act = (body: Record<string, unknown>) => d.save(async () => d.setValue(await api.post<DevicesView>('remote/devices', body)));
  const remove = (id: string) => { setRemoving(id); void act({ type: 'remove_device', device_id: id }).finally(() => setRemoving('')); };
  useEffect(() => onDesktopAccountChanged(() => {
    account.reload();
    d.reload();
    toggle.reload();
  }), [account.reload, d.reload, toggle.reload]);
  if (d.value === null) return <LoadingState loading={!d.error} error={d.loadReason} what="device settings" onRetry={d.reload} skeleton={<SkSettings rows={3} />} />;
  return (
    <>
      {account.value && !account.value.paired && (
        <section className="notice" role="status" aria-label="Account status">
          <div className="grow">
            <b>This desktop is signed out</b>
            <div className="set-desc">Phone Remote needs an account. Signing in does not turn it on: you choose that here afterwards.</div>
          </div>
          <button type="button" className="btn primary" onClick={onOpenAccount}>Sign in</button>
        </section>
      )}
      <Group>
        <Row title={REMOTE_SWITCH} desc={account.value?.paired ? 'When on, devices signed in to your account can open chats on this computer. Signing in does not turn this on.' : 'Sign in under Account first.'}>
          <Switch label={REMOTE_SWITCH} disabled={!account.value?.paired || toggle.value === null} on={Boolean(toggle.value?.enabled)} onChange={(enabled) => setToggle({ enabled })} />
        </Row>
        <Row title={REMOTE_ON_LOCK} desc="While the switch is off, phones can reach this desktop whenever its screen is locked.">
          <Switch label={REMOTE_ON_LOCK} disabled={!account.value?.paired || toggle.value === null} on={Boolean(toggle.value?.auto_on_lock)} onChange={(auto_on_lock) => setToggle({ auto_on_lock })} />
        </Row>
        <Row title={PHONE_CHATS} desc={phoneChatsText(toggle.value?.share_all)}>
          <Select aria-label={PHONE_CHATS} disabled={!account.value?.paired || toggle.value === null} value={toggle.value?.share_all ? 'all' : 'picked'} onValueChange={(next) => setToggle({ share_all: next === 'all' })}>
            <SelectOption value="picked">Only ones I pick</SelectOption>
            <SelectOption value="all">All my chats</SelectOption>
          </Select>
        </Row>
        {toggle.error && <p className="error" role="alert">{toggle.error}</p>}
      </Group>
      <WaitingHere waiting={d.value?.waiting} unchecked={d.value?.unchecked} busy={removing !== ''} onAct={(body) => { setRemoving(String(body.device_id)); void act(body).finally(() => setRemoving('')); }} />
      <Group title="Signed-in devices">
        {(d.value?.devices || []).length === 0 && <EmptyState title="No other devices yet" reason="Sign in on your phone with the same account." />}
        {(d.value?.devices || []).map((dev) => (
          <ListRow key={dev.id} title={dev.label || dev.name || 'Device'} meta={dev.last_seen_at ? `Last seen ${new Date(dev.last_seen_at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })}` : undefined}
            trail={<AskButton className="icon-btn danger" tip="Remove" aria-label={`Remove ${dev.label || dev.name || 'device'}`} disabled={removing !== ''} title={`Remove ${dev.label || dev.name || 'this device'}?`} body="It is disconnected from this computer now. If it is still signed in to your account it connects again on its own: to keep it out, sign out on that device first." action="Remove" onConfirm={() => remove(dev.id)}><Icon name="trash" size={15} /></AskButton>} />
        ))}
      </Group>
      {(d.value?.devices || []).length > 0 && <p className="set-desc">A phone or browser that is still signed in to your account reconnects on its own. To keep it out, sign out on that device first.</p>}
      {d.error && <p className="error" role="alert">{d.error}</p>}
      <LostDevice source={source} />
    </>
  );
}

function Account({ api }: { api: DesktopApi }) {
  const session = useSetting<{ paired: boolean; email: string | null; ended?: boolean }>(api, 'auth/session');
  const features = useSetting<Record<string, boolean>>(api, 'settings/features');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [note, setNote] = useState('');
  useEffect(() => onDesktopAccountChanged(session.reload), [session.reload]);
  const setFeature = (key: string, on: boolean) => features.change({ [key]: on });
  if (session.value === null) return <LoadingState loading={!session.error} error={session.loadReason} what="remote access settings" onRetry={session.reload} skeleton={<SkSettings rows={2} />} />;

  const github = async () => {
    setNote('');
    try {
      const { url } = await api.post<{ url: string }>('auth/oauth/start', { provider: 'github' });
      // External on purpose: GitHub sign-in must run in the person's own browser, where they are signed in.
      window.open(url, '_blank', 'noopener');
      setNote('Finish signing in with GitHub in your browser.');
      const until = Date.now() + 10 * 60000;
      while (Date.now() < until) {
        await new Promise((r) => setTimeout(r, 3000));
        const s = await api.get<{ paired: boolean }>('auth/session').catch(() => null);
        if (s?.paired) { setNote(''); session.reload(); notifyDesktopAccountChanged(); return; }
      }
      setNote('GitHub sign-in timed out. Try again or sign in with email below.');
    } catch {
      setNote('Could not start GitHub sign-in. Check your connection or sign in with email below.');
    }
  };

  if (session.value?.paired) {
    return (
      <>
        <Group>
          <Row title={session.value.email || 'Signed in'} desc="Your account on this desktop." >
            <AskButton className="btn outline" title="Sign out on this computer?" body="Your phone and browser can no longer reach it, and widgets stop filling. Your chats and settings stay here." action="Sign out" onConfirm={() => session.save(() => api.del('auth/session').then(() => notifyDesktopAccountChanged()))}>Sign out</AskButton>
          </Row>
        </Group>
        <Group title="What this desktop shares">
          <Row title="Publish usage to your account" desc="Lets your phone show limits, spend and activity. Chat text is never sent.">
            <Switch label="Publish usage to your account" on={Boolean(features.value?.account_sync_enabled)} onChange={(on) => setFeature('account_sync_enabled', on)} />
          </Row>
          <Row title="Back up usage history" desc="Restore your history on a new computer.">
            <Switch label="Back up usage history" on={Boolean(features.value?.usage_history_sync_enabled)} onChange={(on) => setFeature('usage_history_sync_enabled', on)} />
          </Row>
          <Row title="Keep this computer awake for your phone" desc="Stops the computer from sleeping while Noyce runs, so your phone can always reach it. Uses more battery on a laptop.">
            <Switch label="Keep this computer awake for your phone" on={Boolean(features.value?.keep_awake_for_remote)} onChange={(on) => setFeature('keep_awake_for_remote', on)} />
          </Row>
        </Group>
      </>
    );
  }
  return (
    <>
      <section className="notice" role="status" aria-label="Account status">
        <div className="grow">
          <b>This desktop is signed out</b>
          {session.value.ended && <div className="set-desc">Nobody signed it out here: that was done from another device, or its sign-in ran out.</div>}
          <div className="set-desc">Signing in shares nothing by itself. Afterwards, choose what this desktop shares here, and turn on phone access in Devices and phone.</div>
        </div>
      </section>
      <Group>
        <Row title="Continue with GitHub" desc="Opens your browser, then comes back here.">
          <button type="button" className="btn primary" onClick={() => void github()}>Continue with GitHub</button>
        </Row>
      </Group>
      <Group title="Or use email">
        <form className="set-form" onSubmit={(e) => {
          e.preventDefault();
          session.save(() => api.post('auth/signin', { email: email.trim(), password }).then(() => {
            setPassword('');
            notifyDesktopAccountChanged();
          }, (e: unknown) => {
            throw new Error(signInFailure(e));
          }));
        }}>
          <label htmlFor="acc-email">Email</label>
          <input id="acc-email" type="email" autoComplete="username" required value={email} onChange={(e) => setEmail(e.target.value)} />
          <label htmlFor="acc-password">Password</label>
          <PasswordInput id="acc-password" autoComplete="current-password" required value={password} onChange={(e) => setPassword(e.target.value)} />
          <button type="submit" className="btn primary lg">Sign in</button>
        </form>
      </Group>
      {(note || session.error) && <p className={session.error ? 'error' : 'set-desc'}>{session.error || note}</p>}
    </>
  );
}

type User = { openai_plan_usd: number | null; claude_plan_usd: number | null; google_plan_usd: number | null; [k: string]: unknown };

function Advanced({ api }: { api: DesktopApi }) {
  const user = useSetting<User>(api, 'user');
  const [busy, setBusy] = useState('');
  const [planError, setPlanError] = useState('');
  const plan = (key: 'claude_plan_usd' | 'openai_plan_usd' | 'google_plan_usd', label: string) => (
    <Row title={label} desc="Monthly price you pay, used for subscription value.">
      <span className="money-input">$<input aria-label={`${label} monthly price`} type="number" min="0" step="1" value={user.value?.[key] ?? ''} onChange={(e) => user.setValue(user.value ? { ...user.value, [key]: e.target.value.trim() === '' ? null : Number(e.target.value) } : user.value)} onBlur={() => {
        const v = user.value?.[key];
        if (v != null && (!Number.isFinite(v) || v < 0)) { setPlanError(`${label} price must be a number, zero or more. It was not saved; enter a price like 20, or clear the field.`); user.reload(); return; }
        setPlanError('');
        if (user.value) user.save(() => api.post('user', { ...user.value, updated_at: new Date().toISOString() }));
      }} /></span>
    </Row>
  );
  if (user.value === null) return <LoadingState loading={!user.error} error={user.loadReason} what="advanced settings" onRetry={user.reload} skeleton={<SkSettings rows={3} />} />;
  return (
    <>
      <Group title="Data">
        <Row title="Export usage" desc="All recorded usage as CSV.">
          <button type="button" className="btn outline" onClick={async () => {
            setBusy('export');
            try {
              const blob = await api.file('export?format=csv');
              const a = document.createElement('a');
              a.href = URL.createObjectURL(blob);
              a.download = 'noyce-usage.csv';
              a.click();
              URL.revokeObjectURL(a.href);
            } finally { setBusy(''); }
          }}>{busy === 'export' ? 'Exporting...' : 'Export'}</button>
        </Row>
      </Group>
      <AdvancedArea>
        <Group title="Plans">
          {(planError || user.error) && <p className="error small" role="alert">{planError || user.error}</p>}
          {plan('claude_plan_usd', 'Claude plan')}
          {plan('openai_plan_usd', 'ChatGPT plan')}
          {plan('google_plan_usd', 'Google AI plan')}
        </Group>
        <ModelPrices api={api} />
        <ChatAttachments api={api} />
        <Group title="Diagnostics">
          <Row title="Re-read agent logs" desc="Use if numbers look stale.">
            <button type="button" className="btn outline" disabled={busy === 'reconcile'} onClick={() => { setBusy('reconcile'); api.post('reconcile').finally(() => setBusy('')); }}>{busy === 'reconcile' ? 'Reading...' : 'Re-read'}</button>
          </Row>
        </Group>
      </AdvancedArea>
    </>
  );
}

interface PriceSettings {
  updated: string;
  enabled: boolean;
  allowed: boolean;
}

/** The public list of model prices behind every cost in Insights. */
function ModelPrices({ api }: { api: DesktopApi }) {
  const list = useSetting<PriceSettings>(api, 'settings/prices');
  const [busy, setBusy] = useState(false);
  if (list.value === null) return <LoadingState loading={!list.error} error={list.loadReason} what="model prices" onRetry={list.reload} skeleton={<SkSettings rows={2} />} />;
  const { updated, enabled, allowed } = list.value;
  const day = new Date(updated).toLocaleDateString(undefined, { day: 'numeric', month: 'long', year: 'numeric' });
  return (
    <Group title="Model prices">
      {list.error && <p className="error small" role="alert">{list.error}</p>}
      <Row title="Price list" desc={`Last changed on ${day}. Each turn keeps the price of the day it ran.`}>
        <button type="button" className="btn outline" disabled={busy} onClick={async () => {
          setBusy(true);
          await list.save(() => api.post('pricing/refresh'));
          setBusy(false);
        }}>{busy ? 'Checking...' : 'Check now'}</button>
      </Row>
      <Row title="Update prices every day" desc={allowed ? 'Downloads the public list. Nothing about you or your usage is sent.' : 'Turned off by NOYCE_AUTO_UPDATE=0 on this computer.'}>
        <Switch label="Update prices every day" on={enabled} disabled={!allowed} onChange={(on) => list.save(() => api.post('settings/prices', { enabled: on }))} />
      </Row>
    </Group>
  );
}

type LegacyFolder = { path: string; bytes: number; files: number };
type LegacyAction = { kind: 'move' | 'delete'; folder: LegacyFolder };

const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() || path;
const fileCount = (n: number) => `${n} ${n === 1 ? 'file' : 'files'}`;

/**
 * Where chat attachments live, and project folders that still hold attachments older builds
 * saved in `.noyce/attachments`. Nothing is moved or deleted without an explicit confirm.
 */
function ChatAttachments({ api }: { api: DesktopApi }) {
  const [list, setList] = useState<{ folders: LegacyFolder[]; data_folder: string } | null>(null);
  const [loadError, setLoadError] = useState('');
  const [asking, setAsking] = useState<LegacyAction | null>(null);
  const [working, setWorking] = useState('');
  const [error, setError] = useState('');
  const toast = useTransientNotice();
  const [, setDone] = toast;
  const load = useCallback(() => {
    setLoadError('');
    api.get<{ folders: LegacyFolder[]; data_folder: string }>('attachments/project-folders')
      .then(setList)
      .catch((e: unknown) => setLoadError(`Could not check your project folders for older attachments: ${reason(e, 'the desktop did not answer')}. Check that Noyce is running, then select Retry.`));
  }, [api]);
  useEffect(load, [load]);
  const run = async ({ kind, folder }: LegacyAction) => {
    setAsking(null);
    setError('');
    setDone('');
    setWorking(folder.path);
    try {
      const r = await api.post<{ outcome?: { done: number; skipped: number } }>(`attachments/project-folders/${kind}`, { path: folder.path });
      const n = r.outcome?.done ?? folder.files;
      const left = r.outcome?.skipped ? ` ${fileCount(r.outcome.skipped)} that are links or folders were left in place.` : '';
      setDone(`${kind === 'move' ? 'Moved' : 'Deleted'} ${fileCount(n)} from ${folderName(folder.path)}.${left}`);
    } catch (e) {
      setError(`Could not ${kind} the attachments in ${folderName(folder.path)}: ${reason(e, 'the desktop did not answer')}.`);
    } finally {
      setWorking('');
      load();
    }
  };
  const where = list?.data_folder ? ` (${list.data_folder})` : '';
  return (
    <Group title="Chat attachments">
      <Row title="Kept outside your projects" desc={`Files you attach to a chat are saved in Noyce's own folder${where}, never in the project, so they cannot end up in a commit. They are deleted with their chat, or 30 days after you attach them.`} />
      {!list && !loadError && <SkRows n={2} icon={false} />}
      {loadError && (
        <div className="set-row">
          <p className="error small grow" role="alert">{loadError}</p>
          <button type="button" className="btn outline" onClick={load}>Retry</button>
        </div>
      )}
      {list && list.folders.length === 0 && <Row title="No older attachments in your projects" desc="Earlier versions of Noyce saved attachments in a project's .noyce/attachments folder. None of your projects have any left." />}
      {list && list.folders.length > 0 && <Row title="Older attachments in your projects" desc="Earlier versions of Noyce saved attachments inside these project folders, in .noyce/attachments. Git may show them as new files. Move them to Noyce's folder, or delete them." />}
      {list?.folders.map((f) => (
        <Row key={f.path} title={folderName(f.path)} desc={`${f.path} · ${fileCount(f.files)}, ${bytes(f.bytes)}`}>
          <div className="row-actions">
            <button type="button" className="btn outline" disabled={Boolean(working)} onClick={() => setAsking({ kind: 'move', folder: f })}>{working === f.path ? 'Working...' : 'Move to Noyce'}</button>
            <button type="button" className="icon-btn danger" aria-label={`Delete the attachments in ${folderName(f.path)}`} title="Delete" disabled={Boolean(working)} onClick={() => setAsking({ kind: 'delete', folder: f })}><Icon name="trash" size={15} /></button>
          </div>
        </Row>
      ))}
      <Toast of={toast} />
      {error && (
        <div className="set-row">
          <p className="error small grow" role="alert">{error}</p>
          <button type="button" className="btn outline" onClick={load}>Refresh list</button>
        </div>
      )}
      {asking && (asking.kind === 'move' ? (
        <Confirm
          tone="primary"
          title={`Move attachments out of ${folderName(asking.folder.path)}?`}
          body={`${fileCount(asking.folder.files)} (${bytes(asking.folder.bytes)}) in ${asking.folder.path}, in .noyce/attachments, move to Noyce's own folder and leave the project. Chats that show them still open them. Like new attachments, they are deleted after 30 days.`}
          action="Move files"
          onConfirm={() => run(asking)}
          onCancel={() => setAsking(null)}
        />
      ) : (
        <Confirm
          title={`Delete attachments in ${folderName(asking.folder.path)}?`}
          body={`${fileCount(asking.folder.files)} (${bytes(asking.folder.bytes)}) in ${asking.folder.path}, in .noyce/attachments, are deleted for good. Chats that showed them can no longer open them. This cannot be undone.`}
          action="Delete files"
          onConfirm={() => run(asking)}
          onCancel={() => setAsking(null)}
        />
      ))}
    </Group>
  );
}

/** Text with `backticked` commands shown as code. */
function CodeText({ text }: { text: string }) {
  return <>{codeSegments(text).map((part, i) => (part.code ? <code key={i}>{part.text}</code> : <span key={i}>{part.text}</span>))}</>;
}

function Diagnostics({ api }: { api: DesktopApi }) {
  const doctor = useSetting<{ checked_at?: string; checks: { id: string; label: string; status: string; summary?: string; fix?: string | null }[] }>(api, 'doctor');
  const evals = useSetting<{ updated_at?: string; summary?: { passed_cases?: number; total_cases?: number; mean_score_pct?: number } }>(api, 'evals/handoff');
  const [running, setRunning] = useState(false);
  const runEvals = () => { setRunning(true); void evals.save(() => api.post('evals/handoff', {})).finally(() => setRunning(false)); };
  if (doctor.value === null) return <LoadingState loading={!doctor.error} error={doctor.loadReason} what="diagnostics" onRetry={doctor.reload} skeleton={<SkSettings rows={4} />} />;
  return (
    <>
      <Group title="Checks">
        {(doctor.value?.checks || []).map((c, i) => ({ c, i })).sort((a, b) => checkRank(a.c.status) - checkRank(b.c.status) || a.i - b.i).map(({ c }) => {
          const st = checkStatus(c.status);
          return (
            <Row key={c.id} title={c.label} desc={<>
              {c.summary && <span className="desc-line">{c.summary}</span>}
              {c.fix && st.tone !== 'ok' && <span className="check-fix"><b>To fix:</b> <CodeText text={c.fix} /></span>}
            </>}>
              <span className={`status check-status ${st.tone}`}><Icon name={st.icon} size={14} />{st.label}</span>
            </Row>
          );
        })}
        <Row title="Run the checks again" desc={doctor.value?.checked_at ? `Last checked ${new Date(doctor.value.checked_at).toLocaleString()}. After you fix something, check again to see the result.` : 'After you fix something, check again to see the result.'}>
          <button type="button" className="btn outline" onClick={doctor.reload}>Check again</button>
        </Row>
        {doctor.error && <p className="error small" role="alert">{doctor.error} Select Check again to retry.</p>}
      </Group>
      <Group title="Handoff quality">
        <Row title="Handoff evals"
          desc={evals.value?.summary
            ? `${evals.value.summary.passed_cases ?? 0} of ${evals.value.summary.total_cases ?? 0} sample handoffs kept their context${evals.value.summary.mean_score_pct != null ? `, average score ${evals.value.summary.mean_score_pct}%` : ''}.${evals.value.updated_at ? ` Last run ${new Date(evals.value.updated_at).toLocaleString()}.` : ''} Runs sample cases on this computer; it starts no agent and uses no quota.`
            : 'Checks how well context carries over when a chat moves to another agent. Runs sample cases on this computer; it starts no agent and uses no quota.'}>
          <button type="button" className="btn outline" disabled={running} onClick={runEvals}>{running ? 'Running...' : 'Run evals'}</button>
        </Row>
        {evals.error && <p className="error" role="alert">{evals.error} Select Run evals to try again.</p>}
      </Group>
    </>
  );
}

function RemoteAbout() {
  const shell = useShellUpdate();
  const shown = shell && describeShellUpdate(shell);
  const [summary, setSummary] = useState(() => remoteTiming.summary());
  const [autoUpdate, setAutoUpdate] = useState(() => {
    try { return localStorage.getItem('noyce_phone_auto_update') !== '0'; } catch { return true; }
  });
  const toggleAutoUpdate = (on: boolean) => {
    setAutoUpdate(on);
    try { localStorage.setItem('noyce_phone_auto_update', on ? '1' : '0'); } catch { /* ignore */ }
  };
  const fmt = (ms: number | null) => (ms === null ? 'Waiting...' : `${ms} ms`);
  return (
    <>
      <Group title="App updates">
        {shell && <Row title={`Noyce for Android ${shell.current}`} desc={<>{shown!.text}{shown!.error && <span className="desc-line error" role="alert">{shown!.error}</span>}</>}>
          {shown!.action && <button type="button" className={`btn ${shown!.action.run === 'check' ? 'outline' : 'primary'}`} onClick={() => runShellUpdate(shown!.action!.run)}>{shown!.action.label}</button>}
        </Row>}
        <Row title="Update automatically" desc="Looks for a new version on noyce.dev when you open Noyce, checks its signature and downloads it. New screens show the next time you open Noyce.">
          <Switch label="Update automatically" on={autoUpdate} onChange={toggleAutoUpdate} />
        </Row>
      </Group>
      <Group title="Remote timing">
        <Row title="First paint" desc={fmt(summary.firstPaintMs)} />
        <Row title="Socket open" desc={fmt(summary.socketOpenMs)} />
        <Row title="Link ready" desc={fmt(summary.readyMs)} />
        <Row title="First data" desc={fmt(summary.firstDataMs)} />
        <Row title="Refresh view" desc="Stored in memory on this device only. Nothing is sent anywhere.">
          <button type="button" className="icon-btn" aria-label="Refresh" title="Refresh" onClick={() => setSummary(remoteTiming.summary())}><Icon name="refresh" /></button>
        </Row>
      </Group>
      <Group title="Request round trip (last 100)">
        {summary.byType.length === 0 ? (
          <Row title="No requests recorded yet" desc="Open a chat or refresh a list, then select Refresh." />
        ) : summary.byType.map((row) => (
          <Row key={row.type} title={row.type} desc={`${row.count} ${row.count === 1 ? 'request' : 'requests'} · p50 ${row.p50Ms} ms · p95 ${row.p95Ms} ms`} />
        ))}
      </Group>
    </>
  );
}

const ABOUT_LINKS: [string, string][] = [
  ['Release notes', 'https://github.com/NoyceDev/noyce/releases'],
  ['Docs', 'https://github.com/NoyceDev/noyce/tree/main/docs'],
  ['Licence', 'https://github.com/NoyceDev/noyce/blob/main/LICENSE'],
  ['Source', 'https://github.com/NoyceDev/noyce'],
];

function About({ api }: { api: DesktopApi }) {
  const [working, setWorking] = useState<'' | 'back' | 'run'>('');
  const [problem, setProblem] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;
  const u = useSetting<UpdateStatus>(api, 'update/status');
  const kept = useChatCopies(api);
  const [askBack, setAskBack] = useState(false);
  const bridge = (window as { noyceDesktop?: { restartToUpdate?: () => void } }).noyceDesktop;
  const [checking, setChecking] = useState(false);
  const checkNow = async () => {
    setChecking(true);
    await u.save(() => api.post('update/check'));
    setChecking(false);
  };
  if (u.value === null) return <LoadingState loading={!u.error} error={u.loadReason} what="update status" onRetry={u.reload} skeleton={<SkSettings rows={2} />} />;
  const status = u.value;
  const shown = describeUpdate(status, Boolean(bridge?.restartToUpdate));
  const auto = autoUpdateCopy(status.method);
  // Going back downloads the earlier version; running the package manager takes as long as it takes.
  const work = async (what: 'back' | 'run', copy: string | null = null) => {
    setWorking(what);
    setProblem(''); say('');
    try {
      const done = await api.post<UpdateStatus & { updated?: string }>(`update/${what}`, copy ? { copy } : {}, 20 * 60_000);
      if (what === 'back') u.setValue(done); else say(done.updated || 'Noyce is updated.');
    } catch (e) {
      setProblem(e instanceof Error ? e.message : 'Noyce did not answer. Try again.');
    } finally { setWorking(''); }
  };
  const fits = findCopy(kept.status, kept.status?.back ?? null);
  const checkButton = <button type="button" className="btn outline" disabled={checking} onClick={() => void checkNow()}>{checking ? 'Checking...' : 'Check now'}</button>;
  return (
    <Group>
      <Row title={`Noyce ${status.current_version || ''}`} desc={checking ? 'Checking for a new version...' : <>
        <span className={`desc-line${shown.error ? ' error' : ''}`} role={shown.error ? 'alert' : undefined}>{shown.text}</span>
        {shown.action.kind === 'command' && (
          <span className="setup-cmd"><span className="setup-cmd-line"><code>{shown.action.command}</code><CopyButton text={shown.action.command} label="Copy update command" /></span></span>
        )}
      </>}>
        {shown.action.kind === 'restart' ? (
          <button type="button" className="btn primary" onClick={() => bridge?.restartToUpdate?.()}>{shown.action.label}</button>
        ) : shown.action.kind === 'install' ? (
          <button type="button" className="btn outline" onClick={() => u.save(async () => u.setValue(await api.post<UpdateStatus>('update/allow')))}>{shown.action.label}</button>
        ) : shown.action.kind === 'command' && shown.action.run ? (
          <span className="row-actions">
            <button type="button" className="btn primary" disabled={working !== ''} onClick={() => void work('run')}>{working === 'run' ? 'Updating...' : 'Update now'}</button>
            {checkButton}
          </span>
        ) : shown.action.kind === 'link' ? (
          <span className="row-actions">
            {/* External: a download page, which must open in the system browser. */}
            <a className="btn primary" data-external href={shown.action.href} target="_blank" rel="noopener noreferrer" aria-label="Open the downloads page, opens in your browser">Open downloads page <Icon name="external" size={14} /></a>
            {checkButton}
          </span>
        ) : checkButton}
      </Row>
      {u.error && <p className="error" role="alert">Could not check for updates: {u.error.replace(/\.$/, '')}. Check that Noyce is still running, then select Check now again.</p>}
      {problem && <p className="error" role="alert">{problem}</p>}
      <Toast of={toast} />
      {status.back_to && status.state !== 'ready' && (
        <Row title={`Go back to Noyce ${status.back_to}`} desc="If something stopped working in this version. Your chats and settings stay, and Noyce waits for the next version before it updates again.">
          <button type="button" className="btn outline" disabled={working !== ''} onClick={() => (fits ? setAskBack(true) : void work('back'))}>{working === 'back' ? 'Downloading...' : 'Go back'}</button>
          {askBack && fits && <GoBackConfirm version={status.back_to} copy={fits} onCancel={() => setAskBack(false)} onConfirm={(copy) => { setAskBack(false); void work('back', copy); }} />}
        </Row>
      )}
      <Row title={auto.title} desc={auto.desc}>
        <Switch label={auto.title} on={Boolean(status.auto_update_enabled)} onChange={(on) => u.save(() => api.post('settings/update', { enabled: on }))} />
      </Row>
      <ChatCopiesRows api={api} />
      <Row title="Links" desc="Release notes, documentation, the licence and the source code.">
        <span className="row-actions about-links">
          {ABOUT_LINKS.map(([label, href]) => <a key={label} className="btn outline" data-external href={href} target="_blank" rel="noopener noreferrer" aria-label={`${label}, opens in your browser`}>{label}</a>)}
        </span>
      </Row>
    </Group>
  );
}

/** Bitbucket API token scopes Noyce uses, named as Atlassian's token screen shows them. */
const BITBUCKET_SCOPES = 'read:repository:bitbucket, read:pullrequest:bitbucket, write:pullrequest:bitbucket, read:pipeline:bitbucket, read:user:bitbucket and read:workspace:bitbucket';

interface BitbucketStatus {
  configured: boolean;
  workspace: string;
  username: string;
}

function BitbucketSettings({ api }: { api: DesktopApi }) {
  const { value, error: loadError, reload } = useSetting<BitbucketStatus>(api, 'settings/bitbucket');
  const [workspace, setWorkspace] = useState('');
  const [username, setUsername] = useState('');
  const [token, setToken] = useState('');
  const [busy, setBusy] = useState(false);
  const toast = useTransientNotice();
  const [, setNotice] = toast;
  const [err, setErr] = useState('');

  useEffect(() => {
    if (value) {
      setWorkspace(value.workspace || '');
      setUsername(value.username || '');
    }
  }, [value]);

  if (!value && !loadError) return <SkSettings rows={3} />;

  const saveCredentials = async () => {
    setBusy(true);
    setErr('');
    setNotice('');
    try {
      await api.post('settings/bitbucket', {
        workspace: workspace.trim(),
        username: username.trim(),
        token,
      });
      setToken('');
      setNotice('Bitbucket credentials saved in owner-private local storage.');
      reload();
    } catch (e) {
      setErr(explainServiceError(e, 'Bitbucket', 'Could not save Bitbucket credentials.').text);
    } finally {
      setBusy(false);
    }
  };

  const testConnection = async () => {
    setBusy(true);
    setErr('');
    setNotice('');
    try {
      const res = await api.post<{ ok: boolean; message?: string }>('settings/bitbucket/test', {
        workspace: workspace.trim(),
        username: username.trim(),
        token,
      });
      setNotice(res.message || 'Connected to Bitbucket Cloud.');
    } catch (e) {
      setErr(explainServiceError(e, 'Bitbucket', 'Could not connect to Bitbucket Cloud.').text);
    } finally {
      setBusy(false);
    }
  };

  const clearCredentials = async () => {
    setBusy(true);
    setErr('');
    setNotice('');
    try {
      await api.post('settings/bitbucket', { clear: true });
      setWorkspace('');
      setUsername('');
      setToken('');
      setNotice('Bitbucket credentials removed.');
      reload();
    } catch (e) {
      setErr(explainServiceError(e, 'Bitbucket', 'Could not remove Bitbucket credentials.').text);
    } finally {
      setBusy(false);
    }
  };

  const canTest = Boolean((username.trim() && token.trim()) || value?.configured);
  // A saved token is kept when only the workspace changes; another account needs its own token.
  const sameAccount = Boolean(value?.configured) && username.trim().toLowerCase() === (value?.username || '').toLowerCase();
  const canSave = Boolean(username.trim()) && (Boolean(token.trim()) || (sameAccount && workspace.trim() !== (value?.workspace || '')));

  return (
    <Group title="Bitbucket Cloud connection">
      <Row
        title="Workspace"
        desc="Optional default Bitbucket workspace slug (for example, acme). Repository remotes override this automatically."
      >
        <input
          id="bitbucket-workspace"
          aria-label="Bitbucket workspace"
          type="text"
          value={workspace}
          onChange={(e) => setWorkspace(e.target.value)}
          placeholder="my-workspace"
          style={{ width: '100%', maxWidth: 260 }}
        />
      </Row>
      <Row
        title="Atlassian account email"
        desc="The email of the Atlassian account that created the API token, not your Bitbucket username."
      >
        <input
          id="bitbucket-username"
          aria-label="Bitbucket Atlassian account email"
          type="text"
          value={username}
          onChange={(e) => setUsername(e.target.value)}
          placeholder="you@example.com"
          autoComplete="username"
          style={{ width: '100%', maxWidth: 260 }}
        />
      </Row>
      <Row
        title="API token"
        desc={
          value?.configured
            ? `Saved in an owner-only file on this computer. Enter a new API token to replace it, or leave it empty to change only the workspace. Scopes needed: ${BITBUCKET_SCOPES}.`
            : `Saved in an owner-only file on this computer and never logged. In your Atlassian account, use Create API token with scopes, choose Bitbucket and select ${BITBUCKET_SCOPES}.`
        }
      >
        <div style={{ width: '100%', maxWidth: 260 }}>
          <PasswordInput
            id="bitbucket-token"
            aria-label="Bitbucket API token"
            value={token}
            onChange={(e) => setToken(e.target.value)}
            placeholder={value?.configured ? 'Saved (enter to replace)' : 'Paste Bitbucket API token'}
            autoComplete="off"
          />
        </div>
      </Row>
      <div className="set-row">
        <div className="row-actions" style={{ flexWrap: 'wrap', gap: 8 }}>
          <button
            type="button"
            className="btn primary sm"
            disabled={busy || !canSave}
            aria-describedby={value?.configured && !sameAccount && !token.trim() ? 'bitbucket-token-hint' : undefined}
            onClick={() => void saveCredentials()}
          >
            {busy ? 'Working...' : token.trim() || !value?.configured ? 'Save credentials' : 'Save workspace'}
          </button>
          <button
            type="button"
            className="btn sm"
            disabled={busy || !canTest}
            onClick={() => void testConnection()}
          >
            Test connection
          </button>
          {value?.configured && (
            <AskButton className="icon-btn danger" aria-label="Remove credentials" tip="Remove credentials" disabled={busy} title="Remove the Bitbucket sign-in?" body="The saved API token is deleted from this computer. To connect again you need to paste it or make a new one." action="Remove" onConfirm={clearCredentials}>
              <Icon name="trash" size={15} />
            </AskButton>
          )}
        </div>
      </div>
      {value?.configured && username.trim() && !sameAccount && !token.trim() && (
        <div className="set-row">
          <p id="bitbucket-token-hint" className="small" role="status">
            This is a different account from the saved one. Paste an API token for it to save.
          </p>
        </div>
      )}
      <FormResult error={err || loadError} toast={toast} />
    </Group>
  );
}

/** The outcome of a form action. A failure is scrolled into view so it never hides below the phone tab bar. */
function FormResult({ error, toast }: { error?: string; toast: ReturnType<typeof useTransientNotice> }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => { if (error) ref.current?.scrollIntoView?.({ block: 'nearest', behavior: 'smooth' }); }, [error]);
  return (
    <>
      {error && <div className="set-row" ref={ref} style={{ scrollMarginBottom: 96 }}><p className="error small" role="alert">{error}</p></div>}
      <Toast of={toast} />
    </>
  );
}

function LinearSettings({ api, onKeyChanged }: { api: DesktopApi; onKeyChanged: (connected: boolean) => void }) {
  const setup = useSetting<LinearSetup>(api, 'bots/setup?slack=true');
  const [key, setKey] = useState('');
  const [busy, setBusy] = useState<'save' | 'test' | 'remove' | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [problem, setProblem] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;
  const setResult = ({ ok, message }: { ok: boolean; message: string }) => { setProblem(ok ? '' : message); say(ok ? message : ''); };
  const act = async (action: 'save' | 'test' | 'remove') => {
    if (!setup.value || busy) return;
    const { profile_id } = setup.value;
    setBusy(action);
    setProblem(''); say('');
    try {
      if (action === 'test') {
        const reply = await api.post<{ ok: boolean; message: string; recovery?: string }>('bots/test', { kind: 'linear', profile_id });
        setResult({ ok: reply.ok, message: [reply.message, reply.recovery].filter(Boolean).join(' ') });
      } else {
        const reply = await api.post<{ saved: boolean }>('bots/secret', { name: 'linear', profile_id, value: action === 'save' ? key.trim() : '' });
        setup.setValue({ ...setup.value, linear: { ...setup.value.linear, key_saved: reply.saved } });
        onKeyChanged(reply.saved || setup.value.linear.env_key);
        setKey('');
        setResult({ ok: true, message: reply.saved ? 'Key saved. Use Test connection to verify it.' : 'Saved key removed.' });
      }
    } catch (error) {
      setResult({ ok: false, message: reason(error, 'Noyce did not answer. Try again.') });
    } finally {
      setBusy(null);
    }
  };
  if (!setup.value) return <LoadingState loading={!setup.error} error={setup.loadReason} what="Linear settings" onRetry={setup.reload} skeleton={<SkSettings rows={1} />} />;
  const { key_saved: saved, env_key: environmentKey } = setup.value.linear;
  return <Group title="Linear connection">
    <div className="set-form">
      <p className="set-desc">Create a personal API key in Linear under Settings → Security and access. Read access is enough for Tasks. A bot that posts comments needs write access.</p>
      <label htmlFor="linear-api-key">Personal API key</label>
      <PasswordInput id="linear-api-key" autoComplete="off" value={key} disabled={Boolean(busy)} onChange={(event) => setKey(event.target.value)} />
      <p className="set-desc">{saved ? 'A key is saved for this profile.' : environmentKey ? 'Using LINEAR_API_KEY from the environment.' : 'No key is saved for this profile.'}</p>
      <div className="row-actions">
        <button type="button" className="btn primary" disabled={Boolean(busy) || !key.trim()} onClick={() => void act('save')}>{busy === 'save' ? 'Saving…' : 'Save key'}</button>
        <button type="button" className="btn outline" disabled={Boolean(busy) || !(saved || environmentKey) || Boolean(key.trim())} onClick={() => void act('test')}>{busy === 'test' ? 'Testing…' : 'Test connection'}</button>
        {saved && <button type="button" className="icon-btn danger" aria-label="Remove key" title="Remove key" disabled={Boolean(busy)} onClick={() => setConfirmRemove(true)}><Icon name="trash" size={15} /></button>}
      </div>
      {problem && <p role="alert" className="error">{problem}</p>}
      <Toast of={toast} />
      {confirmRemove && <Confirm title="Remove the saved Linear key?" body={environmentKey ? 'This profile will fall back to LINEAR_API_KEY from the environment.' : 'Linear Tasks and bots that use this profile will lose access until you save another key.'} action="Remove key" onCancel={() => setConfirmRemove(false)} onConfirm={() => { setConfirmRemove(false); void act('remove'); }} />}
    </div>
  </Group>;
}

/** GitHub reuses the person's GitHub CLI sign-in. */
function ConnectionNote({ name, how, used }: { name: string; how: ReactNode; used: string }) {
  return (
    <IntegrationCard title={`${name} connection`} intro={how}>
      <p className="set-desc">{used}</p>
    </IntegrationCard>
  );
}

interface GitLabStatus {
  configured: boolean;
  host: string;
}

function GitLabSettings({ api }: { api: DesktopApi }) {
  const { value, error: loadError, reload } = useSetting<GitLabStatus>(api, 'settings/gitlab');
  const [host, setHost] = useState('gitlab.com');
  const [token, setToken] = useState('');
  const [busy, setBusy] = useState(false);
  const toast = useTransientNotice();
  const [, setNotice] = toast;
  const [err, setErr] = useState('');

  useEffect(() => {
    if (value?.host) setHost(value.host);
  }, [value?.host]);

  if (!value && !loadError) return <SkSettings rows={3} />;

  const saveToken = async () => {
    setBusy(true);
    setErr('');
    setNotice('');
    try {
      await api.post('settings/gitlab', { host: host.trim() || 'gitlab.com', token });
      setToken('');
      setNotice('GitLab settings saved on this computer.');
      reload();
    } catch (e) {
      setErr(explainServiceError(e, 'GitLab', 'Could not save GitLab token.').text);
    } finally {
      setBusy(false);
    }
  };

  const testConnection = async () => {
    setBusy(true);
    setErr('');
    setNotice('');
    try {
      const res = await api.post<{ ok: boolean; message?: string }>('settings/gitlab/test', {
        host: host.trim() || 'gitlab.com',
        token,
      });
      setNotice(res.message || 'Connected to GitLab.');
    } catch (e) {
      setErr(explainServiceError(e, 'GitLab', 'Could not connect to GitLab.').text);
    } finally {
      setBusy(false);
    }
  };

  const clearToken = async () => {
    setBusy(true);
    setErr('');
    setNotice('');
    try {
      await api.post('settings/gitlab', { clear: true });
      setToken('');
      setHost('gitlab.com');
      setNotice('GitLab token removed.');
      reload();
    } catch (e) {
      setErr(explainServiceError(e, 'GitLab', 'Could not remove GitLab token.').text);
    } finally {
      setBusy(false);
    }
  };

  const hostChanged = Boolean(value?.configured) && gitlabApiBase(host) !== gitlabApiBase(value?.host || '');

  return (
    <>
      <IntegrationStatus connected={value ? Boolean(value.configured) : null} detail={value?.configured ? value.host : undefined} />
      <IntegrationCard title="GitLab connection" intro="Lets Noyce read and merge merge requests. Use gitlab.com or your self-hosted GitLab URL.">
        <Field label="GitLab host" htmlFor="gitlab-host" hint="For example gitlab.com or https://git.example.com.">
          <input id="gitlab-host" aria-label="GitLab host" type="text" value={host} onChange={(e) => setHost(e.target.value)} placeholder="gitlab.com" />
        </Field>
        <Field
          label="Personal access token"
          htmlFor="gitlab-token"
          hint={value?.configured
            ? `${TOKEN_STORAGE} Enter a new token to replace it. If you change the host, paste a token for the new host too.`
            : `${TOKEN_STORAGE} Needs the api scope.`}
        >
          <PasswordInput
            id="gitlab-token"
            aria-label="GitLab personal access token"
            value={token}
            onChange={(e) => setToken(e.target.value)}
            placeholder={value?.configured ? 'Saved (enter to replace)' : 'glpat-...'}
            autoComplete="off"
          />
        </Field>
        <IntegrationActions>
          <button type="button" className="btn primary sm" disabled={busy || !token.trim()} onClick={() => void saveToken()}>
            {busy ? 'Working...' : 'Save token'}
          </button>
          <button type="button" className="btn sm" disabled={busy || (!token.trim() && (!value?.configured || hostChanged))} onClick={() => void testConnection()}>
            Test connection
          </button>
          {value?.configured && (
            <AskButton className="icon-btn danger" aria-label="Remove token" tip="Remove token" disabled={busy} title="Remove the GitLab token?" body="The saved token is deleted from this computer. To connect again you need to paste it or make a new one." action="Remove" onConfirm={clearToken}><Icon name="trash" size={15} /></AskButton>
          )}
        </IntegrationActions>
        {hostChanged && !token.trim() && (
          <p className="small" role="status">
            The host changed from {value?.host} to {host.trim()}. Paste a personal access token for the new host to save or test it. Noyce only sends a saved token to the host it was saved for.
          </p>
        )}
        <FormResult error={err || loadError} toast={toast} />
      </IntegrationCard>
    </>
  );
}

/** The GitLab API address for a host as typed, so `gitlab.com` and `https://gitlab.com/` match. */
function gitlabApiBase(raw: string): string {
  const host = (raw.trim() || 'gitlab.com').replace(/\/+$/, '').toLowerCase();
  return /^https?:\/\//.test(host) ? host : `https://${host}`;
}

function JiraSettings({ api, onOpenIssues }: { api: DesktopApi; onOpenIssues?: () => void }) {
  const undo = useUndo();
  const cfg = useSetting<JiraConfigPublic>(api, 'jira/config');
  const [siteUrl, setSiteUrl] = useState('');
  const [email, setEmail] = useState('');
  const [apiToken, setApiToken] = useState('');
  const [transitions, setTransitions] = useState<Record<string, JiraProjectTransitions>>({});
  const [projectKey, setProjectKey] = useState('');
  const [onPrOpen, setOnPrOpen] = useState('');
  const [onPrMerge, setOnPrMerge] = useState('');
  const [available, setAvailable] = useState<{ project: string; sample: string; status: string; list: JiraTransition[] } | null>(null);
  const [loadingTransitions, setLoadingTransitions] = useState(false);
  const [names, setNames] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<'' | 'test' | 'save' | 'disconnect'>('');
  const toast = useTransientNotice();
  const [, setNotice] = toast;
  const [err, setErr] = useState('');
  const [retry, setRetry] = useState<(() => void) | null>(null);
  const showErr = (text: string) => { setErr(text); setRetry(null); };
  const showFailure = (e: unknown, fallback: string, again: () => void) => {
    const explained = explainServiceError(e, 'Jira', fallback);
    setErr(explained.text);
    setRetry(explained.retryable ? () => again : null);
  };

  useEffect(() => {
    if (!cfg.value) return;
    setSiteUrl(cfg.value.site_url || '');
    setEmail(cfg.value.email || '');
    setTransitions(cfg.value.project_transitions || {});
  }, [cfg.value]);

  if (cfg.value === null && !cfg.error) return <SkSettings rows={4} />;

  const normSite = (raw: string) => raw.trim().replace(/\/+$/, '').toLowerCase();
  // A saved token stays with the site it was saved for, so a new site needs the token again.
  const siteChanged = Boolean(cfg.value?.has_token && cfg.value?.site_url) && normSite(siteUrl) !== normSite(cfg.value?.site_url || '');

  const saveConfig = async (nextTransitions: Record<string, JiraProjectTransitions> = transitions) => {
    showErr('');
    setNotice('');
    if (!isValidJiraSiteUrl(siteUrl)) {
      showErr('Enter a valid Jira Cloud site URL starting with https:// (for example, https://your-team.atlassian.net).');
      return;
    }
    if (!email.trim()) {
      showErr('Enter your Atlassian account email before saving.');
      return;
    }
    if (siteChanged && !apiToken.trim()) {
      showErr(`The site changed from ${cfg.value?.site_url} to ${siteUrl.trim()}. Paste an API token for the new site, then save. Noyce only sends a saved token to the site it was saved for.`);
      return;
    }
    setBusy('save');
    try {
      const updated = await api.put<JiraConfigPublic>('jira/config', {
        site_url: siteUrl.trim(),
        email: email.trim(),
        api_token: apiToken.trim() || undefined,
        project_transitions: nextTransitions,
      });
      setApiToken('');
      cfg.setValue(updated);
      setNotice('Jira settings saved.');
    } catch (e) {
      showFailure(e, 'Could not save Jira settings. Check your site URL and try again.', () => void saveConfig(nextTransitions));
    } finally {
      setBusy('');
    }
  };

  const testConnection = async () => {
    showErr('');
    setNotice('');
    if (!isValidJiraSiteUrl(siteUrl)) {
      showErr('Enter a valid Jira Cloud site URL starting with https:// before testing.');
      return;
    }
    if (!email.trim()) {
      showErr('Enter your Atlassian account email before testing.');
      return;
    }
    if (!apiToken.trim() && !cfg.value?.has_token) {
      showErr('Enter your Atlassian API token before testing.');
      return;
    }
    setBusy('test');
    try {
      const res = await api.post<JiraTestResult>('jira/test', {
        site_url: siteUrl.trim(),
        email: email.trim(),
        api_token: apiToken.trim() || undefined,
      });
      setNotice(`Connected to Jira as ${res.display_name}${res.email_address ? ` (${res.email_address})` : ''}.`);
    } catch (e) {
      showFailure(e, 'Could not connect to Jira. Verify your site URL, email, and API token.', () => void testConnection());
    } finally {
      setBusy('');
    }
  };

  const disconnect = async () => {
    showErr('');
    setNotice('');
    setBusy('disconnect');
    try {
      const cleared = await api.put<JiraConfigPublic>('jira/config', { clear: true });
      setSiteUrl('');
      setEmail('');
      setApiToken('');
      setTransitions({});
      cfg.setValue(cleared);
      setNotice('Disconnected from Jira and removed the saved API token.');
    } catch (e) {
      showFailure(e, 'Could not disconnect Jira. Try again.', () => void disconnect());
    } finally {
      setBusy('');
    }
  };

  const loadTransitions = async () => {
    showErr('');
    setNotice('');
    const key = projectKey.trim().toUpperCase();
    if (!isValidJiraProjectKey(key)) {
      showErr('Enter a Jira project key such as ENG: capital letters and digits, starting with a letter.');
      return;
    }
    if (!cfg.value?.has_token) {
      showErr('Connect Jira first: save your site URL, email and API token above, then load the transitions.');
      return;
    }
    setLoadingTransitions(true);
    setAvailable(null);
    setOnPrOpen('');
    setOnPrMerge('');
    try {
      const jql = `project = "${key}" ORDER BY updated DESC`;
      const found = await api.get<{ issues: JiraIssue[] }>(`jira/issues?${new URLSearchParams({ jql, max_results: '1' })}`);
      const sample = found.issues?.[0];
      if (!sample) {
        showErr(`Jira has no issues in ${key} to read transitions from. Check the project key, or create one issue in the project and try again.`);
        return;
      }
      const res = await api.get<{ transitions: JiraTransition[] }>(`jira/issues/${encodeURIComponent(sample.key)}/transitions`);
      if (!res.transitions?.length) {
        showErr(`${sample.key} has no available transitions right now. Its workflow may be finished, or your account may not be allowed to move it. Try again after changing ${sample.key} in Jira.`);
        return;
      }
      setAvailable({ project: key, sample: sample.key, status: sample.status, list: res.transitions });
      setNames((prev) => ({ ...prev, ...Object.fromEntries(res.transitions.map((t) => [t.id, t.name])) }));
    } catch (e) {
      showFailure(e, 'Could not load Jira transitions. Check your connection in Settings > Jira and try again.', () => void loadTransitions());
    } finally {
      setLoadingTransitions(false);
    }
  };

  const transitionLabel = (id: string) => {
    return names[id] ?? `transition ${id}`;
  };

  const addRule = async () => {
    const key = projectKey.trim().toUpperCase();
    if (!isValidJiraProjectKey(key)) {
      showErr('Enter a Jira project key such as ENG: capital letters and digits, starting with a letter.');
      return;
    }
    if (!onPrOpen && !onPrMerge) {
      showErr('Pick at least one transition to apply, or leave this project without a rule.');
      return;
    }
    const next: Record<string, JiraProjectTransitions> = {
      ...transitions,
      [key]: {
        ...(onPrOpen ? { on_pr_open: onPrOpen } : {}),
        ...(onPrMerge ? { on_pr_merge: onPrMerge } : {}),
      },
    };
    setTransitions(next);
    setProjectKey('');
    setOnPrOpen('');
    setOnPrMerge('');
    setAvailable(null);
    if (siteUrl.trim() && email.trim()) {
      await saveConfig(next);
    }
  };

  const keepRules = async (next: typeof transitions) => {
    setTransitions(next);
    if (siteUrl.trim() && email.trim()) await saveConfig(next);
  };
  const removeRule = (key: string) => {
    const next = { ...transitions };
    delete next[key];
    return keepRules(next);
  };

  const connected = Boolean(cfg.value?.site_url && cfg.value?.has_token);
  // Nothing to save until a field differs from what is stored (or a token is typed).
  const dirty = !connected || apiToken.trim() !== '' || normSite(siteUrl) !== normSite(cfg.value?.site_url || '') || email.trim() !== (cfg.value?.email || '');

  return (
    <>
      <IntegrationStatus connected={cfg.value ? connected : null} detail={connected ? cfg.value?.site_url : undefined} />
      <IntegrationCard title="Jira Cloud connection" intro="Lets Noyce browse your Jira issues and move them when a pull request opens or merges.">
        <Field label="Site URL" hint="Your Atlassian Cloud site, for example https://your-team.atlassian.net.">
          <input type="url" aria-label="Jira site URL" placeholder="https://your-team.atlassian.net" value={siteUrl} onChange={(e) => setSiteUrl(e.target.value)} />
        </Field>
        <Field label="Account email" hint="The Atlassian email the API token belongs to.">
          <input type="email" aria-label="Jira account email" placeholder="you@company.com" value={email} onChange={(e) => setEmail(e.target.value)} />
        </Field>
        <Field label="API token" hint={`${TOKEN_STORAGE}${connected ? ' Enter a new token to replace it.' : ''}`}>
          <PasswordInput
            aria-label="Jira API token"
            placeholder={cfg.value?.has_token ? 'Saved (enter new token to replace)' : 'Paste Atlassian API token'}
            value={apiToken}
            onChange={(e) => setApiToken(e.target.value)}
          />
        </Field>
        <IntegrationActions>
          <button type="button" className="btn primary" disabled={busy !== '' || !dirty} onClick={() => void saveConfig()}>
            {busy === 'save' ? 'Saving...' : 'Save'}
          </button>
          <button type="button" className="btn" disabled={busy !== ''} onClick={testConnection}>
            {busy === 'test' ? 'Testing...' : 'Test connection'}
          </button>
          {connected && onOpenIssues && (
            <button type="button" className="btn" onClick={onOpenIssues}>Browse issues</button>
          )}
          {connected && (
            <AskButton className="btn danger" disabled={busy !== ''} title="Disconnect Jira?" body={`The saved API token is deleted from this computer${Object.keys(transitions).length ? ', and so are your transition rules' : ''}. To connect again you need to paste the token or make a new one.`} action="Disconnect" onConfirm={disconnect}>
              {busy === 'disconnect' ? 'Disconnecting...' : 'Disconnect'}
            </AskButton>
          )}
        </IntegrationActions>
        <FormResult toast={toast} />
        {(err || cfg.error) && (
          <div className="set-row" role="alert">
            <div className="grow"><p className="error small">{err || cfg.error}</p></div>
            {err && retry && <button type="button" className="btn outline" disabled={busy !== '' || loadingTransitions} onClick={retry}>Retry</button>}
          </div>
        )}
      </IntegrationCard>

      <Group title="Automatic transitions per project">
        <Row title="Transition rules" desc="Optionally move the linked Jira issue when its pull request is opened or merged. Load a project's transitions, then pick one for each event.">
          <span className="faint">{Object.keys(transitions).length} configured</span>
        </Row>
        {Object.entries(transitions).map(([key, rule]) => (
          <Row
            key={key}
            title={key}
            desc={`On PR open: ${rule.on_pr_open ? transitionLabel(rule.on_pr_open) : 'nothing'} · On PR merge: ${rule.on_pr_merge ? transitionLabel(rule.on_pr_merge) : 'nothing'}`}
          >
            <button type="button" className="icon-btn danger" aria-label={`Remove the rule for ${key}`} title="Remove" onClick={() => { undo.offer(`Removed the rule for ${key}.`, () => void keepRules(transitions)); void removeRule(key); }}><Icon name="trash" size={15} /></button>
          </Row>
        ))}
        {undo.line}
        <div className="set-row jira-rule-form">
          <input
            type="text"
            className="input"
            aria-label="Jira project key"
            placeholder="Project (e.g. ENG)"
            value={projectKey}
            onChange={(e) => { setProjectKey(e.target.value); setAvailable(null); setOnPrOpen(''); setOnPrMerge(''); }}
          />
          <button type="button" className="btn" disabled={busy !== '' || loadingTransitions || !projectKey.trim()} onClick={() => void loadTransitions()}>
            {loadingTransitions ? 'Loading...' : 'Load transitions'}
          </button>
        </div>
        {available && (
          <>
            <Row title="When a pull request is opened" desc={`Transitions available on ${available.sample}, which is "${available.status}".`}>
              <Select aria-label="Transition when a pull request is opened" value={onPrOpen} onValueChange={setOnPrOpen}>
                <SelectOption value="">Do nothing</SelectOption>
                {available.list.map((t) => <SelectOption key={t.id} value={t.id}>{t.to_status ? `${t.name} (to ${t.to_status})` : t.name}</SelectOption>)}
              </Select>
            </Row>
            <Row title="When a pull request is merged" desc="Jira only allows moves the issue's workflow permits at that moment.">
              <Select aria-label="Transition when a pull request is merged" value={onPrMerge} onValueChange={setOnPrMerge}>
                <SelectOption value="">Do nothing</SelectOption>
                {available.list.map((t) => <SelectOption key={t.id} value={t.id}>{t.to_status ? `${t.name} (to ${t.to_status})` : t.name}</SelectOption>)}
              </Select>
            </Row>
            <Row title={`Save rule for ${available.project}`} desc="Applies to every issue in this project that is linked to a session.">
              <button type="button" className="btn primary" disabled={busy !== ''} onClick={() => void addRule()}>Add rule</button>
            </Row>
          </>
        )}
      </Group>
    </>
  );
}

function OfflineHistorySettings() {
  const [enabled, setEnabled] = useState(() => isOfflineHistoryEnabled());
  const [capMb, setCapMb] = useState(() => getOfflineCapMb());
  const [breakdown, setBreakdown] = useState<OfflineStorageBreakdown>(() => ({
    totalBytes: 0,
    chatBytes: 0,
    attachmentBytes: 0,
    capBytes: getOfflineCapMb() * 1024 * 1024,
    chatCount: 0,
    attachmentCount: 0,
  }));
  const [busy, setBusy] = useState(false);

  const refreshUsage = useCallback(() => {
    void offlineChatStore.storageBreakdown().then(setBreakdown).catch(() => undefined);
  }, []);

  useEffect(() => {
    refreshUsage();
    return onOfflineHistoryChange(() => {
      setEnabled(isOfflineHistoryEnabled());
      setCapMb(getOfflineCapMb());
      refreshUsage();
    });
  }, [refreshUsage]);

  const runAction = async (fn: () => Promise<void>) => {
    setBusy(true);
    try {
      await fn();
      refreshUsage();
    } finally {
      setBusy(false);
    }
  };

  const toggle = (next: boolean) => runAction(async () => {
    await setOfflineHistoryEnabled(next);
    setEnabled(next);
  });

  const pctUsed = breakdown.capBytes > 0 ? Math.min(100, Math.round((breakdown.totalBytes / breakdown.capBytes) * 100)) : 0;

  return (
    <Group title="Offline chats">
      <Row
        title="Save chats on this device"
        desc="So you can read them when your computer is off, and Noyce opens at once. Encrypted on this device."
      >
        <Switch on={enabled} label="Save chats on this device" disabled={busy} onChange={(next) => toggle(next)} />
      </Row>
      <Row
        title="Storage limit"
        desc="Near the limit, pictures go first, then the oldest chats. Chats with nothing new for 30 days go too."
      >
        <Segmented
          label="Offline storage limit"
          value={String(capMb)}
          options={OFFLINE_CAP_OPTIONS_MB.map((mb) => [String(mb), mb >= 1024 ? '1 GB' : `${mb} MB`] as [string, string])}
          disabled={busy || !enabled}
          onChange={(v) => void runAction(() => setOfflineCapMb(Number(v)))}
        />
      </Row>
      <div className="set-row" style={{ flexDirection: 'column', alignItems: 'stretch', gap: 10 }}>
        <div className="row" style={{ justifyContent: 'space-between', fontVariantNumeric: 'tabular-nums' }}>
          <span>In use</span>
          <span className="faint small">{bytes(breakdown.totalBytes)} of {capMb >= 1024 ? '1 GB' : `${capMb} MB`} ({pctUsed}%)</span>
        </div>
        <div className="meter" role="img" aria-label={`Space in use ${pctUsed}%`}>
          <span className={pctUsed >= 90 ? 'danger' : undefined} style={{ width: `${pctUsed}%` }} />
        </div>
        <div className="set-desc" style={{ marginTop: 0, fontVariantNumeric: 'tabular-nums' }}>
          {breakdown.chatCount} {breakdown.chatCount === 1 ? 'chat' : 'chats'} ({bytes(breakdown.chatBytes)}) · {breakdown.attachmentCount} {breakdown.attachmentCount === 1 ? 'picture or file' : 'pictures and files'} ({bytes(breakdown.attachmentBytes)})
        </div>
        <div className="row" style={{ flexWrap: 'wrap', gap: 8 }}>
          <AskButton className="btn outline" disabled={busy || breakdown.attachmentCount === 0} title="Clear saved pictures and files?" body="They leave this device only, and load again when you open them with your computer on." action="Clear" onConfirm={() => runAction(() => offlineChatStore.clearArtifactsOnly())}>
            Clear pictures and files
          </AskButton>
          <AskButton className="btn outline" disabled={busy || breakdown.chatCount === 0} title="Clear chats older than 30 days?" body="They leave this device only. Your computer keeps them." action="Clear" onConfirm={() => runAction(() => offlineChatStore.clearStaleChats(undefined, 30))}>
            Clear old chats
          </AskButton>
          <AskButton className="btn outline danger" disabled={busy || (breakdown.totalBytes === 0 && breakdown.chatCount === 0)} title="Clear every saved chat?" body="They leave this device only. Your computer keeps them, but you cannot read them here while it is off." action="Clear all" onConfirm={() => runAction(() => clearAllOfflineHistory())}>
            {busy ? 'Clearing...' : 'Clear saved chats'}
          </AskButton>
        </div>
      </div>
    </Group>
  );
}

/** Sign-in failure copy: say what happened, why, and the right recovery for the cause (connection, server or credentials). */
export function signInFailure(cause: unknown): string {
  const raw = (cause instanceof Error ? cause.message : '').trim().replace(/\.+$/, '');
  if (/\(429\)/.test(raw)) return 'Too many sign-in attempts. Wait a minute, then try again.';
  const server = /^Request failed \((5\d\d)\)/.exec(raw);
  if (server) return `Could not sign in: the sign-in service returned an error (${server[1]}). This is a problem on the server, not with your email or password. Wait a minute, then try again.`;
  if (!raw || cause instanceof TypeError || /failed to fetch|networkerror|load failed|network request failed|aborted|timed? ?out|did not answer/i.test(raw)) {
    return 'Could not sign in: Noyce could not reach the sign-in service. Your connection may be offline or blocked. Check your internet connection, then try again.';
  }
  return `Could not sign in: ${raw}. Check your email and password, or reset your password on the website, then try again.`;
}
