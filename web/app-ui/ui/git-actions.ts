// Shapes and wording for the Git pane's line staging, pull, force push, conflicts and hook
// failures. The desktop does the git work and builds every patch; these helpers only track
// what the person selected and word what happened.

export type LineKind = 'ctx' | 'add' | 'del';
export interface DiffLine { kind: LineKind; text: string; old: number | null; new: number | null; no_newline?: boolean }
export interface Hunk { header: string; old_start: number; old_lines: number; new_start: number; new_lines: number; lines: DiffLine[] }
export interface FileDiff { path: string; kind: 'modified' | 'new' | 'deleted' | 'binary' | 'mode'; revision: string; whole_file_only: string | null; hunks: Hunk[] }
export interface FileDiffs { path: string; staged: FileDiff | null; unstaged: FileDiff | null; untracked: boolean }
export type DiffSide = 'staged' | 'unstaged';

export interface RepoState { operation: 'merge' | 'rebase' | 'cherry-pick' | 'revert' | null; conflicted: string[]; repo: string; branch: string | null; incoming?: string | null; target?: 'base' }
export interface ConflictExcerpt { path: string; regions: number; excerpt: string; truncated: boolean }
export interface GitCommitRow { sha: string; subject: string; author: string }
export interface PullResult { message: string; mode: 'fast-forward' | 'merge' | 'rebase' | 'up-to-date'; upstream: string; incoming_count: number; incoming: GitCommitRow[]; stat: string }
export interface ForcePreview { branch: string; upstream: string; expected: string; local: string; replaced_count: number; replaced: GitCommitRow[]; adding_count: number }
export interface Authorship { source: 'agent' | 'template'; agent: string | null; note: string | null }
export interface HookFailure { hook: string; output: string; message: string }

/** Selected changed lines, by side, as `hunk:line` keys. */
export type LineSelection = Set<string>;

export const lineKey = (hunk: number, line: number) => `${hunk}:${line}`;

export function toggleLine(selection: LineSelection, hunk: number, line: number): LineSelection {
  const next = new Set(selection);
  const key = lineKey(hunk, line);
  if (next.has(key)) next.delete(key); else next.add(key);
  return next;
}

/** Selects or clears every changed line of one hunk. */
export function toggleHunkLines(selection: LineSelection, hunks: Hunk[], hunk: number): LineSelection {
  const keys = (hunks[hunk]?.lines ?? []).flatMap((l, i) => (l.kind === 'ctx' ? [] : [lineKey(hunk, i)]));
  const next = new Set(selection);
  const all = keys.length > 0 && keys.every((k) => next.has(k));
  for (const k of keys) { if (all) next.delete(k); else next.add(k); }
  return next;
}

/** The request's `hunks` field for selected lines, in hunk order. */
export function picksFromSelection(selection: LineSelection): { index: number; lines: number[] }[] {
  const byHunk = new Map<number, number[]>();
  for (const key of selection) {
    const [h, l] = key.split(':').map(Number);
    if (!Number.isInteger(h) || !Number.isInteger(l)) continue;
    byHunk.set(h, [...(byHunk.get(h) ?? []), l]);
  }
  return [...byHunk.entries()].sort((a, b) => a[0] - b[0]).map(([index, lines]) => ({ index, lines: lines.sort((a, b) => a - b) }));
}

export function changedLines(hunk: Hunk): number {
  return hunk.lines.filter((l) => l.kind !== 'ctx').length;
}

export const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** The marker shown before a line: what the line does, in the diff's own terms. */
export function lineSign(kind: LineKind): string {
  return kind === 'add' ? '+' : kind === 'del' ? '-' : ' ';
}

/** A screen reader label for a selectable line. */
export function lineLabel(line: DiffLine): string {
  const where = line.kind === 'add' ? `Added line ${line.new ?? ''}` : `Removed line ${line.old ?? ''}`;
  return `${where.trim()}: ${line.text.trim() || '(blank)'}`;
}

/** Whether a change row is a file git never had in a commit. */
export function isNewFile(change: { state?: string; git?: { state: string } }): boolean {
  const state = change.git?.state ?? change.state ?? '';
  return state === 'untracked' || state === 'added' || state === 'new';
}

/** The confirmation text for discarding a whole file. */
export function discardFileText(change: { file: string; state?: string; git?: { state: string; oldPath?: string } }): { title: string; body: string; action: string } {
  const name = change.file.split('/').pop() || change.file;
  if (isNewFile(change)) {
    return {
      title: `Delete ${name}?`,
      body: `${change.file} is a new file that was never committed, so discarding it deletes it. You cannot undo this.`,
      action: 'Delete file',
    };
  }
  const renamed = change.git?.oldPath ? ` The rename from ${change.git.oldPath} is undone too.` : '';
  return {
    title: `Discard changes to ${name}?`,
    body: `Every change to ${change.file}, staged and not staged, is thrown away and the file goes back to the last commit.${renamed} You cannot undo this.`,
    action: 'Discard changes',
  };
}

