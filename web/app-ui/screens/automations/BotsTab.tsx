// Automations > Bots: people ask an agent for work from Slack, Discord, GitHub or Linear. Requests from
// listed people run right away unless the bot asks the owner first. Each bot has its own name,
// agent and fallbacks, people who can ask, pull request setting, instructions and memory.
// Several bots can share one source.
import { Select, SelectOption } from '../../ui/Select';
import { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import type { DesktopApi, Model, Source } from '../../data/source';
import { useDataChanged } from '../../data/changes';
import { useBusy } from '../../ui/busy';
import { LoadError } from '../../ui/Skeleton';
import { EmptyState } from '../../ui/Primitives';
import { PasswordInput } from '../../ui/PasswordInput';
import { BrandIcon } from '../../ui/BrandIcon';
import { Switch } from '../Settings';
import { REMOTE_AGENTS } from '../../data/machines';
import { effortLabel } from '../../shell/Composer';
import { reason } from '../../ui/format';
import { useTransientNotice } from '../../ui/live';
import { Toast } from '../../ui/Toast';

type Kind = 'slack' | 'discord' | 'github' | 'linear';
type Choice = { agent: string; model?: string; effort?: string };
/** "Default for all bots", stored by the daemon (`bots::BotDefaults`). */
type AllBots = { agent: string; model: string; effort: string };
/** Economical model and effort per agent from the daemon (`bots::bot_default`). */
type Economical = Record<string, { model?: string | null; effort?: string | null }>;
type Bot = {
  id?: string; name?: string; alias?: string; model?: string; effort?: string; fallbacks?: Choice[];
  kind: Kind; enabled: boolean; authorized_targets: string[]; budget_usd: number; token_valid: boolean;
  repo?: string; agent?: string; instructions?: string; allowed_users?: string[]; trigger?: string; poll_seconds?: number; intake?: boolean;
  ask_first?: boolean | null; open_prs?: OpenPrs; while_off?: WhileOff;
};
type OpenPrs = 'never' | 'when_asked' | 'always';
type WhileOff = 'run_recent' | 'ask_again';
type Origin = { user_id: string; user_name: string; place: string; place_label: string; thread: string };
type Request = { id: string; connector: Kind; bot_id?: string; untrusted_summary: string; state: string; last_error?: string; origin?: Origin | null; notified?: string[]; created_at?: string; run_id?: string; fallback_notes?: string[]; pr_url?: string | null };
type Status = { state?: string; detail?: string; poll_seconds?: number; last_event_at?: string; last_check_at?: string; last_error?: string; recovery?: string; note?: string; catch_up_note?: string };
type Setup = {
  slack: { app_token_saved: boolean; bot_token_saved: boolean; scopes: string[]; events: string[]; name_scope?: string };
  discord?: { token_saved: boolean; install_url?: string | null; permissions: string[] };
  github: { token_saved: boolean; gh_signed_in: boolean };
  linear: { key_saved: boolean; env_key: boolean };
  profiles: { id: string; name: string }[];
};
type TestResult = { ok: boolean; message?: string; recovery?: string };
type Memory = { version: number; markdown: string; notes: number; updated?: number };

const KINDS: Kind[] = ['slack', 'discord', 'github', 'linear'];
const NAMES: Record<Kind, string> = { slack: 'Slack', discord: 'Discord', github: 'GitHub', linear: 'Linear' };
// Chat sources: people mention the bot or message it, and a listed channel lets anyone there ask.
const isChat = (kind: Kind) => kind === 'slack' || kind === 'discord';
const AGENTS: [string, string][] = REMOTE_AGENTS.map((a) => [a.agent, a.name]);
const SECRET: Record<Kind, string> = { slack: 'slack_app', discord: 'discord', github: 'github', linear: 'linear' };
const SLACK_SCOPES = ['app_mentions:read', 'channels:history', 'channels:read', 'chat:write', 'groups:history', 'groups:read', 'im:history', 'im:read', 'users:read'];
const SLACK_EVENTS = ['app_mention', 'message.im'];
const NAME_SCOPE = 'chat:write.customize';

const list = (text: string) => [...new Set(text.split(/[\s,]+/).map((item) => item.trim()).filter(Boolean))];
const when = (at?: string) => (at ? new Date(at).toLocaleString() : '');
const botId = (bot: Bot) => bot.id || bot.kind;
const botName = (bot: Bot) => bot.name?.trim() || `${NAMES[bot.kind]} bot`;
// A bot open to a whole Slack or Discord channel asks first unless the owner turned that off.
const asksFirst = (bot: Bot) => bot.ask_first ?? (isChat(bot.kind) && bot.authorized_targets.length > 0);
const PR_WORDS: Record<OpenPrs, string> = { never: 'never opens pull requests', when_asked: 'opens a draft pull request when asked', always: 'opens a draft pull request when files change' };

function statusWords(bot: Bot, status: Status | undefined): { text: string; tone: 'ok' | 'off' | 'error' | 'busy'; fix?: string } {
  if (!bot.intake) return { text: 'Off. Nobody can ask this bot right now.', tone: 'off' };
  if (!status?.state || status.state === 'off') return { text: 'Starting', tone: 'busy' };
  if (status.state === 'error') return { text: `Can't connect: ${status.last_error ?? 'unknown problem'}`, tone: 'error', fix: status.recovery };
  if (status.state === 'connecting') return { text: `Connecting to ${NAMES[bot.kind]}`, tone: 'busy' };
  if (status.state === 'connected') return { text: status.detail || 'Connected', tone: 'ok' };
  return { text: `Checking ${NAMES[bot.kind]} every ${status.poll_seconds ?? bot.poll_seconds ?? 60} s`, tone: 'ok' };
}

function requestWords(item: Request): string {
  const told = item.notified ?? [];
  if (told.includes('declined')) return 'Declined';
  switch (item.state) {
    case 'staged': return told.includes('waiting') && !told.includes('working') ? 'Waiting for your approval' : 'Starting';
    case 'running': return 'Working';
    case 'completed': return told.includes('answer') ? 'Answered' : 'Finished, sending the answer';
    case 'needs_retry': return 'Did not finish';
    case 'stopped': return 'Stopped';
    default: return item.state;
  }
}

function agentName(agent: string, profiles: Setup['profiles'] = []): string {
  const builtIn = AGENTS.find(([id]) => id === agent)?.[1];
  if (builtIn) return builtIn;
  const profile = profiles.find((p) => `cli:${p.id}` === agent);
  return profile ? profile.name : agent;
}

export function BotsTab({ source, onShowRuns }: { source: Source; onShowRuns: () => void }) {
  const api = source.desktop;
  const [bots, setBots] = useState<Bot[] | null>(null);
  const [requests, setRequests] = useState<Request[]>([]);
  const [status, setStatus] = useState<Record<string, Status>>({});
  const [setup, setSetup] = useState<Setup | null>(null);
  const [failed, setFailed] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [defaults, setDefaults] = useState<Defaults>(NO_DEFAULTS);
  // Turning a bot on or off runs once at a time per bot.
  const busy = useBusy();

  const load = useCallback(() => {
    source.command({ type: 'bot_connectors_list' }, 'bot_connectors_list', 5000).then((reply) => {
      setFailed(false);
      setBots(Array.isArray(reply.connectors) ? (reply.connectors as Bot[]) : []);
      setRequests(Array.isArray(reply.tasks) ? (reply.tasks as Request[]) : []);
      setStatus((reply.status as Record<string, Status>) ?? {});
      setDefaults({ all: { ...NO_DEFAULTS.all, ...(reply.defaults as Partial<AllBots> | undefined) }, economical: (reply.economical as Economical) ?? {} });
    }).catch(() => setFailed(true));
    api?.get<Setup>('bots/setup').then(setSetup).catch(() => undefined);
  }, [api, source]);
  useEffect(() => {
    load();
    const timer = window.setInterval(() => { if (!document.hidden) load(); }, 5000);
    return () => window.clearInterval(timer);
  }, [load]);
  useDataChanged(source, ['bots'], load);

  const shown = (bots ?? []).filter((bot) => bot.enabled);
  const toggle = (bot: Bot, on: boolean) => busy.run(`toggle:${botId(bot)}`, () => {
    setError('');
    return source.command({ ...bot, id: botId(bot), type: 'bot_connector_save', intake: on }, 'bot_connector_saved', 5000)
      .then(load).catch((e: Error) => setError(`Could not turn ${botName(bot)} ${on ? 'on' : 'off'}: ${reason(e, 'no answer')}. Nothing changed; try again.`));
  });

  if (api && editing) {
    const existing = editing === 'new' ? undefined : shown.find((bot) => botId(bot) === editing);
    return (
      <DefaultsContext.Provider value={defaults}>
        <BotForm api={api} source={source} setup={setup} existing={existing} others={shown.filter((bot) => botId(bot) !== editing)} onDone={() => { setEditing(null); load(); }} />
      </DefaultsContext.Provider>
    );
  }
  return (
    <section aria-labelledby="bots-title" className="bots-tab">
      <div className="page-head">
        <div>
          <h2 id="bots-title">Bots</h2>
          <p className="set-desc">People ask a bot for work in Slack, Discord, GitHub or Linear. An agent does the work in its own branch and the bot replies in the same thread. Requests from people you list start right away, unless you turn on Ask me first.</p>
        </div>
        {api && shown.length > 0 && <button type="button" className="btn primary" onClick={() => setEditing('new')}>Add a bot</button>}
      </div>
      {!api && <p className="set-desc">Add or change a bot in Noyce on your computer: its sign-in and tokens are kept there. Here you can turn bots on or off and follow their requests.</p>}
      {!failed && bots !== null && shown.length > 0 && <AllBotsDefault source={source} defaults={defaults} onSaved={load} />}
      {failed && <LoadError what="your bots" onRetry={load} />}
      {!failed && bots !== null && shown.length === 0 && (
        <EmptyState title="No bots yet" reason="Let people ask an agent for work from Slack, Discord, GitHub or Linear. Only people you list can ask, and you choose whether each request waits for your approval."
          action={api && <button type="button" className="btn primary" onClick={() => setEditing('new')}>Add a bot</button>} />
      )}
      {shown.map((bot) => {
        const words = statusWords(bot, status[bot.kind]);
        const mine = requests.filter((item) => item.origin && (item.bot_id ? item.bot_id === botId(bot) : item.connector === bot.kind)).slice(-5).reverse();
        const last = mine[0];
        const note = bot.intake ? status[bot.kind]?.note : undefined;
        const catchUp = bot.intake ? status[bot.kind]?.catch_up_note : undefined;
        return (
          <article key={botId(bot)} className="bots-card" aria-label={botName(bot)}>
            <div className="bots-card-head">
              <div className="grow">
                <h3>{botName(bot)} <span className="bots-source"><BrandIcon brand={bot.kind} size={13} />{NAMES[bot.kind]}{bot.alias ? ` · start with "${bot.alias}"` : ''}</span></h3>
                <p className={`bots-status bots-status-${words.tone}`} role={words.tone === 'error' ? 'alert' : undefined}>{words.text}</p>
                {words.fix && <p className="set-desc">To fix: {words.fix}</p>}
                {note && <p className="set-desc">{note}</p>}
                {catchUp && <p className="set-desc" role="status">{catchUp}</p>}
                <p className="set-desc">
                  {agentName(bot.agent ?? 'codex', setup?.profiles)}{bot.model ? ` (${bot.model})` : ''}
                  {(bot.fallbacks ?? []).length > 0 && `, then ${(bot.fallbacks ?? []).map((f) => `${agentName(f.agent, setup?.profiles)}${f.model ? ` (${f.model})` : ''}`).join(', then ')}`}
                  {' · '}{last ? `Last request ${when(last.created_at)} from ${last.origin?.user_name || last.origin?.user_id}` : 'No requests yet.'}
                </p>
                <p className="set-desc">{asksFirst(bot) ? 'Asks you first' : 'Runs right away for listed people'} · {PR_WORDS[bot.open_prs ?? 'when_asked']}</p>
              </div>
              <Switch on={Boolean(bot.intake)} label={`${botName(bot)} on`} disabled={busy.busy(`toggle:${botId(bot)}`)} onChange={(on) => void toggle(bot, on)} />
              {api && <button type="button" className="btn" onClick={() => setEditing(botId(bot))}>Edit</button>}
            </div>
            {mine.length > 0 && (
              <ul className="bots-requests" aria-label="Recent requests">
                {mine.map((item) => (
                  <li key={item.id}>
                    <div className="grow">
                      <b>{item.origin?.user_name || item.origin?.user_id}</b> in {item.origin?.place_label}: <span className="bots-quote">{item.untrusted_summary}</span>
                      {(item.fallback_notes ?? []).map((line) => <div key={line} className="faint small">{line}</div>)}
                      {item.pr_url && <div className="small"><a href={item.pr_url} target="_blank" rel="noreferrer">Pull request</a></div>}
                      {item.last_error && item.state !== 'completed' && <div className="error small">{item.last_error}</div>}
                    </div>
                    <span className="automation-capability">{requestWords(item)}</span>
                  </li>
                ))}
              </ul>
            )}
            {mine.some((item) => requestWords(item) === 'Waiting for your approval') && <button type="button" className="btn outline" onClick={onShowRuns}>Review requests in Runs</button>}
          </article>
        );
      })}
      {error && <p className="error" role="alert">{error}</p>}
    </section>
  );
}

type Defaults = { all: AllBots; economical: Economical };
const NO_DEFAULTS: Defaults = { all: { agent: '', model: '', effort: '' }, economical: {} };
/** What Default means for a bot: the all-bots setting and the daemon's economical choice. */
const DefaultsContext = createContext<Defaults>(NO_DEFAULTS);

/**
 * What a bot left on Default runs with, for the option label only. The daemon decides the
 * run (`bots::pick_model`, `bots::pick_effort`) in the same order: the bot's own choice, the
 * all-bots default, the economical default, then the agent's own default. An effort the
 * model does not list is skipped.
 */
function resolvedDefault(defaults: Defaults, value: Choice, models: Model[]): { model?: string; effort?: string } {
  const { all, economical } = defaults;
  const own = models.filter((m) => m.agent === value.agent);
  const model = value.model || (all.agent === value.agent ? all.model : '') || economical[value.agent]?.model || '';
  const levels = own.find((m) => m.id === model)?.reasoningEffort?.levels;
  const fits = (effort?: string | null) => Boolean(effort) && (levels ? levels.includes(effort as string) : own.some((m) => m.reasoningEffort?.levels.includes(effort as string)));
  const effort = [all.agent === '' || all.agent === value.agent ? all.effort : '', economical[value.agent]?.effort].find(fits) ?? undefined;
  const name = model ? (own.find((m) => m.id === model || m.id.toLowerCase() === model.toLowerCase())?.name ?? model) : undefined;
  return { model: name, effort: effort || undefined };
}

/** "Default for all bots": agent, model and effort a bot left on Default uses. */
function AllBotsDefault({ source, defaults, onSaved }: { source: Source; defaults: Defaults; onSaved: () => void }) {
  const [value, setValue] = useState<AllBots>(defaults.all);
  const [models, setModels] = useState<Model[]>([]);
  const [saving, setSaving] = useState(false);
  const toast = useTransientNotice();
  const [, setNote] = toast;
  const [error, setError] = useState('');
  useEffect(() => { setValue(defaults.all); }, [defaults.all.agent, defaults.all.model, defaults.all.effort]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { source.models().then(setModels).catch(() => setModels([])); }, [source]);
  const own = models.filter((m) => m.agent === value.agent);
  const current = own.find((m) => m.id === value.model);
  // Only efforts the chosen model supports; with no model, those every listed model shares.
  const levels = value.agent === '' ? [] : current?.reasoningEffort?.levels
    ?? (own.length > 0 ? own.map((m) => m.reasoningEffort?.levels ?? []).reduce((a, b) => a.filter((level) => b.includes(level))) : []);
  const changed = value.agent !== defaults.all.agent || value.model !== defaults.all.model || value.effort !== defaults.all.effort;
  const save = () => {
    setSaving(true); setError(''); setNote('');
    source.command({ type: 'bot_defaults_save', ...value }, 'bot_defaults', 5000)
      .then(() => { setNote('Saved. Bots left on Default use this from their next request.'); onSaved(); })
      .catch((e: Error) => setError(`Could not save the default for all bots: ${reason(e, 'no answer')}. Nothing changed; try again.`))
      .finally(() => setSaving(false));
  };
  return (
    <section className="bots-defaults" aria-labelledby="bots-defaults-title">
      <h3 id="bots-defaults-title">Default for all bots</h3>
      <p className="set-desc">A bot left on Default uses this agent's model and effort. A bot's own choice wins. Leave a field on Default for an economical choice, or the agent's own default.</p>
      <div className="bots-agent-row">
        <Select id="bots-default-agent" aria-label="Default agent for all bots" value={value.agent} onValueChange={(agent) => setValue({ agent, model: '', effort: '' })}>
          <SelectOption value="">No preference</SelectOption>
          {AGENTS.map(([agentId, name]) => <SelectOption key={agentId} value={agentId}>{name}</SelectOption>)}
        </Select>
        <Select aria-label="Default model for all bots" value={value.model} disabled={value.agent === ''} onValueChange={(model) => setValue({ ...value, model, effort: '' })}>
          <SelectOption value="">Default model{defaults.economical[value.agent]?.model ? ` · ${defaults.economical[value.agent]?.model}` : ''}</SelectOption>
          {value.model && !own.some((m) => m.id === value.model) && <SelectOption value={value.model}>{value.model}</SelectOption>}
          {own.map((m) => <SelectOption key={m.id} value={m.id}>{m.name}</SelectOption>)}
        </Select>
        <Select aria-label="Default effort for all bots" value={levels.includes(value.effort) ? value.effort : ''} disabled={levels.length === 0} onValueChange={(effort) => setValue({ ...value, effort })}>
          <SelectOption value="">Default effort{defaults.economical[value.agent]?.effort && levels.includes(defaults.economical[value.agent]?.effort as string) ? ` · ${effortLabel(defaults.economical[value.agent]?.effort as string)}` : ''}</SelectOption>
          {levels.map((level) => <SelectOption key={level} value={level}>{effortLabel(level)}</SelectOption>)}
        </Select>
      </div>
      {value.agent !== '' && levels.length === 0 && <p className="faint small">{AGENTS.find(([id]) => id === value.agent)?.[1]} has no effort setting here, so it uses its own.</p>}
      <div className="bots-defaults-actions">
        <button type="button" className="btn primary" disabled={!changed || saving} onClick={save}>{saving ? 'Saving...' : 'Save default'}</button>
      </div>
      {error && <p className="error" role="alert">{error}</p>}
      <Toast of={toast} />
    </section>
  );
}

/** Agent, model and effort, from the same model list the composer uses. */
function AgentPicker({ id, label, value, onChange, models, agents }: {
  id: string; label: string; value: Choice; onChange: (next: Choice) => void; models: Model[]; agents: [string, string][];
}) {
  const own = models.filter((m) => m.agent === value.agent);
  const current = own.find((m) => m.id === value.model);
  const levels = current?.reasoningEffort?.levels ?? [];
  const cli = value.agent.startsWith('cli:');
  const resolved = resolvedDefault(useContext(DefaultsContext), { ...value, effort: '' }, models);
  return (
    <div className="bots-agent-row">
      <Select id={id} aria-label={label} value={value.agent} onValueChange={(agent) => onChange({ agent, model: '', effort: '' })}>
        {agents.map(([agentId, name]) => <SelectOption key={agentId} value={agentId}>{name}</SelectOption>)}
      </Select>
      {!cli && (
        <Select aria-label={`${label} model`} value={value.model ?? ''} onValueChange={(model) => onChange({ ...value, model, effort: '' })}>
          <SelectOption value="">{resolved.model ? `Default · ${resolved.model}` : "Default · agent's own model"}</SelectOption>
          {value.model && !own.some((m) => m.id === value.model) && <SelectOption value={value.model}>{value.model}</SelectOption>}
          {own.map((m) => <SelectOption key={m.id} value={m.id}>{m.name}</SelectOption>)}
        </Select>
      )}
      {!cli && levels.length > 0 && (
        <Select aria-label={`${label} effort`} value={value.effort ?? ''} onValueChange={(effort) => onChange({ ...value, effort })}>
          <SelectOption value="">Default effort · {resolved.effort ? effortLabel(resolved.effort) : current?.reasoningEffort?.default ? effortLabel(current.reasoningEffort.default) : "agent's own"}</SelectOption>
          {levels.map((level) => <SelectOption key={level} value={level}>{effortLabel(level)}</SelectOption>)}
        </Select>
      )}
    </div>
  );
}

function BotForm({ api, source, setup, existing, others, onDone }: { api: DesktopApi; source: Source; setup: Setup | null; existing?: Bot; others: Bot[]; onDone: () => void }) {
  const [kind, setKind] = useState<Kind>(existing?.kind ?? 'slack');
  const [name, setName] = useState(existing?.name ?? '');
  const [alias, setAlias] = useState(existing?.alias ?? '');
  const [secret, setSecret] = useState('');
  const [places, setPlaces] = useState((existing?.authorized_targets ?? []).join(', '));
  const [people, setPeople] = useState((existing?.allowed_users ?? []).join(', '));
  const [phrase, setPhrase] = useState(existing?.trigger ?? '');
  const [poll, setPoll] = useState(String(existing?.poll_seconds ?? 60));
  const [repo, setRepo] = useState(existing?.repo ?? '');
  const allBots = useContext(DefaultsContext).all;
  const [primary, setPrimary] = useState<Choice>({ agent: existing?.agent ?? (allBots.agent || 'claude-code'), model: existing?.model ?? '', effort: existing?.effort ?? '' });
  const [fallbacks, setFallbacks] = useState<Choice[]>(existing?.fallbacks ?? []);
  const [instructions, setInstructions] = useState(existing?.instructions ?? '');
  const [budget, setBudget] = useState(String(existing?.budget_usd ?? 2));
  // Unset until the owner flips it: then a bot open to a channel keeps asking first.
  const [askFirst, setAskFirst] = useState<boolean | null>(existing?.ask_first ?? null);
  const [openPrs, setOpenPrs] = useState<OpenPrs>(existing?.open_prs ?? 'when_asked');
  const [whileOff, setWhileOff] = useState<WhileOff>(existing?.while_off ?? 'run_recent');
  const [models, setModels] = useState<Model[]>([]);
  const [memory, setMemory] = useState<Memory | null>(null);
  const [memoryText, setMemoryText] = useState('');
  const [memoryFailed, setMemoryFailed] = useState(false);
  const [confirm, setConfirm] = useState<'clear' | 'delete' | 'remove' | null>(null);
  const [exported, setExported] = useState('');
  const [test, setTest] = useState<TestResult | null>(null);
  const toast = useTransientNotice();
  const [, say] = toast;
  const [testing, setTesting] = useState(false);
  const [saving, setSaving] = useState(false);
  // Memory and remove actions run once at a time: a second press does nothing.
  const acting = useBusy();
  const [tried, setTried] = useState(false);
  const [error, setError] = useState('');
  const memoryId = existing ? botId(existing) : '';

  useEffect(() => { source.models().then(setModels).catch(() => setModels([])); }, [source]);
  // A new bot starts with the fallback order from Settings, General.
  const settingsOrder = useCallback(async (): Promise<Choice[]> => {
    const routing = await api.get<{ fallback_order?: string[]; fallback_models?: Record<string, string> }>('routing/policy');
    return (routing.fallback_order ?? []).map((agent) => ({ agent, model: routing.fallback_models?.[agent] ?? '', effort: '' }));
  }, [api]);
  useEffect(() => {
    if (existing) return;
    settingsOrder().then((order) => setFallbacks(order.filter((choice) => choice.agent !== 'claude-code').slice(0, 2))).catch(() => undefined);
  }, [existing, settingsOrder]);

  const loadMemory = useCallback(() => {
    if (!memoryId) return;
    source.command({ type: 'bot_memory_get', bot_id: memoryId }, 'bot_memory', 5000).then((reply) => {
      const markdown = typeof reply.memory_markdown === 'string' ? reply.memory_markdown : '';
      const provenance = Array.isArray(reply.provenance) ? (reply.provenance as { timestamp: number }[]) : [];
      setMemory({ version: typeof reply.version === 'number' ? reply.version : 0, markdown, notes: markdown.split('\n').filter((line) => line.startsWith('- ')).length, updated: provenance.at(-1)?.timestamp });
      setMemoryText(markdown);
      setMemoryFailed(false);
    }).catch(() => setMemoryFailed(true));
  }, [memoryId, source]);
  useEffect(loadMemory, [loadMemory]);
  useEffect(() => { setTest(null); setSecret(''); }, [kind]);

  const agents = useMemo(() => [...AGENTS, ...(setup?.profiles ?? []).map((profile): [string, string] => [`cli:${profile.id}`, `${profile.name} (CLI profile, runs once)`])], [setup]);
  const sameSource = others.filter((bot) => bot.kind === kind);
  const word = alias.trim().replace(/^@/, '').toLowerCase();
  const problems = {
    name: name.trim() ? '' : 'Give the bot a name, like Reviewer.',
    alias: /\s/.test(word) ? 'Use one word.'
      : sameSource.some((bot) => (bot.alias ?? '') === word) ? (word ? `${botName(sameSource.find((bot) => bot.alias === word) as Bot)} already uses this word.` : `${sameSource.map(botName).join(', ')} already answers requests that name no bot here. Give this bot a word.`) : '',
    repo: repo.trim() ? '' : 'Choose the project folder the agent works in.',
    people: list(people).length || (isChat(kind) && list(places).length) ? '' : isChat(kind) ? `Add at least one ${kind === 'slack' ? 'Slack member ID' : 'Discord user ID'} or channel ID.` : 'Add at least one person who can ask.',
    places: isChat(kind) || list(places).length ? '' : kind === 'github' ? 'Add at least one repository, like owner/name.' : 'Add at least one team key, like ENG.',
    poll: isChat(kind) || (Number(poll) >= 30 && Number(poll) <= 3600) ? '' : 'Choose between 30 and 3600 seconds.',
    budget: Number(budget) > 0 ? '' : 'Choose an amount above zero.',
  };
  const show = (key: keyof typeof problems) => (tried && problems[key] ? <p className="auto-field-error" role="alert">{problems[key]}</p> : null);

  const saveSecret = async () => {
    if (!secret.trim()) return;
    await api.post('bots/secret', { name: SECRET[kind], value: secret.trim() });
    setSecret('');
  };
  const runTest = async () => {
    setTesting(true); setTest(null);
    try {
      await saveSecret();
      const result = await api.post<TestResult>('bots/test', { kind, places: isChat(kind) ? [] : list(places) });
      if (result.ok) say(result.message || 'Connected.'); else setTest(result);
    } catch (e) {
      setTest({ ok: false, message: (e as Error).message || 'The test did not finish.', recovery: 'Check that Noyce is running, then try again.' });
    } finally { setTesting(false); }
  };
  const save = async () => {
    setTried(true); setError('');
    if (Object.values(problems).some(Boolean)) return;
    setSaving(true);
    try {
      await saveSecret();
      await source.command({
        type: 'bot_connector_save', id: existing ? botId(existing) : '', kind, enabled: true, intake: existing?.intake ?? true,
        name: name.trim(), alias: word, agent: primary.agent, model: primary.model ?? '', effort: primary.effort ?? '',
        fallbacks: fallbacks.filter((choice) => choice.agent && choice.agent !== primary.agent),
        authorized_targets: list(places), allowed_users: list(people), trigger: phrase.trim(),
        poll_seconds: Number(poll) || 60, repo: repo.trim(), instructions: instructions.trim(),
        budget_usd: Number(budget), token_valid: true, open_prs: openPrs, while_off: whileOff,
        ...(askFirst === null ? {} : { ask_first: askFirst }),
      }, 'bot_connector_saved', 5000);
      if (memoryId && memory && memoryText !== memory.markdown) {
        await source.command({ type: 'bot_memory_save', bot_id: memoryId, memory_markdown: memoryText, expected_version: memory.version }, 'bot_memory_saved', 5000);
      }
      onDone();
    } catch (e) {
      setError(`Could not save the bot: ${(e as Error).message || 'Noyce did not answer'}. Nothing was lost; fix the problem and save again.`);
    } finally { setSaving(false); }
  };
  const memoryAction = (type: 'bot_memory_clear' | 'bot_memory_delete', reply: string) => acting.run(type, () => {
    setConfirm(null);
    return source.command({ type, bot_id: memoryId }, reply, 5000).then(loadMemory).catch((e: Error) => setError(`Could not change memory: ${reason(e, 'no answer')}. Nothing changed; try again.`));
  });
  const remove = () => acting.run('remove', async () => {
    if (!existing) return;
    setConfirm(null);
    await source.command({ type: 'bot_connector_delete', id: botId(existing) }, 'bot_connector_deleted', 5000)
      .then(onDone).catch((e: Error) => setError(`Could not remove the bot: ${reason(e, 'no answer')}. It is still here; try again.`));
  });
  const setFallback = (index: number, next: Choice) => setFallbacks((all) => all.map((choice, i) => (i === index ? next : choice)));

  const askShown = askFirst ?? (isChat(kind) && list(places).length > 0);
  const connected = kind === 'slack' ? setup?.slack.app_token_saved : kind === 'discord' ? setup?.discord?.token_saved : kind === 'github' ? setup?.github.token_saved || setup?.github.gh_signed_in : setup?.linear.key_saved || setup?.linear.env_key;
  return (
    <form className="auto-form bots-form" aria-label={existing ? `Edit ${botName(existing)}` : 'Add a bot'} onSubmit={(event) => { event.preventDefault(); void save(); }} noValidate>
      <h2>{existing ? botName(existing) : 'Add a bot'}</h2>

      <fieldset className="auto-form-section">
        <legend>Name</legend>
        <p className="auto-hint">People see this name on the bot's replies.</p>
        <div className="auto-field bots-pair">
          <div>
            <label htmlFor="bot-name">Name</label>
            <input id="bot-name" value={name} maxLength={40} placeholder="Reviewer" onChange={(event) => setName(event.target.value)} aria-invalid={Boolean(tried && problems.name)} />
            {show('name')}
          </div>
          <div>
            <label htmlFor="bot-alias">Word that picks it</label>
            <input id="bot-alias" value={alias} maxLength={30} placeholder="reviewer" onChange={(event) => setAlias(event.target.value)} aria-invalid={Boolean(tried && problems.alias)} />
            {show('alias')}
          </div>
        </div>
        <p className="auto-hint">Only needed when several bots share one {NAMES[kind]} account: a request that starts with this word goes to this bot. If nobody names a bot, the bot without a word answers; if every bot has one, the person is told the words to use and nothing runs.</p>
      </fieldset>

      <fieldset className="auto-form-section">
        <legend>Connect</legend>
        <p className="auto-hint">Where people ask. Noyce connects out to the service, so it needs no public address.</p>
        {!existing && (
          <div className="auto-choices bots-kinds" role="radiogroup" aria-label="Where people ask">
            {KINDS.map((option) => (
              <label key={option} className="auto-choice">
                <input type="radio" name="bot-kind" value={option} checked={kind === option} onChange={() => setKind(option)} />
                <span className="bots-kind-name"><BrandIcon brand={option} size={15} /><b>{NAMES[option]}</b></span>
              </label>
            ))}
          </div>
        )}
        {!existing && sameSource.length > 0 && <p className="auto-hint">This bot shares the {NAMES[kind]} connection with {sameSource.map(botName).join(', ')}.</p>}
        {kind === 'slack' && (
          <div className="auto-field">
            <ol className="bots-steps">
              <li>The quickest way: Settings, Slack, <b>Create the Slack app</b>. Noyce fills in the Slack app for you, then you paste two tokens and test them.</li>
              <li>Using an app you already have: turn on Socket Mode and create an app-level token with the <code>connections:write</code> scope. Paste it below.</li>
              <li>Give it these bot token scopes, then reinstall the app: {(setup?.slack.scopes ?? SLACK_SCOPES).map((scope) => <code key={scope}>{scope}</code>)}</li>
              <li>To show each bot's own name on replies, also add <code>{setup?.slack.name_scope ?? NAME_SCOPE}</code>. Without it, replies show your Slack app's name.</li>
              <li>Under Event Subscriptions, subscribe to the bot events {(setup?.slack.events ?? SLACK_EVENTS).map((event) => <code key={event}>{event}</code>)}. To allow direct messages, turn on the Messages tab in App Home.</li>
              <li>Save the bot token (it starts with xoxb-) in Settings, Slack. {setup?.slack.bot_token_saved ? 'It is saved.' : <b>It is not saved yet.</b>}</li>
              <li>Invite the bot to each channel where people will mention it.</li>
            </ol>
            <label htmlFor="bot-secret">App-level token {setup?.slack.app_token_saved && <small>(saved; paste a new one to replace it)</small>}</label>
            <PasswordInput id="bot-secret" autoComplete="off" placeholder="xapp-..." value={secret} onChange={(event) => setSecret(event.target.value)} />
          </div>
        )}
        {kind === 'discord' && (
          <div className="auto-field">
            <ol className="bots-steps">
              <li>Follow the steps in Settings, Discord: create an application in the Discord Developer Portal and paste its Application ID. The Message Content intent can stay off: Noyce reads mentions, direct messages and the <code>/noyce</code> command.</li>
              <li>Paste the bot token in Settings, Discord. {setup?.discord?.token_saved ? 'It is saved.' : <b>It is not saved yet.</b>}</li>
              <li>Add the bot to your server with {setup?.discord?.install_url ? <a href={setup.discord.install_url} target="_blank" rel="noreferrer">the install link</a> : 'the install link in Settings, Discord (ready once the Application ID is saved)'}. It asks for these permissions: {(setup?.discord?.permissions ?? []).map((name) => <code key={name}>{name}</code>)}</li>
              <li>People mention the bot, message it directly, or type <code>/noyce run</code>. Replies go in a thread for each request.</li>
            </ol>
          </div>
        )}
        {kind === 'github' && (
          <div className="auto-field">
            <p className="auto-hint">Noyce uses your GitHub CLI sign-in (run <code>gh auth login</code> in a terminal) or a token you paste here. {setup?.github.token_saved ? 'A token is saved.' : setup?.github.gh_signed_in ? 'The GitHub CLI is signed in.' : <b>Noyce is not signed in to GitHub yet.</b>} Replies are posted as this account and start with the bot's name.</p>
            <label htmlFor="bot-secret">Token (optional)</label>
            <PasswordInput id="bot-secret" autoComplete="off" placeholder="Leave empty to use the GitHub CLI sign-in" value={secret} onChange={(event) => setSecret(event.target.value)} />
          </div>
        )}
        {kind === 'linear' && (
          <div className="auto-field">
            <p className="auto-hint">Needs a Linear personal API key that can write comments (Linear, Settings, Security and access). {setup?.linear.key_saved ? 'A key is saved.' : setup?.linear.env_key ? 'Using the LINEAR_API_KEY set on this computer.' : <b>No key is saved yet.</b>} Replies are posted as the key's owner and start with the bot's name.</p>
            <label htmlFor="bot-secret">API key</label>
            <PasswordInput id="bot-secret" autoComplete="off" placeholder="lin_api_..." value={secret} onChange={(event) => setSecret(event.target.value)} />
          </div>
        )}
        <div className="auto-inline">
          <button type="button" className="btn" disabled={testing || (!connected && !secret.trim())} onClick={() => void runTest()}>{testing ? 'Testing...' : 'Test connection'}</button>
          {test && <p className="error" role="alert">{`${test.message} ${test.recovery ?? ''}`}</p>}
          <Toast of={toast} />
        </div>
      </fieldset>

      <fieldset className="auto-form-section">
        <legend>Where</legend>
        <p className="auto-hint">{isChat(kind) ? 'People mention the bot in a channel or message it directly.' : kind === 'github' ? 'Noyce checks these repositories for new comments that mention your account or use the bot\'s phrase.' : 'Noyce checks these teams for comments that mention you or use the bot\'s phrase, and for issues assigned to you.'}</p>
        {!isChat(kind) && (
          <div className="auto-field">
            <label htmlFor="bot-places">{kind === 'github' ? 'Repositories' : 'Team keys'}</label>
            <input id="bot-places" value={places} placeholder={kind === 'github' ? 'owner/name, owner/other' : 'ENG, OPS'} onChange={(event) => setPlaces(event.target.value)} aria-invalid={Boolean(tried && problems.places)} />
            {show('places')}
          </div>
        )}
        {!isChat(kind) && (
          <div className="auto-field bots-pair">
            <div>
              <label htmlFor="bot-phrase">Phrase that asks this bot (optional)</label>
              <input id="bot-phrase" value={phrase} placeholder="/review" onChange={(event) => setPhrase(event.target.value)} />
            </div>
            <div>
              <label htmlFor="bot-poll">Check every (seconds)</label>
              <input id="bot-poll" type="number" min={30} max={3600} value={poll} onChange={(event) => setPoll(event.target.value)} aria-invalid={Boolean(tried && problems.poll)} />
              {show('poll')}
            </div>
          </div>
        )}
        <div className="auto-field">
          <label htmlFor="bot-repo">Project folder</label>
          <div className="auto-inline">
            <input id="bot-repo" value={repo} placeholder="Full path to a project on this computer" onChange={(event) => setRepo(event.target.value)} aria-invalid={Boolean(tried && problems.repo)} />
            <button type="button" className="btn" onClick={() => { void source.chooseFolder().then((folder) => { if (folder) setRepo(folder); }).catch((e: Error) => setError(e.message)); }}>Browse</button>
          </div>
          {show('repo')}
        </div>
        <div className="auto-field">
          <label htmlFor="bot-agent">Agent</label>
          <AgentPicker id="bot-agent" label="Agent" value={primary} onChange={setPrimary} models={models} agents={agents} />
          <p className="auto-hint">{primary.agent.startsWith('cli:') ? 'The command gets the request on its input and its output is the answer. Set its model in the CLI profile.' : 'Each request gets its own chat and branch in a separate worktree, with this model and effort. The agent may edit files there without asking; commands follow the project\'s trust setting. A new mention in the same thread continues that chat and branch.'}</p>
        </div>
        <div className="auto-field">
          <span className="bots-label" id="bot-fallbacks">If the agent can't answer</span>
          <p className="auto-hint">Used in order when the agent is out of usage, not installed, not signed in, or fails to start. The same request goes to the next one, and the reply says which agent answered.</p>
          {fallbacks.map((choice, index) => (
            <div key={index} className="bots-fallback">
              <AgentPicker id={`bot-fallback-${index}`} label={`Fallback ${index + 1}`} value={choice} onChange={(next) => setFallback(index, next)} models={models} agents={agents} />
              <button type="button" className="btn quiet" aria-label={`Remove fallback ${index + 1}`} onClick={() => setFallbacks((all) => all.filter((_, i) => i !== index))}>Remove</button>
            </div>
          ))}
          <div className="auto-inline">
            {fallbacks.length < 4 && <button type="button" className="btn outline" onClick={() => setFallbacks((all) => [...all, { agent: AGENTS.find(([id]) => id !== primary.agent && !all.some((c) => c.agent === id))?.[0] ?? 'codex', model: '', effort: '' }])}>Add a fallback</button>}
            <button type="button" className="btn quiet" onClick={() => { void settingsOrder().then((order) => setFallbacks(order.filter((choice) => choice.agent !== primary.agent).slice(0, 4))).catch((e: Error) => setError(`Could not read your fallback order: ${reason(e, 'no answer')}. Try again, or add the agents here by hand.`)); }}>Use my order from Settings</button>
          </div>
        </div>
      </fieldset>

      <fieldset className="auto-form-section">
        <legend>Who can ask</legend>
        <p className="auto-hint">Everyone else gets a polite no, under the bot's name.</p>
        <div className="auto-field">
          <label htmlFor="bot-people">{kind === 'slack' ? 'Slack member IDs' : kind === 'discord' ? 'Discord user IDs' : kind === 'github' ? 'GitHub usernames' : 'Linear emails'}</label>
          <textarea id="bot-people" rows={2} value={people} placeholder={kind === 'slack' ? 'U012AB3CD (Profile, More, Copy member ID)' : kind === 'discord' ? '80351110224678912 (Developer Mode, right-click, Copy User ID)' : kind === 'github' ? 'octocat, hubot' : 'ada@example.com'} onChange={(event) => setPeople(event.target.value)} aria-invalid={Boolean(tried && problems.people)} />
          {show('people')}
        </div>
        {isChat(kind) && (
          <div className="auto-field">
            <label htmlFor="bot-places">Channels where anyone can ask (optional)</label>
            <input id="bot-places" value={places} placeholder={kind === 'slack' ? 'C012AB3CD' : 'Channel ID (right-click the channel, Copy Channel ID)'} onChange={(event) => setPlaces(event.target.value)} />
            <p className="auto-hint">For people who are not on your list, the agent works without web access.</p>
          </div>
        )}
        <div className="auto-field bots-switch-row">
          <div className="grow">
            <span className="bots-label" id="bot-ask-first">Ask me first</span>
            <p className="auto-hint">{askShown ? (kind === 'discord' ? 'Every request waits for approval before an agent starts: in Noyce, or with the Approve button in Discord from someone on your list.' : 'Every request waits for your approval in Noyce before an agent starts.') : 'Requests from people allowed here start right away. You can stop any run from Activity.'}</p>
            {isChat(kind) && list(places).length > 0 && askFirst === null && <p className="auto-hint">This is on because anyone in an open channel can ask, including people you have not listed.</p>}
          </div>
          <Switch on={askShown} label="Ask me first" onChange={setAskFirst} />
        </div>
        <div className="auto-field">
          <label htmlFor="bot-while-off">Requests made while Noyce was off</label>
          <Select id="bot-while-off" aria-label="Requests made while Noyce was off" value={whileOff} onValueChange={(value) => setWhileOff(value as WhileOff)}>
            <SelectOption value="run_recent">Run if under 12 hours old</SelectOption>
            <SelectOption value="ask_again">Always ask again</SelectOption>
          </Select>
          <p className="auto-hint">When Noyce starts, it finds what people asked while it was off. Older requests, or all of them with "Always ask again", get one reply asking the person to mention the bot again.</p>
        </div>
      </fieldset>

      <fieldset className="auto-form-section">
        <legend>Pull requests</legend>
        <p className="auto-hint">Noyce, not the agent, commits the changes, pushes only the request's own branch and opens a draft pull request. A follow-up in the same thread updates it. Merging stays with you.</p>
        <div className="auto-field">
          <label htmlFor="bot-prs">Open pull requests</label>
          <Select id="bot-prs" aria-label="Open pull requests" value={openPrs} onValueChange={(value) => setOpenPrs(value as OpenPrs)}>
            <SelectOption value="never">Never</SelectOption>
            <SelectOption value="when_asked">When asked, like "open a PR"</SelectOption>
            <SelectOption value="always">Always, when files change</SelectOption>
          </Select>
          {primary.agent.startsWith('cli:') && <p className="auto-hint">CLI profiles answer without a branch of their own, so they never open pull requests.</p>}
        </div>
      </fieldset>

      <fieldset className="auto-form-section">
        <legend>Instructions</legend>
        <p className="auto-hint">What this bot should always do or avoid. Only you can change these; messages from {NAMES[kind]} can't.</p>
        <div className="auto-field">
          <label htmlFor="bot-instructions">Instructions</label>
          <textarea id="bot-instructions" rows={3} value={instructions} placeholder="Answer questions about this project. Do not change files unless asked." onChange={(event) => setInstructions(event.target.value)} />
        </div>
        <div className="auto-field">
          <label htmlFor="bot-budget">Spending limit per request (USD)</label>
          <input id="bot-budget" type="number" min="0.01" step="0.01" value={budget} onChange={(event) => setBudget(event.target.value)} aria-invalid={Boolean(tried && problems.budget)} />
          {show('budget')}
          <p className="auto-hint">Noyce stops the agent when its observed usage reaches this amount. Usage can arrive late, so it can go slightly over.</p>
        </div>
        <div className="auto-field">
          <label htmlFor="bot-memory">Memory</label>
          <p className="auto-hint">Notes the bot keeps between requests. Secrets are removed before saving.{memory?.updated ? ` Last updated ${new Date(memory.updated * 1000).toLocaleString()} · ${memory.notes} notes` : ''}</p>
          {!memoryId ? <p className="auto-hint">Memory starts with the bot's first request.</p> : memoryFailed ? <LoadError what="this bot's memory" onRetry={loadMemory} /> : <textarea id="bot-memory" rows={4} value={memoryText} onChange={(event) => setMemoryText(event.target.value)} />}
          {memoryId && (
            <div className="bots-memory-actions">
              <button type="button" className="btn outline" disabled={acting.busy('export')} onClick={() => void acting.run('export', () => source.command({ type: 'bot_memory_export', bot_id: memoryId }, 'bot_memory_exported', 5000).then((reply) => setExported(typeof reply.markdown === 'string' ? reply.markdown : '')).catch((e: Error) => setError(e.message)))}>{acting.busy('export') ? 'Exporting...' : 'Export memory'}</button>
              <span className="grow" />
              {confirm === 'clear' || confirm === 'delete' ? (
                <span className="bots-confirm" role="group" aria-label="Confirm">
                  {confirm === 'clear' ? 'Clear all notes?' : 'Delete this bot\'s memory and its history?'}
                  <button type="button" className="btn danger" onClick={() => void memoryAction(confirm === 'clear' ? 'bot_memory_clear' : 'bot_memory_delete', confirm === 'clear' ? 'bot_memory_cleared' : 'bot_memory_deleted')}>{confirm === 'clear' ? 'Clear' : 'Delete'}</button>
                  <button type="button" className="btn" onClick={() => setConfirm(null)}>Keep</button>
                </span>
              ) : (
                <>
                  <button type="button" className="btn quiet danger-text" disabled={acting.busy()} onClick={() => setConfirm('clear')}>{acting.busy('bot_memory_clear') ? 'Clearing...' : 'Clear memory'}</button>
                  <button type="button" className="btn quiet danger-text" disabled={acting.busy()} onClick={() => setConfirm('delete')}>{acting.busy('bot_memory_delete') ? 'Deleting...' : 'Delete memory'}</button>
                </>
              )}
            </div>
          )}
          {exported && <pre className="automation-prompt" aria-label="Exported memory">{exported}</pre>}
        </div>
      </fieldset>

      {error && <p className="error" role="alert">{error}</p>}
      {existing && <p className="auto-hint">Changes apply to the next request. Requests already running keep the settings they started with.</p>}
      <div className="auto-form-footer">
        {existing && (confirm === 'remove' ? (
          <span className="bots-confirm" role="group" aria-label="Confirm removing the bot">
            Remove {botName(existing)}? Its memory stays until you delete it.
            <button type="button" className="btn danger" onClick={() => void remove()}>Remove</button>
            <button type="button" className="btn" onClick={() => setConfirm(null)}>Keep</button>
          </span>
        ) : <button type="button" className="btn quiet danger-text" disabled={acting.busy('remove')} onClick={() => setConfirm('remove')}>{acting.busy('remove') ? 'Removing...' : 'Remove bot'}</button>)}
        <span className="grow" />
        <button type="button" className="btn" onClick={onDone}>Cancel</button>
        <button type="submit" className="btn primary" disabled={saving}>{saving ? 'Saving...' : existing ? 'Save' : 'Save and turn on'}</button>
      </div>
    </form>
  );
}
