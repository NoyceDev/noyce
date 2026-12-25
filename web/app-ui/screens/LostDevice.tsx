// "Lost a device?": in every list of devices. One step ends its sign-in and takes it off Remote
// on every computer (data/lost-device.ts), then off Jake, where the person confirms who stays.
// What is still owed, who waits for a yes, and what stays on the lost device is shown here too.
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { useDataChanged } from '../data/changes';
import { jakeDevices } from '../data/jake-devices';
import { letInFrom, lostView, MAY_READ_JAKE, namedInAccount, removeEverywhere, type LostView, type LostWaiting } from '../data/lost-device';
import { lostList, unclear, type JakeNamed, type Lost } from '../data/lost-list';
import type { Source } from '../data/source';
import { Confirm } from '../ui/Confirm';
import { ago } from '../ui/format';
import { failed, KINDS, LeaveJake, type Leaving } from './JakeDevices';
import { Group, Row } from './Settings';

/** What the lost device may still be signed in to, with the page where that is ended. */
const AGENTS: [name: string, what: string, href: string, page: string][] = [
  ['Claude', 'In Settings, Account, log out of all devices. That signs out Claude Code too, on every computer.', 'https://claude.ai/settings/account', 'Claude account'],
  ['Codex', 'In ChatGPT, open Settings, Security, and log out of all devices. Its list of sessions does not show Codex in the command line: OpenAI\u2019s page says what it covers.', 'https://help.openai.com/en/articles/9243857', 'OpenAI help'],
  ['Antigravity', 'Sign the device out of your Google account.', 'https://myaccount.google.com/device-activity', 'Google devices'],
];
const SERVICES: [string, string][] = [
  ['GitHub', 'https://github.com/settings/applications'],
  ['GitLab', 'https://gitlab.com/-/user_settings/applications'],
  ['Bitbucket', 'https://support.atlassian.com/bitbucket-cloud/kb/revoke-app-authorization-from-a-bitbucket-account/'],
  ['Jira', 'https://id.atlassian.com/manage-profile/apps'],
  ['Linear', 'https://linear.app/settings/account/security'],
  ['Slack', 'https://slack.com/help/articles/360003125231'],
  ['Discord', 'https://support-apps.discord.com/hc/en-us/articles/26577510840087'],
  ['Spotify', 'https://www.spotify.com/account/apps/'],
];
const FIRST: [string, string][] = [
  ['GitHub sessions', 'https://github.com/settings/sessions'],
  ['Google devices', 'https://myaccount.google.com/device-activity'],
];
const Links = ({ to }: { to: [string, string][] }) => (
  <div className="row">{to.map(([name, href]) => <a key={href} className="btn sm outline" href={href} target="_blank" rel="noopener noreferrer">{name}</a>)}</div>
);
const day = (iso: string) => new Date(iso).toLocaleDateString(undefined, { dateStyle: 'medium' });

