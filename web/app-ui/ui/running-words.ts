// What the Running page says about a chat, containers and pods. Every state the desktop sends has
// its own word: only what runs says so.

export type Words = { text: string; tone: 'lime' | 'ok' | 'muted' | 'danger' };

/** A container that is not simply running: its state in a word. */
const STATES: Record<string, Words> = {
  paused: { text: 'Paused', tone: 'muted' },
  created: { text: 'Not started', tone: 'muted' },
  exited: { text: 'Stopped', tone: 'muted' },
  removing: { text: 'Being removed', tone: 'muted' },
  restarting: { text: 'Restarting', tone: 'danger' },
  dead: { text: 'Dead', tone: 'danger' },
};
type Container = { state: string; status: string };

function containerWords({ state, status }: Container): Words {
  if (STATES[state]) return STATES[state];
  if (/unhealthy/i.test(status)) return { text: 'Unhealthy', tone: 'danger' };
  if (/\(healthy\)/i.test(status)) return { text: 'Healthy', tone: 'ok' };
  return { text: 'Running', tone: 'muted' };
}

/** One container, or the worst of several. */
export function containersWords(list: Container[]): Words {
  const words = list.map(containerWords);
  if (words.length === 1) return words[0];
  const bad = words.find((it) => it.tone === 'danger') ?? words.find((it) => it.text !== 'Healthy' && it.text !== 'Running');
  if (bad) return { text: `${words.filter((it) => it.text === bad.text).length} ${bad.text.toLowerCase()}`, tone: bad.tone };
  return words.length > 0 && words.every((it) => it.text === 'Healthy') ? { text: 'All healthy', tone: 'ok' } : { text: 'Running', tone: 'muted' };
}

type Pod = { phase?: string; ready_containers: number; total_containers: number };
/** A pod of a job that ended well has no ready container, and nothing is wrong with it. */
export const podFinished = (pod: Pod) => pod.phase === 'Succeeded';

export function podsWords(list: Pod[]): Words {
  const open = list.filter((pod) => !podFinished(pod));
  const waiting = open.filter((pod) => pod.ready_containers < pod.total_containers).length;
  if (waiting > 0) return { text: `${waiting} not ready`, tone: 'danger' };
  return open.length > 0 ? { text: 'All ready', tone: 'ok' } : { text: 'Finished', tone: 'muted' };
}

/** A background task's state inside a sentence. */
export const taskWord = (state: string) => (state === 'waiting' ? 'waiting for your permission' : state);

export function chatWords(chat: { busy?: boolean; ports: unknown[]; tasks: { state: string }[] }): Words {
  if (chat.tasks.some((task) => task.state === 'waiting')) return { text: 'Waiting for you', tone: 'lime' };
  const failed = chat.tasks.filter((task) => task.state === 'failed').length;
  if (failed > 0) return { text: `${failed} failed`, tone: 'danger' };
  if (chat.busy || chat.tasks.some((task) => task.state === 'running')) return { text: 'Working', tone: 'lime' };
  return { text: chat.ports.length > 0 ? 'Port open' : 'Idle', tone: 'muted' };
}
