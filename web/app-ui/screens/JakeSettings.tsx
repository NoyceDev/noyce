// Settings > Jake: what he watches, what goes to which project, and what he may do without asking.
import { useCallback, useEffect, useState, type FormEvent, type InputHTMLAttributes, type ReactNode } from 'react';
import { askJake, type JakeAccount, type JakeMachines, type JakeState } from '../data/jake';
import { announceChange, useDataChanged } from '../data/changes';
import { useKept } from '../data/kept';
import { NEEDS_KEY } from '../data/jake-sealed';
import type { Model, Source } from '../data/source';
import { AskButton, Confirm, useUndo } from '../ui/Confirm';
import { agentName } from '../ui/format';
import { Icon } from '../ui/Icon';
import { ClearChat } from '../ui/jake/ClearChat';
import { LoadingState } from '../ui/Skeleton';
import { Select, SelectOption } from '../ui/Select';
import { SectionHelp } from '../ui/SectionHelp';
import { SkSettings } from '../ui/Skeleton';
import { JakeComputers } from './JakeComputers';
import { JakeDevices } from './JakeDevices';
import { JakeKeep } from './JakeKeep';
import { JakeProjects } from './JakeProjects';
import { AdvancedArea, Group, Row, Switch } from './Settings';

type Mapping = { source: string; key: string; project_id: string };
type Rule = { source: string | null; project_id: string | null; label: string | null };
type Use = { template: string; step: string | null };
export type JakeSettings = {
  enabled: boolean; on_phone: boolean; sources: string[]; mappings: Mapping[]; auto_start: Rule[]; templates: Record<string, string>;
  chat_agent: string | null; chat_model: string | null; agent_order: string[]; claude_for: Use[]; daily_auto_start_cap: number; min_left_pct: number; concurrency: number; step_timeout_minutes: number;
  task_cap_input_tokens: number | null; day_cap_input_tokens: number | null; alerts: { scope: string; input_tokens: number | null; cost_usd: number | null }[];
  trusted: Record<string, string>; nudges: boolean; refines?: boolean; /** Absent from a computer with an older Noyce, which always tells. */ tells_checks?: boolean; /** HH:MM:SS. */ morning_at: string | null; /** Parts of the good morning they do not want. */ morning_without?: string[]; keep_days?: number | null; talks_in: { place: string }[]; stay: boolean;
  /** Chats with full access he may write in. */ writes_in?: { chat: string; title: string; since: string }[];
};
type Place = { id: string; name: string };

const TICKETS: [id: string, name: string, key: string][] = [['linear', 'Linear', 'Team, such as NOY'], ['github', 'GitHub', 'owner/repo'], ['gitlab', 'GitLab', 'gitlab.com/group/app'], ['jira', 'Jira', 'Project, such as SHOP']];
export const SOURCES: [string, string, string][] = [['linear', 'Linear', 'Tickets assigned to you'], ['github', 'GitHub', 'Issues and reviews waiting for you'], ['gitlab', 'GitLab', 'Issues and reviews waiting for you'], ['bitbucket', 'Bitbucket', 'Reviews waiting for you'], ['jira', 'Jira', 'Tickets assigned to you'], ['ci', 'Checks', 'When checks on your branches fail or pass']];
/** What a good morning can have in it (MorningPart in crates/core/src/jake/morning.rs), in the order he says it. */
const MORNING: [id: string, name: string, desc: string][] = [
  ['finished', 'Finished work', 'What waits for your yes.'],
  ['checks', 'Failing checks', 'Pull requests and branches whose checks failed.'],
  ['automations', 'Automations', 'Which ran, failed, did not start or wait for you, and which run today.'],
  ['conflicts', 'Merge conflicts', 'His branches that no longer merge.'],
  ['reviews', 'Reviews and questions', 'What others wait for from you.'],
  ['mail', 'Mail', 'Who waits for an answer.'],
  ['tickets', 'Tickets', 'What he can take on.'],
  ['day', 'Your day', 'Calendar and reminders.'],
];
const HOW: [string, string][] = [['implement_only', 'Do it'], ['fix', 'Do it, then have another agent check it'], ['investigate_only', 'Look into it']];
const SENDS: [id: string, name: string][] = [
  ['draft_pr_early', 'Open draft pull requests'], ['pr_ready', 'Open pull requests for review'], ['pr_comment', 'Comment on pull requests'], ['issue_comment', 'Comment on tickets'], ['event', 'Put things in my calendar'],
];
/** Days he keeps messages. */
const KEEPS: [number, string][] = [[7, 'After a week'], [30, 'After a month'], [90, 'After 3 months'], [365, 'After a year']];
const AGENTS = ['codex', 'antigravity', 'opencode', 'claude-code'];
const nameOf = (id: string) => TICKETS.find(([it]) => it === id)?.[1] ?? id;

