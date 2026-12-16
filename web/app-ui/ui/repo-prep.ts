// Starting a chat from a hosted repository: the shapes the desktop sends, and the words shown.

/** A provider the profile can list repositories from. */
export interface RepoProvider { provider: string; name: string; via: string }

/** One repository in a provider's list. */
export interface RepoItem {
  provider: string;
  full_name: string;
  owner: string;
  name: string;
  clone_url: string;
  default_branch: string | null;
  private: boolean;
  updated_at: string | null;
}

/** What the person picked: a listed repository, or an address they typed (`provider` null). */
export interface RepoChoice { provider: string | null; cloneUrl: string; fullName: string; branch: string | null }

export type StepState = 'pending' | 'running' | 'done' | 'failed' | 'canceled';

export interface PrepStep { id: string; label: string; state: StepState; detail: string; output: string }

/** A preparation, as `repo_prep` replies carry it. */
export interface RepoPrep {
  id: string;
  phase: 'running' | 'done' | 'failed' | 'canceled';
  steps: PrepStep[];
  error: string | null;
  repo: { provider: string | null; display: string; clone_url: string };
  machine: string;
  branch: string | null;
  clone_path: string | null;
  worktree_path: string | null;
  session_id: string | null;
  /** The new project's folder while the launch waits for the trust question. */
  waiting_trust?: string | null;
  attempts: number;
}

/** The tab that takes a typed address. */
export const CLONE_URL_TAB = 'url';

/** A typed clone address checked before it is sent; '' when it looks usable. */
export function cloneUrlProblem(raw: string): string {
  const url = raw.trim();
  if (!url) return 'Enter the clone URL of the repository.';
  if (/\s/.test(url) || url.startsWith('-') || url.includes('::')) return 'That does not look like a Git address. Copy the clone URL from the repository page.';
  if (/^http:\/\//i.test(url)) return 'Use the https:// address: Noyce never sends sign-ins unencrypted.';
  const scheme = /^([a-z][a-z0-9+.-]*):\/\//i.exec(url);
  if (scheme) {
    if (!/^(https|ssh)$/i.test(scheme[1])) return 'Enter an https:// or ssh:// address, or one like git@host:owner/repo.git.';
    const authority = url.slice(scheme[0].length).split('/')[0];
    const at = authority.lastIndexOf('@');
    if (at >= 0 && authority.slice(0, at).includes(':')) return 'Remove the password or token from the address. Git asks your credential manager instead.';
    if (at >= 0 && /^https$/i.test(scheme[1])) return 'Remove the user name from the address (the part before @).';
    if (url.slice(scheme[0].length).split('/').filter(Boolean).length < 2) return 'The address does not name a repository (owner/name).';
    return '';
  }
  if (/^[^/:]{2,}:[^/].*\/?/.test(url)) return '';
  return 'Enter an https:// or ssh:// address, or one like git@host:owner/repo.git.';
}

/** The host an address clones from, for the note under the picker. */
export function hostOf(url: string): string {
  const trimmed = url.trim();
  const scheme = /^[a-z][a-z0-9+.-]*:\/\/([^/]*)/i.exec(trimmed);
  const authority = scheme ? scheme[1] : trimmed.split(':')[0];
  return authority.split('@').pop() || '';
}

/** `owner/name` of a typed address. */
export function nameOf(url: string): string {
  const path = url.trim().replace(/^[a-z][a-z0-9+.-]*:\/\/[^/]*\//i, '').replace(/^[^/:]+:/, '');
  return path.replace(/\.git\/?$/, '').replace(/\/+$/, '').split('/').slice(-2).join('/');
}

/** The word shown before a step's label. */
export function stepWord(state: StepState): string {
  switch (state) {
    case 'running': return 'Working';
    case 'done': return 'Done';
    case 'failed': return 'Stopped';
    case 'canceled': return 'Cancelled';
    default: return 'Waiting';
  }
}

/** One line for screen readers and the collapsed view. */
export function prepSummary(prep: RepoPrep): string {
  if (prep.phase === 'done') return `${prep.repo.display} is ready. Starting the chat.`;
  if (prep.phase === 'canceled') return 'Preparation cancelled.';
  if (prep.phase === 'failed') return prep.error || 'Preparation stopped.';
  const at = prep.steps.findIndex((s) => s.state === 'running');
  const index = at >= 0 ? at : prep.steps.findIndex((s) => s.state === 'pending');
  const step = prep.steps[index];
  return step ? `Step ${index + 1} of ${prep.steps.length}: ${step.label}` : 'Preparing';
}
