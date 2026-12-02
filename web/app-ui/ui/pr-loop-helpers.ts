export type CheckState = 'passed' | 'failed' | 'running' | 'pending' | 'skipped';

export type PrCheck = {
  name: string;
  state: CheckState;
  conclusion?: string | null;
  duration_secs?: number | null;
  details_url?: string | null;
  run_id?: string | null;
};

export type PrReviewComment = {
  id: string;
  author: string;
  state: string;
  body: string;
  path?: string | null;
  line?: number | null;
  submitted_at?: string | null;
};

export type StackEntry = {
  branch: string;
  base_branch: string;
  pr_number?: number | null;
  pr_state?: string | null;
  pr_url?: string | null;
  is_current: boolean;
  parent_merged: boolean;
  rebase_hint?: string | null;
};

export type PrDetails = {
  forge: 'github' | 'gitlab' | 'bitbucket';
  number: number;
  url: string;
  state: string;
  title: string;
  body: string;
  head_branch: string;
  base_branch: string;
  mergeable: string;
  checks: PrCheck[];
  reviews: PrReviewComment[];
};

export type DraftProposal = {
  commit_message: string;
  pr_title: string;
  pr_body: string;
};

export type PrWatchConfig = {
  watch_enabled: boolean;
  auto_fix: boolean;
  last_ci_state?: string | null;
};

export type CiWatchEvent =
  | { action: 'none' }
  | { action: 'offer_fix'; failing_checks: string[]; message: string }
  | { action: 'auto_fix'; failing_checks: string[]; prompt: string };

export function formatDuration(secs?: number | null): string {
  if (secs == null || !Number.isFinite(secs) || secs < 0) return '-';
  if (secs < 60) return `${Math.round(secs)}s`;
  const m = Math.floor(secs / 60);
  const s = Math.round(secs % 60);
  if (m < 60) return s > 0 ? `${m}m ${s}s` : `${m}m`;
  const h = Math.floor(m / 60);
  const remM = m % 60;
  return remM > 0 ? `${h}h ${remM}m` : `${h}h`;
}

export function checkStateBadge(state: CheckState): { label: string; tone: 'ok' | 'warn' | 'danger' | 'muted' } {
  switch (state) {
    case 'passed':
      return { label: 'PASS', tone: 'ok' };
    case 'failed':
      return { label: 'FAIL', tone: 'danger' };
    case 'running':
      return { label: 'RUN', tone: 'warn' };
    case 'pending':
      return { label: 'WAIT', tone: 'muted' };
    case 'skipped':
      return { label: 'SKIP', tone: 'muted' };
  }
}

export function formatFixChecksPrompt(branch: string, prNumber: number | null, checks: PrCheck[], logs: Record<string, string>): string {
  const ref = prNumber ? `PR #${prNumber} on branch \`${branch}\`` : `branch \`${branch}\``;
  const lines = [
    `Fix the failing CI checks on ${ref}. Inspect the root cause, apply the fix, and re-run local checks.`,
  ];
  for (const c of checks) {
    lines.push(`- Check: ${c.name}${c.details_url ? ` (${c.details_url})` : ''}`);
    const log = logs[c.name];
    if (log && log.trim()) {
      lines.push('```text');
      lines.push(log.trim());
      lines.push('```');
    }
  }
  return lines.join('\n');
}

export function formatFixCommentPrompt(branch: string, prNumber: number | null, comment: PrReviewComment): string {
  const ref = prNumber ? `PR #${prNumber} on branch \`${branch}\`` : `branch \`${branch}\``;
  const loc = comment.path ? (comment.line ? ` at \`${comment.path}:${comment.line}\`` : ` in \`${comment.path}\``) : '';
  return `Address this review feedback on ${ref} from @${comment.author}${loc} (${comment.state}):\n\n${comment.body}\n\nMake the fix, verify tests pass, and summarize what changed.`;
}
