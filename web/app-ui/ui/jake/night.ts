// The night Jake's introduction shows. It is an example: it follows what the person chose, and has
// no figure that could be taken for a real one.
import type { JakeMood } from '../../data/jake';

export const MEET_STEPS = ['meet', 'watch', 'agents', 'ask', 'ready'] as const;
export type MeetStep = (typeof MEET_STEPS)[number];

/** Minutes from the start of the night, 10 PM, to its end, 8 AM. */
export const NIGHT = 600;

export type NightChoices = {
  /** Names of the services he watches. */
  watches: string[];
  /** Names of the agents that may work, in order. */
  agents: string[];
  /** Whether he opens the pull request without asking. */
  sends: boolean;
};
export type NightMoment = { at: number; mood: JakeMood; short: string; text: string };

/** "Linear, GitHub and Jira". */
export const listed = (names: string[]): string => (names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`);

export function nightOf({ watches, agents, sends }: NightChoices): NightMoment[] {
  const [first = 'An agent'] = agents;
  const second = agents.find((it) => it !== first);
  return [
    { at: 0, mood: 'watching', short: watches.length ? 'Watches' : 'Listens', text: watches.length ? `You call it a day. I keep an eye on ${listed(watches)}.` : 'You text me what is left to do, and go to bed.' },
    { at: 95, mood: 'working', short: 'Works', text: `${watches.length ? 'A bug lands on you.' : 'I start on it.'} ${first} fixes it in a copy of your project.` },
    { at: 250, mood: 'working', short: 'Checks', text: second ? `${second} checks what ${first} did, and runs the tests.` : `${first} checks it again with fresh eyes, and runs the tests.` },
    sends
      ? { at: 390, mood: 'done', short: 'Sends', text: 'I open the pull request. You said I may.' }
      : { at: 390, mood: 'waiting', short: 'Waits', text: 'It is ready. I send nothing before you have seen it.' },
    { at: 540, mood: 'done', short: 'Tells you', text: 'Good morning. One message from me, and you decide what happens next.' },
  ];
}

/** What happens at a time of the night. */
export const momentAt = (night: NightMoment[], at: number): NightMoment => night.findLast((it) => it.at <= at) ?? night[0];

/** Where the night stands when a step opens, so the choice is seen in it. */
export const STEP_AT: Record<MeetStep, number> = { meet: 0, watch: 0, agents: 130, ask: 420, ready: 570 };

/** 130 is "12:10 AM". */
export function clockAt(at: number): string {
  const minutes = (22 * 60 + at) % (24 * 60);
  const hour = Math.floor(minutes / 60);
  return `${hour % 12 || 12}:${String(minutes % 60).padStart(2, '0')} ${hour < 12 ? 'AM' : 'PM'}`;
}

/** What is left of an agent's limit, in words. A missing reading is never a number. */
export function leftWords(limit: { headline: { leftPct: number | null; basis: string; stale: boolean } | null } | undefined): string {
  const left = limit?.headline?.leftPct;
  if (left === null || left === undefined) return 'Limit not known. I start anyway.';
  return `${limit!.headline!.basis === 'exact' && !limit!.headline!.stale ? '' : 'About '}${Math.round(left)}% of its limit left`;
}