const NO_ACCOUNTS: JakeAccount[] = [];
const NO_MACHINES: JakeMachines = {};

export function JakeSettings({ source, connected, onOpen, onMeet }: { source: Source; /** Shows his introduction again. */ onMeet: () => void; /** Whether each service is signed in, by its page here. */ connected: Record<string, string | undefined>; onOpen: (section: 'Linear' | 'GitHub' | 'GitLab' | 'Bitbucket' | 'Jira' | 'Slack' | 'Discord') => void }) {
  const [state, take] = useKept<JakeState | null>(source, 'settings of jake', null);
  const [places, setPlaces] = useState<Place[]>([]);
  const [error, setError] = useState('');
  const [models, setModels] = useState<Model[]>([]);
  const [asking, setAsking] = useState<{ action: string; name: string } | null>(null);
  const undo = useUndo();
  const undoStart = useUndo();
  const value = (state?.settings ?? null) as unknown as JakeSettings | null;
  const accounts = state?.accounts ?? NO_ACCOUNTS;
  const machines = state?.machines ?? NO_MACHINES;
  const away = state?.away ?? '';
  const keyed = state?.keyed === true;
  const load = useCallback(() => {
    setError('');
    askJake(source, 'state', { looks: true }).then(take, (e: Error) => setError(e.message));
    source.projects().then((all) => setPlaces(all.flatMap((it) => (it.id ? [{ id: it.id, name: it.name }] : []))), () => undefined);
  }, [source, take]);
  useEffect(load, [load]);
  useEffect(() => { source.models().then(setModels, () => undefined); }, [source]);
  useDataChanged(source, ['jake'], load);
  const ask = (op: string, more: Record<string, unknown>) => { setError(''); return askJake(source, op, more).then(take, (e: Error) => setError(e.message)); };
  const set = (patch: Partial<JakeSettings>) => { take((it) => it && { ...it, settings: { ...it.settings, ...patch } as JakeState['settings'] }); return ask('settings', { settings: patch }).then(() => undefined); };
  // A device without his key reads nothing of him. It can ask to be let in, and looks every few
  // seconds whether it was.
  const locked = !value && error === NEEDS_KEY;
  useEffect(() => {
    if (!locked) return undefined;
    const timer = setInterval(() => {
      askJake(source, 'state').then((state) => { setError(''); take(state); announceChange(source, ['jake']); }, () => undefined);
    }, 4000);
    return () => clearInterval(timer);
  }, [locked, source]);
  if (locked) return <><p className="set-desc" role="status">{NEEDS_KEY}</p><JakeDevices source={source} /></>;
  if (!value) return <LoadingState loading={!error} error={error} what="Jake’s settings" onRetry={load} skeleton={<SkSettings rows={5} />} />;

  const phone = source.kind === 'account';
  const place = (id: string | null) => places.find((it) => it.id === id)?.name ?? (id ? 'A project that is gone' : 'any project');
  const all = SENDS.every(([id]) => value.trusted[id]);
  const trust = (action: string, on: boolean) => ask('trust', { action, on, confirmed: on });
  const claude = value.claude_for.length > 0;
  const watched = value.sources.includes('ci');
  const tells = value.tells_checks ?? true;
  const without = value.morning_without ?? [];
  const his = models.filter((it) => it.agent === value.chat_agent);
  const daily = value.alerts.find((it) => it.scope === 'day')?.input_tokens ?? null;
  return (
    <>
      {(error || away) && <p className="error" role="alert">{error || away}</p>}
      <SectionHelp doc="jake" topic="Jake">What he can do, what waits for your yes, and his limits.</SectionHelp>
      <Group>
        <Row title="Take on tickets" desc="Off, he still answers and reminds you."><Switch label="Take on tickets" on={value.enabled} onChange={(enabled) => void set({ enabled })} /></Row>
        <Row title="On my phone" desc={phone ? 'Changed at your computer.' : keyed ? 'Text him from your phone. Only your devices that have his key can read him.' : 'Text him from your phone. Every device that is signed in to your Noyce account can then read him.'}><Switch label="On my phone" on={value.on_phone} disabled={phone} onChange={(on_phone) => void set({ on_phone })} /></Row>
        <Row title="Thinks with">
          <Select aria-label="Agent he thinks with" value={value.chat_agent ?? ''} onValueChange={(it) => void set({ chat_agent: it || null, chat_model: null })}>
            <SelectOption value="">Whoever has room</SelectOption>
            {AGENTS.map((it) => <SelectOption key={it} value={it}>{agentName(it)}</SelectOption>)}
          </Select>
        </Row>
        {value.chat_agent && his.length > 0 && (
          <Row title="Model">
            <Select aria-label="Model he thinks with" value={value.chat_model ?? ''} onValueChange={(it) => void set({ chat_model: it || null })}>
              <SelectOption value="">{agentName(value.chat_agent)}’s default</SelectOption>
              {value.chat_model && !his.some((it) => it.id === value.chat_model) && <SelectOption value={value.chat_model}>{value.chat_model}</SelectOption>}
              {his.map((it) => <SelectOption key={it.id} value={it.id}>{it.name}</SelectOption>)}
            </Select>
          </Row>
        )}
      </Group>

      <Group title="Speaks up">
        <Row title="Failing checks" desc={watched ? 'A message each time checks on your branches fail.' : 'He does not look at checks. Turn on Checks under Watches first.'}><Switch label="Tell me about failing checks" on={watched && tells} disabled={!watched} onChange={(tells_checks) => void set({ tells_checks })} /></Row>
        <Row title="Things you may have forgotten" desc="Reviews and questions waiting for you, and what you said you’d do."><Switch label="Things you may have forgotten" on={value.nudges} onChange={(nudges) => void set({ nudges })} /></Row>
        <Row title="Offer to refine new work" desc="He asks before new work starts. Only on your yes does he read the project and put the work more clearly, and you approve that before it starts. Uses extra tokens."><Switch label="Offer to refine new work" on={value.refines ?? false} onChange={(refines) => void set({ refines })} /></Row>
      </Group>

      <Group title="Good morning">
        <Row title="Say good morning" desc="A message with what the day has and what waits for you.">
          <Switch label="Good morning" on={value.morning_at !== null} onChange={(on) => void set({ morning_at: on ? '08:30:00' : null })} />
        </Row>
        {value.morning_at && <>
          <Row title="At"><Clock label="Good morning at" value={value.morning_at.slice(0, 5)} onSave={(it) => void set({ morning_at: `${it}:00` })} /></Row>
          {MORNING.map(([id, name, desc]) => (
            <Row key={id} title={name} desc={desc}><Switch label={`${name} in the good morning`} on={!without.includes(id)} onChange={(on) => void set({ morning_without: on ? without.filter((it) => it !== id) : [...without, id] })} /></Row>
          ))}
        </>}
      </Group>

      <Group title="Chat">
        <Row title="Delete old messages" desc="Important messages always stay.">
          <Select aria-label="Delete old messages" value={String(value.keep_days ?? '')} onValueChange={(it) => void set({ keep_days: it ? Number(it) : null })}>
            <SelectOption value="">Never</SelectOption>
            {KEEPS.map(([days, name]) => <SelectOption key={days} value={String(days)}>{name}</SelectOption>)}
            {value.keep_days && !KEEPS.some(([days]) => days === value.keep_days) && <SelectOption value={String(value.keep_days)}>After {value.keep_days} days</SelectOption>}
          </Select>
        </Row>
        <Row title="Clear chat" desc="Starts again with an empty conversation."><ClearChat source={source} className="btn sm outline" /></Row>
      </Group>

      <Group title="Text him from">
        {(['Slack', 'Discord'] as const).map((name) => <TalkPlace key={name} name={name} source={source} phone={phone} on={value.talks_in.some((it) => it.place === name.toLowerCase())} missing={connected[name] === 'Not connected'} onOpen={() => onOpen(name)} onRemove={() => void ask('unlink', { place: name.toLowerCase() })} />)}
      </Group>

      <Desk source={source} phone={phone} accounts={accounts} onState={take} onRemove={(id) => void ask('disconnect', { id })} />

      <JakeKeep source={source} machines={machines} onState={take} />

      <JakeComputers source={source} machines={machines} stay={value.stay} onState={take} />

      <JakeProjects source={source} />

      <Group title="Watches">
        {SOURCES.map(([id, name, desc]) => {
          const page = id === 'ci' ? 'GitHub' : name;
          const on = value.sources.includes(id);
          const missing = connected[page] === 'Not connected' && id !== 'ci' && id !== 'github';
          return (
            <Row key={id} title={name} desc={missing ? 'Not connected yet.' : desc}>
              {missing && !on ? <button type="button" className="btn sm outline" aria-label={`Connect ${name}`} onClick={() => onOpen(page as 'Linear')}>Connect</button>
                : <Switch label={`Watch ${name}`} on={on} onChange={(yes) => void set({ sources: yes ? [...value.sources, id] : value.sources.filter((it) => it !== id) })} />}
            </Row>
          );
        })}
      </Group>

      <Group title="Tickets and projects">
        {value.mappings.map((it) => (
          <Row key={`${it.source} ${it.key}`} title={it.key} desc={`${nameOf(it.source)}, in ${place(it.project_id)}`}>
            <Select aria-label={`What to do with ${it.key}`} value={value.templates[it.project_id] ?? 'implement_only'} onValueChange={(how) => void set({ templates: { ...value.templates, [it.project_id]: how } })}>
              {HOW.map(([id, name]) => <SelectOption key={id} value={id}>{name}</SelectOption>)}
            </Select>
            <Remove name={it.key} onClick={() => { undo.offer(`Removed ${it.key}.`, () => void set({ mappings: value.mappings })); void set({ mappings: value.mappings.filter((other) => other !== it) }); }} />
          </Row>
        ))}
        {undo.line}
        <AddMapping places={places} onAdd={(it) => set({ mappings: [...value.mappings.filter((other) => other.source !== it.source || other.key.toLowerCase() !== it.key.toLowerCase()), it] })} />
      </Group>

      <Group title="Starts without asking">
        {value.auto_start.map((it, at) => {
          const what = it.source === 'ci' ? 'Failed checks on a main branch' : `${it.source ? nameOf(it.source) : 'All'} tickets${it.label ? ` labelled ${it.label}` : ''}`;
          return <Row key={at} title={what} desc={`In ${place(it.project_id)}`}><Remove name={what} onClick={() => { undoStart.offer(`Removed: ${what}.`, () => void set({ auto_start: value.auto_start })); void set({ auto_start: value.auto_start.filter((_, i) => i !== at) }); }} /></Row>;
        })}
        {undoStart.line}
        <AddRule places={places} onAdd={(it) => set({ auto_start: [...value.auto_start, it] })} />
        {value.auto_start.length > 0 && <Count title="Most in a day" value={value.daily_auto_start_cap} min={0} max={100} onSave={(it) => set({ daily_auto_start_cap: it ?? 5 })} />}
      </Group>

      <Group title="Sends without asking">
        {SENDS.map(([id, name]) => <Row key={id} title={name}><Switch label={name} on={Boolean(value.trusted[id])} disabled={phone && !value.trusted[id]} onChange={(on) => { if (on) setAsking({ action: id, name }); else void trust(id, false); }} /></Row>)}
        <Row title="Everything" desc={phone ? 'Turned on at your computer.' : 'Mail and invitations still wait for your yes.'}><Switch label="Everything" on={all} disabled={phone && !all} onChange={(on) => { if (on) setAsking({ action: 'everything', name: 'Everything' }); else void trust('everything', false); }} /></Row>
      </Group>

      {(value.writes_in ?? []).length > 0 && (
        <Group title="Writes in chats with full access">
          {value.writes_in!.map((it) => <Row key={it.chat} title={it.title} desc="The agent there does everything without asking. Removed, he asks you again."><Remove name={it.title} onClick={() => void set({ writes_in: value.writes_in!.filter((other) => other.chat !== it.chat) })} /></Row>)}
        </Group>
      )}

      <Group><Row title="Meet Jake again" desc="His introduction, with what you chose."><button type="button" className="btn sm outline" onClick={() => void ask('settings', { settings: { met: false } }).then(onMeet)}>Show</button></Row></Group>

      <AdvancedArea open={claude}>
        <Group>
          <Row title="Claude Code works on tickets" desc="Otherwise only your other agents do."><Switch label="Claude Code works on tickets" on={claude} onChange={(on) => void set({ claude_for: on ? [...HOW.map(([id]) => id), 'review'].map((template) => ({ template, step: null })) : [] })} /></Row>
          <Count title="Agents at the same time" value={value.concurrency} min={1} max={3} onSave={(it) => set({ concurrency: it ?? 1 })} />
          <Count title="Leave this much of a limit" unit="%" value={value.min_left_pct} min={0} max={100} onSave={(it) => set({ min_left_pct: it ?? 15 })} />
          <Count title="Longest step" unit="min" value={value.step_timeout_minutes} min={1} max={1440} onSave={(it) => set({ step_timeout_minutes: it ?? 45 })} />
          <Count title="Tell me when a day passes" unit="tokens" none value={daily} min={1} onSave={(it) => set({ alerts: [...value.alerts.filter((a) => a.scope !== 'day'), ...(it ? [{ scope: 'day', input_tokens: it, cost_usd: null }] : [])] })} />
          <Count title="Stop a ticket at" unit="tokens" none value={value.task_cap_input_tokens} min={1} onSave={(it) => set({ task_cap_input_tokens: it })} />
          <Count title="Stop the day at" unit="tokens" none value={value.day_cap_input_tokens} min={1} onSave={(it) => set({ day_cap_input_tokens: it })} />
        </Group>
      </AdvancedArea>

      {asking && <Confirm tone="primary" title={`${asking.name}: without asking?`} body="Jake will do this on his own and tell you afterwards." action="Trust Jake"
        onCancel={() => setAsking(null)} onConfirm={async () => { await trust(asking.action, true); setAsking(null); }} />}
    </>
  );
}

