// The Android app while nobody looks at it: its status notification, the setting for it, and what a
// push has it do.
import { useEffect, useRef, useState } from 'react';
import { phoneBridge, phoneStatus, setStayMode, showPhoneStatus, stayMode, type StayMode, type TaskCount } from '../../lib/phone-status';
import { getNotificationPermission, requestNotificationPermission } from '../../lib/notifications';
import { hasWidgets, type WidgetJake } from '../../lib/widget-bridge';
import { PUSHED_EVENT } from '../../lib/pushed';
import type { AccountSource } from '../data/account';
import { type JakeState, widgetJake } from '../data/jake';
import { useDataChanged } from '../data/changes';
import type { Chat, Source } from '../data/source';
import { Group, Row, Segmented } from '../screens/Settings';
import type { ChatState } from './chat-state';
import { agentName } from './format';

const CHANGED = 'noyce-stay-changed';

/** Keeps the notification up to date with what the agents do. Does nothing outside the Android app. */
export function usePhoneStatus(source: Source, chats: Chat[] | null, jake: { mood?: string; line?: string } | null): void {
  const [tasks, setTasks] = useState<TaskCount | null>(null);
  const [looks, setLooks] = useState(0);
  const phone = source.kind === 'account' && phoneBridge() !== null;
  useEffect(() => {
    if (!phone) return undefined;
    const again = () => setLooks((n) => n + 1);
    window.addEventListener(CHANGED, again);
    // Android lets it begin only while the app is on screen, so each return looks again.
    document.addEventListener('visibilitychange', again);
    const shell = window as { noyceWake?: (url?: string) => void };
    shell.noyceWake = (url) => { window.dispatchEvent(new Event(PUSHED_EVENT)); void (source as AccountSource).wake(url).catch(() => undefined).finally(() => phoneBridge()?.woke?.()); };
    return () => { window.removeEventListener(CHANGED, again); document.removeEventListener('visibilitychange', again); delete shell.noyceWake; };
  }, [phone, source]);

  const working = chats?.filter((c) => c.state === 'running' && !c.archived) ?? [];
  const alone = phone && stayMode() !== 'off' && working.length === 1 ? working[0].id : '';
  const count = useRef(() => undefined as void);
  count.current = () => {
    if (!alone) return;
    source.command({ type: 'chat_state', session_id: alone }, 'chat_state', 30000).then((reply) => {
      const list = (reply.state as ChatState | undefined)?.tasks ?? [];
      setTasks({ chat: alone, done: list.filter((it) => it.status === 'done').length, of: list.length });
    }).catch(() => undefined);
  };
  useEffect(() => count.current(), [alone]);
  // A list changes a few times in a turn, not with every line the agent writes.
  useDataChanged(alone ? source : null, ['messages'], () => count.current(), 10000);

  useEffect(() => {
    // Not known yet is not nothing: a reconnect must not take the notification away.
    if (!phone || !chats) return;
    void showPhoneStatus(phoneStatus(chats, agentName, tasks, { waits: jake?.mood === 'waiting', line: jake?.line ?? '' }), source.connection?.desktopName ?? '');
  }, [phone, source, chats, tasks, jake?.mood, jake?.line, looks]);
}

/** Keeps the home-screen widgets up to date while the app is open. Does nothing outside the Android app. */
export function useWidgets(source: Source, chats: Chat[] | null, jake: JakeState | null): void {
  const waits = JSON.stringify(chats?.filter((c) => c.state === 'waiting' && !c.archived).map((c) => [c.agent, c.project]));
  const his = JSON.stringify(hasWidgets() ? widgetJake(jake) : null);
  const now = useRef(chats);
  now.current = chats;
  useEffect(() => {
    if (source.kind !== 'account' || !hasWidgets() || !waits) return undefined;
    const fill = () => { void (source as AccountSource).fillWidgets(now.current ?? [], JSON.parse(his) as WidgetJake | null); };
    // The list and Jake arrive one after the other.
    const soon = window.setTimeout(fill, 500);
    const later = window.setInterval(fill, 300_000);
    return () => { window.clearTimeout(soon); window.clearInterval(later); };
  }, [source, waits, his]);
}

/** Settings > Notifications, in the Android app only. */
export function StayConnected() {
  const bridge = phoneBridge();
  const [mode, setMode] = useState<StayMode>(stayMode);
  const [note, setNote] = useState('');
  const [blocked, setBlocked] = useState(false);
  useEffect(() => { bridge?.liveUpdates?.().then((it) => setBlocked(it.blocked)).catch(() => undefined); }, [bridge]);
  if (!bridge) return null;
  const choose = async (next: StayMode) => {
    setNote('');
    if (next !== 'off' && getNotificationPermission() !== 'granted' && !(await requestNotificationPermission())) {
      setNote('Notifications were not allowed, so it stays off. Allow them for Noyce in your phone settings.');
      return;
    }
    setStayMode(next);
    setMode(next);
    window.dispatchEvent(new Event(CHANGED));
  };
  return (
    <Group title="Stay connected">
      <Row title="Keep the link to your computer" desc="Noyce is up to date the moment you open it, and a small notification shows what your agents do. It uses more battery. Closing the app ends it.">
        <Segmented label="Stay connected" value={mode} options={[['off', 'Off'], ['working', 'While agents work'], ['always', 'Always']]} onChange={(next) => void choose(next as StayMode)} />
      </Row>
      {note && <Row title={note} />}
      {mode !== 'off' && (
        <Row title="If your phone still closes Noyce" desc="Some phones stop apps to save power. Allow background activity for Noyce, without limits.">
          <button type="button" className="btn outline" onClick={() => void bridge.openSettings?.({ page: 'battery' })}>Phone settings</button>
        </Row>
      )}
      {mode !== 'off' && blocked && (
        <Row title="Show it next to the clock" desc="Your phone can show what your agents do in the status bar. It is turned off for Noyce.">
          <button type="button" className="btn outline" onClick={() => void bridge.openSettings?.({ page: 'live' })}>Turn on</button>
        </Row>
      )}
    </Group>
  );
}