/** `start` opens the step with this device picked: from Jake's own list, where `id` is its id there. */
export function LostDevice({ source, start }: { source: Source; start?: { id: string; name: string } | null }) {
  const [view, setView] = useState<LostView | null>(null);
  const [picking, setPicking] = useState<{ id: string } | true | null>(null);
  const [offJake, setOffJake] = useState<{ id: string; name: string } | null>(null);
  const [saying, setSaying] = useState<LostWaiting | null>(null);
  const [open, setOpen] = useState(false);
  const [said, setSaid] = useState('');
  const [error, setError] = useState('');
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  const load = useCallback(async () => {
    const next = await lostView(source).catch(() => null);
    if (next && alive.current) setView(next);
  }, [source]);
  useEffect(() => { void load(); }, [load]);
  useDataChanged(source, ['devices'], () => void load(), 400);
  // A device that waits, or a step that is still owed, changes without anything being pressed here.
  const watch = Boolean(view?.owed || view?.step);
  useEffect(() => {
    if (!watch) return undefined;
    const timer = setInterval(() => void load(), 10_000);
    return () => clearInterval(timer);
  }, [watch, load]);
  useEffect(() => { if (start) setPicking({ id: start.id }); }, [start]);

  if (!view?.signed_in || !view.set_up) return null;
  const take = async (it: { name: string; desktop?: string; jake?: string }) => {
    setError('');
    setSaid('');
    try {
      const next = await removeEverywhere(source, it);
      if (!alive.current) return;
      setView(next);
      setOpen(Boolean(next.done));
      if (next.done) setSaid(`${it.name} is signed out and off Remote. Every other device signs in again.`);
      // This device makes Jake's new key itself, when it can. Otherwise it stays in the list as owed.
      const left = next.done && source.kind === 'local' ? next.jake_left?.find((one) => one.id === it.jake) : undefined;
      if (left) setOffJake(left);
    } catch (e) {
      if (alive.current) setError(failed(e));
    }
  };
  const left = view.jake_left ?? [];
  return (
    <>
      <Group title="Lost a device?">
        {said && <p className="set-row set-desc" role="status">{said}</p>}
        {view.owed && (
          <Row title={`Not finished: ${view.owed.name}`} desc={<span role="status">{view.owed.message}</span>}>
            <button type="button" className="btn sm outline" onClick={() => void take({ name: view.owed!.name })}>Try again</button>
          </Row>
        )}
        {left.map((it) => (
          <Row key={it.id} title={`Take ${it.name} off Jake`} desc="It is signed out, but it still has his key. A new key ends that: you confirm which devices stay.">
            <button type="button" className="btn sm outline" onClick={() => setOffJake(it)}>Take it off</button>
          </Row>
        ))}
        {(view.asking ?? []).map((it) => (
          <Row key={it.computer + it.id} title={`${it.name} wants to open ${it.computer_name}`} desc="Let it in only when you see this code on the device in your hand.">
            <code className="pair-own" aria-label={`Code of ${it.name}`}>{it.code}</code>
            <button type="button" className="btn sm outline" aria-label={`Let ${it.name} open ${it.computer_name}`} onClick={() => setSaying(it)}>Let in</button>
          </Row>
        ))}
        <Row title="Remove a device everywhere" desc="For one that was lost or stolen. One step ends its sign-in, takes it off Remote on every computer, and then off Jake.">
          <button type="button" className="btn sm outline" onClick={() => setPicking(true)}>Choose device</button>
        </Row>
        {Boolean(view.step) && (
          <Row title={`${view.name || 'A device'} was removed${view.at ? ` on ${day(view.at)}` : ''}`} desc="Noyce cannot end what else it was signed in to. You can.">
            <button type="button" className="btn sm" aria-expanded={open} onClick={() => setOpen(!open)}>What is still on it</button>
          </Row>
        )}
        {open && Boolean(view.step) && <StillOnIt here={source.kind === 'local'} left={left.length > 0} shared={Boolean(view.read_jake)} />}
        {error && <p className="set-row error small" role="alert">{error}</p>}
      </Group>
      {picking && <PickLost source={source} view={view} first={picking === true ? undefined : picking.id} onCancel={() => setPicking(null)} onTake={async (it) => { await take(it); if (alive.current) setPicking(null); }} />}
      {offJake && <OffJake source={source} device={offJake} onClose={() => { setOffJake(null); void load(); }} />}
      {saying && (
        <Confirm tone="primary" title={`Let ${saying.name} open ${saying.computer_name}?`} action="Let it in" busyAction="Letting in..."
          body={`Is ${saying.code} on the screen of the device in your hand? If it shows another code, or none, somebody else is asking.`}
          onCancel={() => setSaying(null)}
          onConfirm={() => letInFrom(source, saying).then((next) => { setView(next); setError(''); setSaid(`You said yes to ${saying.name}. ${saying.computer_name} lets it in within a minute if it knew this device before the loss. If not, say yes at ${saying.computer_name} itself.`); }, (e: unknown) => setError(failed(e))).finally(() => setSaying(null))} />
      )}
    </>
  );
}

/** After the step: what Noyce cannot take back, and where the person can. */
function StillOnIt({ here, left, shared }: { here: boolean; left: boolean; shared: boolean }) {
  return (
    <>
      {AGENTS.map(([name, what, href, page]) => <Row key={name} title={name} desc={what}><Links to={[[page, href]]} /></Row>)}
      <Row title="Other agents" desc="Where an agent uses a key you pasted, delete that key at its provider and make a new one." />
      <Row title="Services Noyce was connected to" desc="Take Noyce off the list of apps there, then connect it again on your computers."><Links to={SERVICES} /></Row>
      {shared && <Row title="Sign-ins your computers share" desc="A device that reads Jake also has the GitHub, GitLab, Linear, Jira and Bitbucket sign-ins your computers share. On a computer, sign out of each one in Settings, Integrations: that withdraws it on all your computers. The lost device can still have a copy, so take Noyce off the list of apps above too. Sign in again after that." />}
      <Row title="Files and chats" desc="The code, chats, SSH keys and saved passwords on it stay on it. Unless its disk was encrypted, replace those keys and passwords." />
      <Row title="No other device that reads Jake?" desc={`${left ? 'Above, Take it off needs a device that has his key. ' : ''}With your recovery code he comes back: on a computer, open Settings, Jake, Computers and phones, and choose Recovery code. Without the code, choose Start over there. That deletes the copy of him in your account; what is on your computers stays.${here ? '' : ' Both are done at a computer.'}`} />
    </>
  );
}