/** The confirmation text for discarding a hunk or some lines. */
export function discardLinesText(file: string, lines: number, wholeHunk: boolean): { title: string; body: string; action: string } {
  const what = wholeHunk ? 'this hunk' : plural(lines, 'selected line');
  return {
    title: `Discard ${what}?`,
    body: `${wholeHunk ? `The ${plural(lines, 'changed line')} in this hunk of ${file} go` : `The ${plural(lines, 'selected line')} in ${file} go`} back to the staged version, or the last commit if nothing is staged. You cannot undo this.`,
    action: wholeHunk ? 'Discard hunk' : 'Discard lines',
  };
}

const OPERATION_NAMES: Record<string, string> = { merge: 'merge', rebase: 'rebase', 'cherry-pick': 'cherry-pick', revert: 'revert' };

export function operationName(operation: string | null | undefined): string {
  return OPERATION_NAMES[operation ?? ''] ?? 'merge';
}

/** The conflict panel's heading. */
export function conflictHeading(state: RepoState): string {
  const op = operationName(state.operation);
  const what = op.charAt(0).toUpperCase() + op.slice(1);
  if (state.conflicted.length === 0) return `${what} paused. No conflicts are left.`;
  return `${what} stopped on ${plural(state.conflicted.length, 'conflict')}`;
}

/** The instructions sent to the chat's agent to resolve conflicts. */
export function conflictPrompt(state: RepoState, excerpts: ConflictExcerpt[]): string {
  const op = operationName(state.operation);
  const into = state.branch ? ` on branch ${state.branch}` : '';
  const incoming = state.incoming ? ` (${state.incoming})` : '';
  const list = (excerpts.length > 0 ? excerpts.map((e) => `- ${e.path}${e.regions > 0 ? ` (${plural(e.regions, 'conflict region')})` : ''}`) : state.conflicted.map((f) => `- ${f}`)).join('\n');
  const regions = excerpts
    .filter((e) => e.excerpt)
    .map((e) => `### ${e.path}\n\`\`\`\n${e.excerpt.trimEnd()}\n\`\`\`${e.truncated ? '\n(Cut short; open the file for the rest.)' : ''}`)
    .join('\n\n');
  return [
    `Resolve the ${op} conflicts in ${state.repo}${into}${incoming}.`,
    '',
    'Conflicted files:',
    list,
    '',
    'For each file, edit it so it keeps what both sides meant, then remove every conflict marker line (<<<<<<<, ======= and >>>>>>>).',
    `Do not run git add, git commit or git ${op} --continue, and do not abort. When you are done, tell me and I will press Continue in Noyce.`,
    'If you cannot tell which side is right, stop and ask me.',
    ...(regions ? ['', 'The conflict regions as they are now (line numbers on the left):', '', regions] : []),
  ].join('\n');
}

const MAX_HOOK_PROMPT = 8000;

/** The instructions sent to the chat's agent when a commit hook refused a commit. */
export function hookPrompt(failure: HookFailure): string {
  const output = failure.output.length > MAX_HOOK_PROMPT ? `...\n${failure.output.slice(-MAX_HOOK_PROMPT)}` : failure.output;
  return [
    `The ${failure.hook} hook stopped my commit. Fix the problems it reports, then tell me when you are done; I will commit again from Noyce.`,
    'Do not commit, and do not skip or turn off the hook.',
    '',
    'Hook output:',
    '```text',
    output.trimEnd(),
    '```',
  ].join('\n');
}

/** The line under the commit box saying who wrote the message. */
export function authorshipText(written: Authorship, staged: boolean, next = 'commit'): { tag: string; text: string } {
  if (written.source === 'agent') {
    // Another agent than the chat's own wrote it: the note says which and why.
    if (written.note) return { tag: written.agent ?? 'Agent', text: `${written.note} Read it before you ${next}.` };
    return { tag: written.agent ?? 'Agent', text: `Written from the ${staged ? 'staged changes' : 'changes'}. Read it before you ${next}.` };
  }
  const note = (written.note ?? '').replace(/^Template:\s*/, '');
  return { tag: 'Template', text: note || 'No agent wrote this. Edit it before you commit.' };
}

/** The body of the force push confirmation. */
export function forcePushText(preview: ForcePreview): string {
  const lease = 'If anyone pushes after this check, Noyce stops and overwrites nothing.';
  if (preview.replaced_count === 0) {
    return `${preview.upstream} has nothing your branch lacks, so a normal Push is enough. Force pushing does the same thing here. ${lease}`;
  }
  return `This replaces ${preview.upstream} with your ${preview.branch}. ${plural(preview.replaced_count, 'commit')} on ${preview.upstream} will no longer be on the branch, for everyone who uses it. ${lease}`;
}