/** Where a provider makes app passwords. */
const APP_PASSWORDS: Record<string, string> = {
  'gmail.com': 'https://myaccount.google.com/apppasswords', 'icloud.com': 'https://account.apple.com/account/manage', 'me.com': 'https://account.apple.com/account/manage',
  'yahoo.com': 'https://login.yahoo.com/account/security', 'fastmail.com': 'https://app.fastmail.com/settings/security',
};
const NEW = { name: '', user: '', password: '', imap: '', smtp: '', caldav: '', link: '' };

/** Calendars and mailboxes: a mail address with an app password, or a calendar's private link. */
function Desk({ source, phone, accounts, onState, onRemove }: { source: Source; phone: boolean; accounts: JakeAccount[]; onState: (state: JakeState) => void; onRemove: (id: string) => void }) {
  const [adding, setAdding] = useState<'mail' | 'link' | null>(null);
  const [typed, setTyped] = useState(NEW);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const close = () => { setAdding(null); setTyped(NEW); setError(''); };
  const has = ({ mail, calendars, read_only }: JakeAccount) => {
    const list = calendars.join(', ');
    if (!calendars.length) return 'Mail. Add its calendar with a link.';
    return `${mail ? 'Mail and calendar' : 'Calendar'}${list && mail ? `: ${list}` : ''}${read_only ? ', read only' : ''}`;
  };
  const field = (key: keyof typeof NEW, label: string, more: InputHTMLAttributes<HTMLInputElement> = {}) => (
    <label className="jake-field"><span>{label}</span><input className="input" name={key} value={typed[key]} onChange={(e) => { setTyped({ ...typed, [key]: e.target.value }); setError(''); }} autoCapitalize="none" autoCorrect="off" spellCheck={false} readOnly={busy} {...more} /></label>
  );
  const connect = (e: FormEvent) => {
    e.preventDefault();
    if (busy) return;
    setBusy(true);
    setError('');
    askJake(source, 'connect', typed).then((state) => { onState(state); close(); }, (why: Error) => setError(why.message)).finally(() => setBusy(false));
  };
  const page = APP_PASSWORDS[typed.user.split('@')[1]?.trim().toLowerCase() ?? ''];
  return (
    <Group title="Calendar and mail">
      {accounts.map((it) => <Row key={it.id} title={it.name} desc={has(it)}><Remove name={it.name} ask={{ title: `Remove ${it.name}?`, body: 'Jake stops reading it, and its saved password or link is deleted everywhere he keeps it. Your mail and calendar themselves do not change.' }} onClick={() => onRemove(it.id)} /></Row>)}
      {adding ? (
        <form className="set-row jake-desk" aria-label={adding === 'mail' ? 'Add mail and calendar' : 'Add a calendar link'} aria-busy={busy} onSubmit={connect}>
          {adding === 'mail' ? <>
            {field('user', 'Mail address', { type: 'email', required: true, autoFocus: true, autoComplete: 'email', inputMode: 'email' })}
            {field('password', 'App password', { type: 'password', required: true, autoComplete: 'off', 'aria-describedby': 'jake-app-password' })}
            <p id="jake-app-password" className="set-desc">Not your usual password: one your provider makes for a single app.{page && <> <a href={page} target="_blank" rel="noreferrer">Make one</a></>}</p>
            {field('name', 'Your name on mail (optional)', { autoComplete: 'name', autoCapitalize: 'words' })}
            <details><summary>Servers</summary>
              <p className="set-desc">Only when Noyce does not know your provider.</p>
              {field('imap', 'Reads mail (IMAP)', { placeholder: 'imap.example.com' })}
              {field('smtp', 'Sends mail (SMTP)', { placeholder: 'smtp.example.com' })}
              {field('caldav', 'Calendar (CalDAV)', { placeholder: 'https://dav.example.com', inputMode: 'url' })}
            </details>
          </> : <>
            {field('link', 'Private calendar link', { type: 'password', required: true, autoFocus: true, autoComplete: 'off', 'aria-describedby': 'jake-link' })}
            <p id="jake-link" className="set-desc">The secret address in iCal format, from your calendar’s settings in Google, Outlook or another service. Jake can read it, not change it.</p>
            {field('name', 'Name (optional)', { placeholder: 'Work', autoCapitalize: 'words' })}
          </>}
          {error && <p className="error" role="alert">{error}</p>}
          <div className="jake-desk-foot">
            <button type="button" className="btn sm" disabled={busy} onClick={close}>Cancel</button>
            <button type="submit" className="btn sm primary" disabled={busy}>{busy ? 'Connecting' : 'Connect'}</button>
          </div>
        </form>
      ) : (
        <Row title={accounts.length ? 'Add another' : 'What is on, who wrote'} desc={phone ? 'Connected at your computer.' : 'He reads it when you ask. What he sends or changes waits for your yes.'}>
          {!phone && <><button type="button" className="btn sm outline" aria-label="Add mail and calendar" onClick={() => setAdding('mail')}><Icon name="mail" size={14} />Mail</button><button type="button" className="btn sm outline" aria-label="Add a calendar link" onClick={() => setAdding('link')}><Icon name="calendar" size={14} />Link</button></>}
        </Row>
      )}
    </Group>
  );
}

