// Going back in a chat, and what each of its turns changed: the daemon's answers, where they show
// in the chat, and the words for them.
import type { Message } from '../data/source';
import type { Block } from '../screens/chat-blocks';
import { splitAttachmentsText } from '../shell/sources';
import { count } from './chat-state';
import { splitSideContext, unwrapWholePaste } from './side-chat';

/** What one finished turn did to the files; `note` says why that is not known. */
export type Turn = { id: string; event_id: string; ended_at: string; files: number; added: number; removed: number; note: string | null; shared: boolean };
/** What came after a message the person went back to before. */
export type Version = { id: string; at: string; after_event: string | null; messages: number; undo: boolean };
export type Kept = { turns: Turn[]; versions: Version[] };

export type BackFile = { path: string; change: 'changes' | 'returns' | 'goes'; later: boolean };
/** What going back would do to the files; `token` names exactly this list. */
export type BackFiles = {
  token: string;
  count: number;
  list: BackFile[];
  stay_count: number;
  stay: string[];
  left_count: number;
  left: string[];
  folder: string;
  unknown: boolean;
  shared: boolean;
};

export type Marks = { turn?: Turn; versions: Version[] };

/** What shows under each entry of the chat, by its key; '' is above the first one. */
export function marksOf(messages: Message[], view: Block[], kept: Kept, whole: { start: boolean; end: boolean }): Map<string, Marks> {
  const out = new Map<string, Marks>();
  const place = new Map(messages.map((m, index) => [m.id, index]));
  const starts = view.map((b) => Math.min(...(b.kind === 'tools' ? [...b.steps, ...b.images].map((it) => place.get(it.id as string) ?? Infinity) : [place.get(b.m.id) ?? Infinity])));
  /** The last entry that begins before message number `stop`. */
  const before = (stop: number) => view[starts.findLastIndex((start) => start < stop)]?.key ?? '';
  const at = (key: string) => {
    const marks = out.get(key) ?? { versions: [] };
    out.set(key, marks);
    return marks;
  };
  const asks = new Set(kept.turns.map((turn) => turn.event_id));
  for (const turn of kept.turns) {
    const start = place.get(turn.event_id);
    if (start === undefined || (!turn.files && !turn.note)) continue;
    // What the person wrote while the agent worked belongs to the turn; what came later does not.
    const next = messages.findIndex((m, index) => index > start && m.role === 'user'
      && (asks.has(m.id) || m.id.startsWith('local-') || Date.parse(m.at) > Date.parse(turn.ended_at)));
    if (next >= 0 || whole.end) at(before(next < 0 ? Infinity : next)).turn = turn;
  }
  for (const version of kept.versions) {
    let next = version.after_event === null ? 0 : (place.get(version.after_event) ?? -1) + 1;
    if (next === 0 && version.after_event !== null) {
      // That message is one the chat leaves out: the first one sent after going back tells the place.
      next = messages.findIndex((m) => m.id.startsWith('local-') || Date.parse(m.at) > Date.parse(version.at));
      if (next < 0 && whole.end) next = messages.length;
    }
    if (next > 0 || (next === 0 && whole.start)) at(before(next)).versions.push(version);
  }
  return out;
}

/** A message as it goes back into the message box, and what it was sent with. */
export type Editable = {
  text: string;
  /** The brief the first message of a side chat carries. */
  before: string;
  /** The files attached in Noyce, which are still there. */
  after: string;
  files: string[];
  /** Pictures pasted into the agent: only its own history has them. */
  pictures: number;
};

export function editable(message: string): Editable {
  const raw = unwrapWholePaste(message).replace(/\r\n/g, '\n');
  const own = splitSideContext(raw)?.text ?? raw;
  const { body, files } = splitAttachmentsText(own);
  const lines = body.split('\n');
  let pictures = 0;
  while (lines.length && /^\[Image(?::\s*source:\s*.+)?\]$/.test(lines[lines.length - 1].trim())) { lines.pop(); pictures++; }
  const attached = own.match(/^Attached files:\n(?:- .+(?:\n|$))+/gm) ?? [];
  return {
    text: lines.join('\n').trimEnd(),
    before: own === raw ? '' : raw.slice(0, raw.lastIndexOf(own)),
    after: attached.map((block) => `\n\n${block.trimEnd()}`).join(''),
    files,
    pictures,
  };
}

export const filesWords = (n: number) => count(n, 'file');

const CHANGE_WORDS = { changes: 'goes back', returns: 'comes back', goes: 'is removed' } as const;
export const fileWords = (file: BackFile) => CHANGE_WORDS[file.change] + (file.later ? ', and what changed in it since is lost' : '');

/** "src/a.ts, src/b.ts and 3 more" */
function some(paths: string[], total: number): string {
  const shown = paths.slice(0, 3);
  return total > shown.length ? `${shown.join(', ')} and ${total - shown.length} more` : shown.join(', ');
}

/** What the person has to know before the files go back. */
export function backNotes(files: BackFiles): string[] {
  return [
    files.shared ? 'Another chat worked in this folder at the same time. Noyce cannot tell whose change is whose, so its changes to these files go too.' : '',
    files.unknown ? 'Noyce has no picture of some turns since then, so what they changed is not in this list.' : '',
    files.left_count ? `Also changed since then, but not by this chat, so left as is: ${some(files.left, files.left_count)}.` : '',
    files.stay_count ? `Left as is, because files that Git ignores are in the way: ${some(files.stay, files.stay_count)}.` : '',
  ].filter(Boolean);
}

/** What the view of one turn's changes says about them. */
export function turnNote(turn: Pick<Turn, 'shared'>): string {
  const whose = turn.shared
    ? 'Everything that changed in the folder during this turn. Another chat worked here at the same time, so some of it may not be from this agent.'
    : 'Everything that changed in the folder during this turn, your own edits included.';
  return `${whose} To comment on lines, open the file from Changes.`;
}
