// What a worktree holds, in plain words, and what a person confirms before it is deleted.

export type WorktreeRow = {
  session_id: string; title: string | null; worker: boolean; branch: string; base_branch: string; path: string;
  /** Its WSL distribution is not running, so nobody looked inside. */
  asleep: boolean;
  exists: boolean;
  /** Commits made in it, not merged commits, and uncommitted files; null when Git could not tell. */
  made: number | null; commits: number | null; files: number | null;
  /** Nothing would be lost. */
  safe: boolean;
  /** Sent back unread: the computer deletes only what is still as it was shown. Null cannot be chosen. */
  seen: { session_id: string; commit: string; changes: string } | null;
};

const some = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** What would be gone for good: "3 commits that are not merged and 5 changed or new files". */
export const lossOf = (row: Pick<WorktreeRow, 'commits' | 'files'>): string => [
  row.commits ? some(row.commits, 'commit that is not merged', 'commits that are not merged') : '',
  row.files ? some(row.files, 'changed or new file', 'changed or new files') : '',
].filter(Boolean).join(' and ');

export function holds(row: WorktreeRow): string {
  if (row.asleep) return 'WSL is not running, so it was not checked';
  if (!row.seen) return 'Could not be checked';
  const parts = [
    row.commits ? some(row.commits, 'commit that is not merged', 'commits that are not merged') : '',
    row.files ? some(row.files, 'changed file not committed', 'changed files not committed') : '',
  ].filter(Boolean);
  const inside = parts.join(', ') || (row.made ? 'Merged' : 'No work in it');
  return row.exists ? inside : `${inside}. Its folder is already gone`;
}

/** The words of the confirmation, and the worktrees it names one by one. */
export function deletion(chosen: WorktreeRow[]): { title: string; body: string; action: string; lost: WorktreeRow[] } {
  const lost = chosen.filter((row) => !row.safe);
  const what = some(chosen.length, 'worktree', 'worktrees');
  const their = chosen.length === 1 ? 'its' : 'their';
  const ignored = 'Files Git ignores, such as build output or a local settings file, go too. The chats stay.';
  return lost.length ? {
    title: `Delete ${what} and ${their} unfinished work?`,
    body: `This work is lost for good. Files that are not committed cannot be brought back. Somebody who knows Git can still find the commits for a while. ${ignored}`,
    action: `Delete ${what} and ${their} unfinished work`,
    lost,
  } : {
    title: `Delete ${what}?`,
    body: `Nothing in ${chosen.length === 1 ? 'it' : 'them'} is unmerged or uncommitted. ${ignored}`,
    action: `Delete ${what}`,
    lost,
  };
}
