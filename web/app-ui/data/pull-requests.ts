// What the Pull requests page shows, as the desktop read it (Rust: pull_requests.rs), and how the
// page filters it. Nothing here asks a host anything.
import type { Place } from './new-chat-place';

export interface PullRequest {
  provider: 'github' | 'gitlab' | 'bitbucket';
  repo: string;
  number: number;
  title: string;
  url: string;
  draft: boolean;
  author: string;
  mine: boolean;
  review_requested: boolean;
  created_at: string;
  updated_at: string;
  checks: 'passing' | 'failing' | 'running' | 'waiting' | 'stopped' | 'none' | 'unknown';
  review: 'approved' | 'changes_requested' | 'waiting' | 'none';
  /** `null` when the host does not say. */
  conflicts: boolean | null;
  source_branch: string;
  target_branch: string;
  fork: boolean;
  projects: { id: string; name: string; folder: string; place?: Place }[];
  chat_id: string | null;
  /** It came from a chat this phone may not see. */
  chat_hidden?: boolean;
}

export interface PullRequestHost {
  id: string;
  provider: PullRequest['provider'];
  name: string;
  host: string;
  /** Named only when more than one profile is in use. */
  profile: string | null;
  projects: number;
  left_out: number;
  reading: boolean;
  read_at: string | null;
  next_read_in: number;
  error: { code: string; message: string } | null;
  unseen: string[];
  /** Stopped WSL distributions whose own sign-in was not used, when something is missing. */
  asleep: string[];
  more: { repo: string; total: number }[];
}

export interface PullRequestPage {
  reading: boolean;
  pull_requests: PullRequest[];
  hosts: PullRequestHost[];
  machines: { name: string; reading: boolean; error: string | null }[];
  elsewhere: { host: string; projects: string[] }[];
  without: string[];
}

export type Whose = 'all' | 'mine' | 'review' | 'noyce';
export type State = '' | 'ready' | 'failing' | 'changes' | 'conflicts' | 'draft';

export const WHOSE: [Whose, string][] = [['all', 'All'], ['mine', 'Yours'], ['review', 'Your review'], ['noyce', 'From chats']];
export const STATES: [State, string][] = [
  ['', 'Any state'], ['ready', 'Approved, checks pass'], ['failing', 'Checks failing'], ['changes', 'Changes requested'], ['conflicts', 'Has conflicts'], ['draft', 'Drafts'],
];

export function isWhose(pr: PullRequest, whose: Whose): boolean {
  if (whose === 'mine') return pr.mine;
  if (whose === 'review') return pr.review_requested;
  if (whose === 'noyce') return pr.chat_id !== null || pr.chat_hidden === true;
  return true;
}

function isIn(pr: PullRequest, state: State): boolean {
  switch (state) {
    case 'ready': return !pr.draft && pr.review === 'approved' && pr.checks === 'passing' && pr.conflicts !== true;
    case 'failing': return pr.checks === 'failing';
    case 'changes': return pr.review === 'changes_requested';
    case 'conflicts': return pr.conflicts === true;
    case 'draft': return pr.draft;
    default: return true;
  }
}

