// "Stay connected" in the Android app: what its small notification says, and when it is there. The
// notification is what lets Android keep the app running, so the link to the computer holds.
import type { Chat } from '../app-ui/data/source';

export type StayMode = 'off' | 'working' | 'always';

export interface PhoneStatus {
  /** Which of Jake's faces is its icon. */
  face: 'watching' | 'working' | 'waiting';
  title: string;
  text: string;
  /** What fits next to the clock: Android shows up to six letters whole. */
  chip: string;
  /** What a tap opens. */
  url: string;
  /** In progress, so Android 16 may show it as a live update. */
  live: boolean;
  done?: number;
  of?: number;
}

export interface TaskCount { chat: string; done: number; of: number }

type Bridge = {
  setStatus?(it: { json: string | null }): Promise<{ on: boolean }>;
  liveUpdates?(): Promise<{ blocked: boolean }>;
  openSettings?(it: { page: 'battery' | 'live' }): Promise<void>;
  woke?(): Promise<void>;
};

const KEY = 'noyce-stay-connected';

/** The app's own side; null in a browser and in an app from before it could stay connected. */
export function phoneBridge(): Bridge | null {
  const cap = (globalThis as { Capacitor?: { isNativePlatform?: () => boolean; Plugins?: { WidgetBridge?: Bridge } } }).Capacitor;
  const bridge = cap?.isNativePlatform?.() ? cap.Plugins?.WidgetBridge : undefined;
  return bridge?.setStatus ? bridge : null;
}

export function stayMode(): StayMode {
  try {
    const kept = localStorage.getItem(KEY);
    return kept === 'working' || kept === 'always' ? kept : 'off';
  } catch { return 'off'; }
}

export function setStayMode(mode: StayMode): void {
  try { localStorage.setItem(KEY, mode); } catch { /* storage unavailable */ }
}

/** What is going on, in one line for a glance; null when no agent works or waits. */
export function phoneStatus(chats: Chat[] | null, agentName: (agent: string) => string, tasks?: TaskCount | null, jake?: { waits: boolean; line: string } | null): PhoneStatus | null {
  const shown = (chats ?? []).filter((c) => !c.archived);
  const waiting = shown.filter((c) => c.state === 'waiting');
  const working = shown.filter((c) => c.state === 'running');
  const more = working.length ? `. ${working.length} more working` : '';
  if (jake?.waits && !waiting.length) return { face: 'waiting', title: 'Jake needs you', text: jake.line + more, chip: 'Answer', url: '/console#/jake', live: true };
  const [first] = waiting.length ? waiting : working;
  if (!first) return null;
  const titles = (list: Chat[]) => list.slice(0, 3).map((c) => c.title).join(', ');
  const url = (list: Chat[]) => (list.length === 1 ? `/console#/chat/${encodeURIComponent(first.id)}` : '/console');
  if (waiting.length) {
    return {
      face: 'waiting',
      title: waiting.length === 1 ? `${agentName(first.agent)} needs you` : `${waiting.length} chats need you`,
      text: titles(waiting) + more,
      chip: 'Answer', url: url(waiting), live: true,
    };
  }
  const one = working.length === 1;
  const counted = one && tasks && tasks.chat === first.id && tasks.of > 0 ? { done: tasks.done, of: tasks.of } : null;
  return {
    face: 'working',
    title: one ? `${agentName(first.agent)} is working` : `${working.length} agents working`,
    text: titles(working),
    chip: counted ? `${counted.done} of ${counted.of}` : one ? 'Busy' : `${working.length} busy`,
    url: url(working), live: true, ...counted,
  };
}

let told = '';

/** Shows `status`, or takes the notification away, as the person's setting says. */
export async function showPhoneStatus(status: PhoneStatus | null, computer: string): Promise<void> {
  const bridge = phoneBridge();
  if (!bridge?.setStatus) return;
  const mode = stayMode();
  const idle: PhoneStatus = { face: 'watching', title: computer ? `Connected to ${computer}` : 'Connected', text: 'No agent is working', chip: '', url: '/console', live: false };
  const now = mode === 'off' ? null : status ?? (mode === 'always' ? idle : null);
  const json = now ? JSON.stringify(now) : '';
  if (json === told) return;
  told = json;
  // Android refuses to begin while the app is in the background: tried again with the next look.
  const { on } = await bridge.setStatus({ json: json || null }).catch(() => ({ on: false }));
  if (json && !on && told === json) told = '';
}