const OTHER: Lost = { key: 'other', name: 'My lost device', kind: '' };
type Read = { jakes: JakeNamed[]; known: boolean };

/** Jake's devices except this one. `known` is false when it cannot be said here who reads him. */
async function jakesOf(source: Source): Promise<Read> {
  const it = await jakeDevices(source, 'look').catch(() => null);
  const me = source.kind === 'local' ? it?.me : it?.phone?.id;
  if (it?.on && it.state === 'ready' && it.devices) return { jakes: it.devices.filter((one) => one.id !== me), known: true };
  if (source.kind === 'account') {
    const named = await namedInAccount().catch(() => null);
    return { jakes: (named ?? []).filter((one) => one.id !== me), known: named !== null };
  }
  return { jakes: [], known: Boolean(it?.on && it.state === 'none' && !it.account_has_jake) };
}

/** Which device it is, then what happens, then the step. */
function PickLost({ source, view, first, onCancel, onTake }: { source: Source; view: LostView; first?: string; onCancel: () => void; onTake: (it: { name: string; desktop?: string; jake?: string }) => Promise<void> }) {
  const [read, setRead] = useState<Read | null>(null);
  const [picked, setPicked] = useState('');
  const [also, setAlso] = useState('');
  const [sure, setSure] = useState(false);
  useEffect(() => {
    let over = false;
    void jakesOf(source).then((it) => { if (!over) setRead(it); });
    return () => { over = true; };
  }, [source]);
  const list = lostList((view.computers ?? []).filter((it) => it.id !== view.me), read?.jakes ?? []);
  const chosen = [...list, OTHER].find((it) => it.key === picked) ?? (picked ? undefined : list.find((it) => first !== undefined && it.jake === first));
  const asked = chosen ? unclear(list, chosen) : [];
  const same = asked.find((it) => it.key === also);
  const pick = (key: string) => { setPicked(key); setAlso(''); };
  if (sure && chosen) {
    const jake = chosen.jake ?? same?.jake ?? (read?.known ? undefined : MAY_READ_JAKE);
    return (
      <Confirm key="sure" title={`Remove ${chosen.key === 'other' ? 'it' : chosen.name} everywhere?`} action="Remove it everywhere" busyAction="Removing..."
        body="End its browser sign-ins first. A browser on it that is still signed in to GitHub or Google signs in to Noyce again with one click."
        onCancel={onCancel} onConfirm={() => onTake({ name: chosen.name, desktop: chosen.desktop ?? same?.desktop, jake })}>
        <Links to={FIRST} />
        <ul className="lost-what">
          <li>Every device but this one is signed out of Noyce. You sign in again on your other devices.</li>
          <li>Every phone and browser is taken off Remote. From now on a computer lets one in only after your yes.</li>
          {jake && <li>{jake === MAY_READ_JAKE ? 'If it read Jake, take it off him on a device that has him: Settings, Jake, Computers and phones.' : 'Then it is taken off Jake: you confirm which devices stay, and get a new recovery code.'}</li>}
          <li>Update Noyce on your other computers. An older version does not ask for your yes.</li>
        </ul>
      </Confirm>
    );
  }
  return (
    <Confirm key="pick" tone="primary" title="Which device did you lose?" action="Continue" disabled={!chosen || !read || (asked.length > 0 && !also)}
      body="It is signed out, taken off Remote on every computer, and then off Jake." onCancel={onCancel} onConfirm={() => setSure(true)}>
      {!read && <p role="status">Looking for your devices...</p>}
      {read && (
        <Choices legend="Your devices" name="lost" value={chosen?.key ?? ''} onPick={pick} rows={[
          ...list.map((it) => [it.key, it.name, <>{KINDS[it.kind] ?? 'Device'}{it.seen ? `, last seen ${ago(it.seen) === 'now' ? 'just now' : `${ago(it.seen)} ago`}` : ''}.{it.jake ? ' Reads Jake.' : ''}</>] as const),
          ['other', 'Another device', 'A phone, browser or computer that is not in this list.'] as const,
        ]} />
      )}
      {asked.length > 0 && chosen && (
        <Choices legend={chosen.desktop ? `Which of Jake\u2019s computers is ${chosen.name}?` : `Which computer in Remote is ${chosen.name}?`} name="also" value={also} onPick={setAlso} rows={[
          ...asked.map((it) => [it.key, it.name, it.seen ? `Last seen ${ago(it.seen) === 'now' ? 'just now' : `${ago(it.seen)} ago`}.` : ''] as const),
          ['none', 'None of these', ''] as const,
        ]} />
      )}
    </Confirm>
  );
}

