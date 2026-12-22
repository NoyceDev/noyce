// Jake is the tray icon. The daemon says what is going on; this file turns it into the pictures
// that scripts/generate-jake-tray.mjs draws.

export type TrayMood = 'watching' | 'working' | 'waiting' | 'done';

/** What plays in each mood: a picture and how long it stays, in milliseconds. Then it starts over. */
export const SCENES: Record<TrayMood, [frame: number, ms: number][]> = {
  watching: [[0, 5000], [1, 60], [2, 80], [1, 60], [0, 4000], [3, 900], [0, 300], [4, 900]],
  working: [[0, 220], [1, 220], [2, 220], [3, 220], [4, 500]],
  waiting: [[0, 900], [1, 140], [2, 900], [1, 140]],
  done: [[0, 160], [1, 100], [2, 140], [1, 100]],
};
/** How long he is happy about finished work. */
const DONE_MS = 3000;

/** The daemon's session counts, and Jake's own mood when he is on. Waiting for the person comes first. */
export function trayMood(status: unknown, jake: string | null): 'watching' | 'working' | 'waiting' {
  const counts = (status && typeof status === 'object' ? status : {}) as Record<string, unknown>;
  const some = (key: string) => typeof counts[key] === 'number' && counts[key] > 0;
  if (some('awaiting_approval_count') || jake === 'waiting') return 'waiting';
  return some('ongoing_count') || some('worker_count') || jake === 'working' ? 'working' : 'watching';
}

/** Plays the scenes. `still` is asked each time, so a person who turns motion off sees him stop. */
export function trayPlayer(show: (picture: string) => void, still: () => boolean): (mood: TrayMood, known?: boolean) => void {
  let mood: TrayMood | null = null;
  let timer: NodeJS.Timeout | undefined;
  let doneUntil = 0;
  let shown = '';
  const play = (at: number): void => {
    if (mood === 'done' && Date.now() >= doneUntil) { mood = 'watching'; at = 0; }
    const scene = SCENES[mood!];
    const quiet = still();
    const [frame, ms] = scene[quiet ? 0 : at % scene.length];
    const picture = `${mood}-${frame}`;
    if (picture !== shown) show(shown = picture);
    timer = setTimeout(() => play(at + 1), quiet ? 1000 : ms);
    timer.unref();
  };
  // `known` is false when Noyce did not answer: then the work did not end, it is only out of sight.
  return (next, known = true) => {
    if (next === mood || (mood === 'done' && next === 'watching')) return;
    if (known && mood === 'working' && next === 'watching') { next = 'done'; doneUntil = Date.now() + DONE_MS; }
    mood = next;
    clearTimeout(timer);
    play(0);
  };
}