/** The pull requests of a project in a state that hold every word typed, whoever's they are. */
export function matching(prs: readonly PullRequest[], { project, state, query }: { project: string; state: State; query: string }): PullRequest[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return prs.filter((pr) => {
    if (!isIn(pr, state) || (project && !pr.projects.some((p) => p.id === project))) return false;
    const text = `${pr.title} ${pr.repo} #${pr.number} !${pr.number} ${pr.author} ${pr.source_branch} ${pr.projects.map((p) => p.name).join(' ')}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
}

/** The projects that have a pull request on the page, by name. */
export function projectsOf(prs: readonly PullRequest[]): { id: string; name: string }[] {
  const seen = new Map<string, string>();
  for (const pr of prs) for (const p of pr.projects) seen.set(p.id, p.name);
  return [...seen].map(([id, name]) => ({ id, name })).sort((a, b) => a.name.localeCompare(b.name));
}

/** `#12`, or GitLab's `!12`. */
export const numberOf = (pr: PullRequest) => `${pr.provider === 'gitlab' ? '!' : '#'}${pr.number}`;

type Tone = 'ok' | 'warn' | 'danger' | 'info' | 'muted';

/** What stands out about it, in words. What the host does not say is left out, never guessed. */
export function badges(pr: PullRequest): [Tone, string][] {
  const out: [Tone, string][] = [];
  if (pr.draft) out.push(['muted', 'Draft']);
  if (pr.conflicts) out.push(['danger', 'Conflicts']);
  const checks: Partial<Record<PullRequest['checks'], [Tone, string]>> = {
    passing: ['ok', 'Checks pass'], failing: ['danger', 'Checks fail'], running: ['info', 'Checks running'], waiting: ['warn', 'Checks wait'], stopped: ['warn', 'Checks stopped'], unknown: ['muted', 'Checks not read'],
  };
  const review: Partial<Record<PullRequest['review'], [Tone, string]>> = {
    approved: ['ok', 'Approved'], changes_requested: ['warn', 'Changes requested'], waiting: ['info', 'Waits for review'],
  };
  for (const said of [checks[pr.checks], review[pr.review]]) if (said) out.push(said);
  return out;
}

/** The first message of a chat started on a pull request, for the person to change before sending. */
export function startText(pr: PullRequest): string {
  const from = pr.fork ? `It comes from a fork, from the branch ${pr.source_branch}` : `Its branch is ${pr.source_branch}`;
  return `Work on ${pr.provider === 'gitlab' ? 'merge' : 'pull'} request ${numberOf(pr)} of ${pr.repo}: "${pr.title}"
${pr.url}

${from}, and it goes into ${pr.target_branch}. Fetch and check out its code before you change anything. Then read the request, its reviews and its checks, and tell me where it stands and what is left to do. Do not merge it.`;
}

/** What was typed before stays under the new text; a text put there by an earlier press does not. */
export function draftFor(text: string, before: string, lastPut: string): string {
  const kept = lastPut && before.startsWith(lastPut) ? before.slice(lastPut.length).trim() : before.trim();
  return kept ? `${text}\n\n${kept}` : text;
}

export interface Problem {
  key: string;
  text: string;
  /** The Settings section that fixes it. */
  settings?: 'GitHub' | 'GitLab' | 'Bitbucket';
}

const some = (names: readonly string[]) => (names.length > 3 ? `${names.slice(0, 3).join(', ')} and ${names.length - 3} more` : names.join(', '));

/** What is missing from the page and why, one line each. */
export function problems(page: PullRequestPage): Problem[] {
  const out: Problem[] = [];
  for (const host of page.hosts) {
    const settings = host.name as Problem['settings'];
    const who = host.profile ? ` (profile ${host.profile})` : '';
    if (host.error) {
      const signIn = host.error.code === 'sign_in' || host.error.code === 'refused';
      out.push({
        // Another trouble with the same host is another line, also when this one was closed.
        key: `${host.id}:error:${host.error.code}`,
        text: `${host.name}${who}: ${host.error.message}${host.read_at && !signIn ? ' What was read last is still shown.' : ''}`,
        ...(signIn ? { settings } : {}),
      });
    }
    if (host.unseen.length) {
      out.push({ key: `${host.id}:unseen`, text: `${host.name}${who} does not show ${some(host.unseen)} to your sign-in.`, settings });
    }
    for (const distro of host.asleep) {
      out.push({ key: `${host.id}:asleep:${distro}`, text: `Projects in ${distro} are not read with its own ${host.name} sign-in while it is stopped. They are read once it runs.` });
    }
    const mine = host.provider === 'bitbucket' ? '' : ', with all of yours';
    for (const { repo, total } of host.more) out.push({ key: `${host.id}:${repo}`, text: `${repo} has ${total} open. The ones changed last are listed${mine}.` });
    if (host.left_out) out.push({ key: `${host.id}:left`, text: `${host.name}${who}: the ${host.projects} repositories used last are read. ${host.left_out} more are left out.` });
  }
  for (const machine of page.machines) if (machine.error) out.push({ key: `machine:${machine.name}`, text: `Projects on ${machine.name}: ${machine.error}` });
  for (const { host, projects } of page.elsewhere) {
    out.push({ key: `host:${host}`, text: `${some(projects)}: Noyce does not know ${host}. If it is your GitLab server, add it in Settings.`, settings: 'GitLab' });
  }
  if (page.without.length) {
    out.push({ key: 'without', text: `${some(page.without)}: no address on GitHub, GitLab or Bitbucket was found.` });
  }
  return out;
}

const CLOSED = 'noyce-pulls-closed';

/** The lines the person closed on this device, by key. */
export function closedProblems(): string[] {
  try { const kept: unknown = JSON.parse(localStorage.getItem(CLOSED) || '[]'); return Array.isArray(kept) ? kept.filter((it) => typeof it === 'string') : []; } catch { return []; }
}

export function keepClosed(keys: readonly string[]): void {
  try { localStorage.setItem(CLOSED, JSON.stringify(keys)); } catch { /* They show again next time. */ }
}

/** What stays closed after a whole read: a line that went away shows again when it comes back. */
export const stillClosed = (closed: readonly string[], now: readonly Problem[]): string[] => closed.filter((key) => now.some((it) => it.key === key));
