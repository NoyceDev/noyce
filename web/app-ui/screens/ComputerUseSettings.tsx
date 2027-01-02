// Settings > Computer use: whether agents may use apps on this computer, which apps were
// allowed, which may only be looked at, and the saved routines.
import { type RefObject, useCallback, useEffect, useRef, useState } from 'react';
import type { Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import { useKept } from '../data/kept';
import { appNameHint, grantsByApp, grantText, unavailableText, type DesktopAccess } from '../ui/computer-use';
import { AskButton, Confirm } from '../ui/Confirm';
import { reason } from '../ui/format';
import { EmptyState } from '../ui/Primitives';
import { LoadingState, SkSettings } from '../ui/Skeleton';
import { Group, Row, Switch, useSetting } from './Settings';

export function ComputerUseSettings({ source }: { source: Source }) {
  const features = useSetting<Record<string, boolean>>(source.desktop, 'settings/features');
  const [access, setAccess] = useKept<DesktopAccess | null>(source, 'computer use', null);
  const [loadError, setLoadError] = useState('');
  const [error, setError] = useState('');
  const [app, setApp] = useState('');
  const [removing, setRemoving] = useState('');
  // Only the newest read may land.
  const latest = useRef(0);
  const allowed = useRef<HTMLHeadingElement>(null);
  const lookOnly = useRef<HTMLHeadingElement>(null);
  const routines = useRef<HTMLHeadingElement>(null);
  // The local console is on the computer itself; over Remote the computer says what it runs.
  const platform = source.connection ? source.connection.capabilities?.platform
    : source.kind !== 'local' ? undefined
      : /^win/i.test(navigator.platform) ? 'windows' : /^mac/i.test(navigator.platform) ? 'macos' : /linux/i.test(navigator.platform) ? 'linux' : undefined;

  const load = useCallback(() => {
    const ticket = ++latest.current;
    setLoadError('');
    return source.command({ type: 'desktop_access' }, 'desktop_access')
      .then((reply) => { if (ticket === latest.current) setAccess(reply as unknown as DesktopAccess); })
      .catch((e: unknown) => { if (ticket === latest.current) setLoadError(reason(e, 'the desktop did not answer')); });
  }, [source, setAccess]);
  useEffect(() => { void load(); }, [load]);
  // A permission given while an agent works shows here at once.
  useDataChanged(source, ['desktop'], () => { void load(); });

  if (!access) return <LoadingState loading={!loadError} error={loadError} what="computer use settings" onRetry={() => { void load(); }} skeleton={<SkSettings rows={3} />} />;

  const send = async (request: Record<string, unknown>, what: string) => {
    setError('');
    try {
      await source.command(request, 'desktop_ack');
      await load();
      return true;
    } catch (e) {
      setError(`Could not ${what}: ${reason(e, 'the desktop did not answer')}. Try again.`);
      return false;
    }
  };

  /** The removed row takes its button with it, so focus goes to the group's heading. */
  const remove = async (request: Record<string, unknown>, what: string, heading: RefObject<HTMLHeadingElement | null>) => {
    if (await send(request, what)) heading.current?.focus();
  };

  const add = async () => {
    const name = app.trim();
    if (name && await send({ type: 'desktop_sensitive_set', app: name, on: true }, `add ${name}`)) setApp('');
  };

  return (
    <>
      <Group note="While an agent works, your mouse and keyboard are held back and a green glow shows at the edges of the screen. Press Esc or Stop to take over at once. Passwords are never read or typed. Password managers, banking apps, terminals and other agent apps can only be looked at. What is on screen is sent to the agent's provider, like the rest of the chat.">
        <Row title="Let agents use apps on this computer" desc={<>
          {!access.available && <span className="desc-line status warn">{unavailableText(access.unavailable_reason)}</span>}
          <span className="desc-line">Agents can look at, click and type in apps you allow. Noyce asks first, and again before anything that cannot be undone.</span>
        </>}>
          <Switch label="Let agents use apps on this computer" disabled={features.value === null || !access.available} on={features.value?.agent_desktop_control_enabled === true} onChange={(on) => features.change({ agent_desktop_control_enabled: on })} />
        </Row>
        <Row title="Show the agent's pointer" desc="A drawn pointer moves to each step so you can follow along.">
          <Switch label="Show the agent's pointer" on={access.show_pointer} onChange={(on) => send({ type: 'desktop_pointer_set', on }, 'change the pointer')} />
        </Row>
      </Group>
      {features.error && (
        <p className="error" role="alert">{features.error}{features.loadReason && <> <button type="button" className="btn outline sm" onClick={() => { void features.reload(); }}>Try again</button></>}</p>
      )}
      {error && <p className="error" role="alert">{error}</p>}
      {loadError && <p className="error" role="alert">Could not read computer use settings: {loadError}. <button type="button" className="btn outline sm" onClick={() => { void load(); }}>Try again</button></p>}
      <Group title="Apps you allowed" headingRef={allowed}>
        {access.grants.length === 0 && <EmptyState title="No apps yet." reason="You are asked the first time an agent wants to use one." />}
        {grantsByApp(access.grants).map(([name, grants]) => (
          <Row key={name} title={name} desc={grants.map((g) => <span key={g.grantee + g.level + g.granted_at} className="desc-line">{grantText(g)}</span>)}>
            <button type="button" className="btn outline sm" aria-label={`Remove ${name} from allowed apps`} onClick={() => { void remove({ type: 'desktop_grant_remove', app: name }, `remove ${name}`, allowed); }}>Remove</button>
          </Row>
        ))}
      </Group>
      <Group title="Apps to look at only" headingRef={lookOnly}>
        <Row title="Add an app" desc="Type the program's name as the computer knows it. Agents can read these apps but never click or type in them.">
          <form className="desktop-add" onSubmit={(e) => { e.preventDefault(); void add(); }}>
            <input aria-label="Program name" placeholder={`Program name, like ${appNameHint(platform)}`} value={app} onChange={(e) => setApp(e.target.value)} autoComplete="off" spellCheck={false} />
            <button type="submit" className="btn outline" disabled={!app.trim()}>Add</button>
          </form>
        </Row>
        {access.sensitive.map((name) => (
          <Row key={name} title={name}>
            <AskButton className="btn outline sm" aria-label={`Remove ${name} from apps to look at only`} title={`Allow actions in ${name}?`} body="Agents you allowed will be able to click and type in it." action="Remove"
              onConfirm={() => remove({ type: 'desktop_sensitive_set', app: name, on: false }, `remove ${name}`, lookOnly)}>Remove</AskButton>
          </Row>
        ))}
      </Group>
      <Group title="Routines" headingRef={routines}>
        <p className="set-card-note set-desc">Steps an agent saved after they ran successfully. Replaying them uses no model.</p>
        {access.routines.length === 0 && <EmptyState title="No routines yet." reason="An agent can save one after a task works." />}
        {access.routines.map((r) => (
          <Row key={r.name} title={r.name} desc={<>
            <span className="desc-line">{r.app} · {r.steps} {r.steps === 1 ? 'step' : 'steps'}</span>
            {r.params.length > 0 && <span className="desc-line">Takes {r.params.join(', ')}</span>}
          </>}>
            <button type="button" className="btn outline sm" aria-label={`Delete ${r.name}`} onClick={() => setRemoving(r.name)}>Delete</button>
          </Row>
        ))}
      </Group>
      {removing && (
        <Confirm
          title={`Delete ${removing}?`}
          body="Agents can no longer replay these steps."
          action="Delete"
          onConfirm={() => { setRemoving(''); void remove({ type: 'desktop_routine_delete', name: removing }, `delete ${removing}`, routines); }}
          onCancel={() => setRemoving('')}
        />
      )}
    </>
  );
}