function Choices({ legend, name, rows, value, onPick }: { legend: string; name: string; rows: (readonly [key: string, title: string, desc: ReactNode])[]; value: string; onPick: (key: string) => void }) {
  return (
    <fieldset className="who-stays">
      <legend>{legend}</legend>
      <ul>
        {rows.map(([key, title, desc]) => (
          <li key={key}>
            <label>
              <input type="radio" name={name} checked={value === key} onChange={() => onPick(key)} />
              <span><span className="who-stays-name">{title}</span>{desc && <span className="set-desc">{desc}</span>}</span>
            </label>
          </li>
        ))}
      </ul>
    </fieldset>
  );
}

/** Takes one device off Jake: who stays is confirmed, then the new recovery code is shown once. */
function OffJake({ source, device, onClose }: { source: Source; device: { id: string; name: string }; onClose: () => void }) {
  const [leaving, setLeaving] = useState<Leaving | null>(null);
  const [code, setCode] = useState('');
  const [note, setNote] = useState('');
  const ask = useCallback(async (keep?: { id: string; key: string }[]) => {
    try {
      const next = await jakeDevices(source, 'remove', keep ? { device: device.id, keep } : { device: device.id });
      setLeaving(next.confirm ? { confirm: next.confirm, out: [], again: next.again } : null);
      if (next.recovery_code) setCode(next.recovery_code);
      else if (!next.confirm) setNote(next.pending ?? next.note ?? `${device.name} was taken off Jake.`);
    } catch (e) {
      setLeaving(null);
      setNote(`${failed(e)} Do it on a device that reads Jake: this stays in the list until it is done.`);
    }
  }, [source, device]);
  useEffect(() => { void ask(); }, [ask]);
  if (leaving) return <LeaveJake leaving={leaving} here={source.kind === 'account' ? 'device' : 'computer'} onChange={setLeaving} onCancel={onClose} onRemove={ask} />;
  if (code) return (
    <Confirm key="code" tone="primary" title="Your recovery code has changed" action="I saved it" cancelLabel="Later" onCancel={onClose}
      body="Write it down and keep it away from your devices. With it and your account, Jake comes back when every device is gone. The old one stopped working."
      onConfirm={() => jakeDevices(source, 'recovery_saved').catch(() => undefined).then(onClose)}>
      <code className="pair-own wraps" aria-label="Recovery code">{code}</code>
    </Confirm>
  );
  if (note) return <Confirm key="note" tone="primary" title={`${device.name} and Jake`} body={note} action="Done" cancelLabel="Close" onCancel={onClose} onConfirm={onClose} />;
  return null;
}

/** At this computer: devices that wait for a yes after a lost device, and why Remote is closed. */
export function WaitingHere({ waiting, unchecked, busy, onAct }: { waiting?: { id: string; name: string; code: string }[]; unchecked?: boolean; busy: boolean; onAct: (body: Record<string, unknown>) => void }) {
  const [asked, setAsked] = useState<{ id: string; name: string; code: string } | null>(null);
  return (
    <>
      {unchecked && <p className="set-desc" role="status">This computer could not ask your account whether a device was lost, so it closed Remote. Phones and browsers connect again once your account answers.</p>}
      {Boolean(waiting?.length) && (
        <Group title="Waiting for your yes">
          {waiting!.map((it) => (
            <Row key={it.id} title={it.name} desc="You removed a lost device, so a new one needs your yes. Let it in only when you see this code on the device in your hand.">
              <code className="pair-own" aria-label={`Code of ${it.name}`}>{it.code}</code>
              <button type="button" className="btn sm outline" aria-label={`Let ${it.name} in`} disabled={busy} onClick={() => setAsked(it)}>Let in</button>
              <button type="button" className="btn sm danger" aria-label={`Keep ${it.name} out`} disabled={busy} onClick={() => onAct({ type: 'remove_device', device_id: it.id })}>Keep out</button>
            </Row>
          ))}
        </Group>
      )}
      {asked && (
        <Confirm tone="primary" title={`Let ${asked.name} open this computer?`} action="Let it in"
          body={`Is ${asked.code} on the screen of the device in your hand? If it shows another code, or none, somebody else is asking.`}
          onCancel={() => setAsked(null)} onConfirm={() => { onAct({ type: 'let_in', device_id: asked.id, code: asked.code }); setAsked(null); }} />
      )}
    </>
  );
}