/** Slack or Discord: linked with a code the person sends their bot, so nobody else gets through. */
function TalkPlace({ name, source, phone, on, missing, onOpen, onRemove }: { name: string; source: Source; phone: boolean; on: boolean; missing: boolean; onOpen: () => void; onRemove: () => void }) {
  const [code, setCode] = useState('');
  const [error, setError] = useState('');
  useEffect(() => { if (on) setCode(''); }, [on]);
  const link = () => { setError(''); askJake<{ code: string }>(source, 'link', { place: name.toLowerCase() }).then((it) => setCode(it.code), (e: Error) => setError(e.message)); };
  const desc = error || (on ? 'Linked to you alone.' : code ? `Send your ${name} bot this in a direct message, within ten minutes.` : missing ? 'Needs your own bot there first.' : phone ? 'Linked at your computer.' : 'In a direct message with your bot.');
  return (
    <Row title={name} desc={<span role="status">{desc}</span>}>
      {on ? <Remove name={name} ask={{ title: `Unlink ${name}?`, body: `Jake stops answering you in ${name}. To link it again you send your bot a new code.` }} onClick={onRemove} />
        : code ? <output className="jake-code" aria-label={`Code for ${name}`}>jake {code}</output>
          : missing ? <button type="button" className="btn sm outline" aria-label={`Set up ${name}`} onClick={onOpen}>Set up</button>
            : !phone && <button type="button" className="btn sm outline" aria-label={`Link ${name}`} onClick={link}>Link</button>}
    </Row>
  );
}

/** Removes a row: at once, or after `ask` when it cannot be brought back. */
function Remove({ name, ask, onClick }: { name: string; ask?: { title: string; body: string }; onClick: () => void }) {
  const button = { className: 'icon-btn danger', 'aria-label': `Remove ${name}`, children: <Icon name="trash" size={15} /> };
  if (!ask) return <button type="button" title="Remove" {...button} onClick={onClick} />;
  return <AskButton {...button} tip="Remove" title={ask.title} body={ask.body} action="Remove" onConfirm={onClick} />;
}

/** A time of day, saved when the person leaves it: half of a typed one is a time too. */
export function Clock({ label, value, onSave }: { label: string; value: string; onSave: (value: string) => void }) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const save = () => { if (!text) setText(value); else if (text !== value) onSave(text); };
  return <input className="auto-time" type="time" aria-label={label} value={text} onChange={(e) => setText(e.target.value)} onBlur={save} onKeyDown={(e) => { if (e.key === 'Enter') save(); }} />;
}

/** A number, saved when the person leaves it. */
export function Count({ title, unit, value, min, max, none, onSave }: { title: string; unit?: string; value: number | null; min: number; max?: number; /** Empty means no such figure. */ none?: boolean; onSave: (value: number | null) => void }) {
  const [text, setText] = useState(String(value ?? ''));
  useEffect(() => setText(String(value ?? '')), [value]);
  const save = () => {
    const typed = text.trim() === '' ? null : Math.min(Math.max(Math.round(Number(text)), min), max ?? Number.MAX_SAFE_INTEGER);
    if ((typed === null && !none) || Number.isNaN(typed)) { setText(String(value ?? '')); return; }
    setText(String(typed ?? ''));
    if (typed !== value) onSave(typed);
  };
  return <Row title={title}><label className="wk-num"><span className="sr-only">{title}</span><input type="number" min={min} max={max} value={text} placeholder={none ? 'Never' : undefined} onChange={(e) => setText(e.target.value)} onBlur={save} onKeyDown={(e) => { if (e.key === 'Enter') save(); }} />{unit}</label></Row>;
}

function Places({ value, any, places, onChange }: { value: string; any?: string; places: Place[]; onChange: (id: string) => void }): ReactNode {
  return <Select aria-label="Project" value={value} onValueChange={onChange}><SelectOption value="">{any ?? 'Project'}</SelectOption>{places.map((it) => <SelectOption key={it.id} value={it.id}>{it.name}</SelectOption>)}</Select>;
}

function AddMapping({ places, onAdd }: { places: Place[]; onAdd: (it: Mapping) => Promise<void> }) {
  const [from, setFrom] = useState('linear');
  const [key, setKey] = useState('');
  const [project, setProject] = useState('');
  const hint = TICKETS.find(([id]) => id === from)?.[2] ?? '';
  return (
    <form className="set-row jake-add" onSubmit={(e) => { e.preventDefault(); void onAdd({ source: from, key: key.trim(), project_id: project }).then(() => setKey('')); }}>
      <Select aria-label="Where the tickets are" value={from} onValueChange={setFrom}>{TICKETS.map(([id, name]) => <SelectOption key={id} value={id}>{name}</SelectOption>)}</Select>
      <input className="input" aria-label={hint} placeholder={hint} value={key} onChange={(e) => setKey(e.target.value)} />
      <Places value={project} places={places} onChange={setProject} />
      <button type="submit" className="btn sm outline" disabled={!key.trim() || !project}>Add</button>
    </form>
  );
}

function AddRule({ places, onAdd }: { places: Place[]; onAdd: (it: Rule) => Promise<void> }) {
  const [from, setFrom] = useState('');
  const [label, setLabel] = useState('');
  const [project, setProject] = useState('');
  return (
    <form className="set-row jake-add" onSubmit={(e) => { e.preventDefault(); void onAdd({ source: from || null, label: (from !== 'ci' && label.trim()) || null, project_id: project || null }).then(() => setLabel('')); }}>
      <Select aria-label="Tickets from" value={from} onValueChange={setFrom}><SelectOption value="">Anywhere</SelectOption>{TICKETS.map(([id, name]) => <SelectOption key={id} value={id}>{name}</SelectOption>)}<SelectOption value="ci">Failed checks</SelectOption></Select>
      {from !== 'ci' && <input className="input" aria-label="Label, or empty for all" placeholder="Label (optional)" value={label} onChange={(e) => setLabel(e.target.value)} />}
      <Places value={project} any="Any project" places={places} onChange={setProject} />
      <button type="submit" className="btn sm outline">Add</button>
    </form>
  );
}
