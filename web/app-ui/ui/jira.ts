export interface JiraProjectTransitions {
  on_pr_open?: string;
  on_pr_merge?: string;
}

export interface JiraConfigPublic {
  site_url: string;
  email: string;
  has_token: boolean;
  project_transitions: Record<string, JiraProjectTransitions>;
}

export interface JiraIssue {
  key: string;
  summary: string;
  description: string;
  status: string;
  project_key: string;
  url: string;
  issue_type?: string;
  assignee?: string;
}

export interface JiraTransition {
  id: string;
  name: string;
  to_status?: string;
}

export interface JiraSessionLink {
  key: string;
  summary: string;
  status: string;
  url: string;
  project_key: string;
  pr_url?: string;
}

export interface JiraTestResult {
  ok: boolean;
  account_id: string;
  display_name: string;
  email_address?: string;
}

export function branchNameForIssue(key: string): string {
  const cleaned = key
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
  return cleaned || 'jira-issue';
}

export function initialPromptForIssue(
  issue: Pick<JiraIssue, 'key' | 'summary' | 'description'>,
): string {
  const head = `${issue.key}: ${issue.summary.trim()}`;
  const desc = issue.description.trim();
  return desc ? `${head}\n\n${desc}` : head;
}

export function buildJiraSearchParams(opts: {
  jql?: string;
  q?: string;
  mine?: boolean;
}): string {
  const params = new URLSearchParams();
  const customJql = opts.jql?.trim();
  if (customJql) {
    params.set('jql', customJql);
    return params.toString();
  }
  params.set('mine', String(opts.mine ?? true));
  const query = opts.q?.trim();
  if (query) params.set('q', query);
  return params.toString();
}

export function isValidJiraSiteUrl(raw: string): boolean {
  const trimmed = raw.trim().replace(/\/+$/, '');
  if (!trimmed) return false;
  const lower = trimmed.toLowerCase();
  const allowed =
    lower.startsWith('https://') ||
    lower.startsWith('http://127.0.0.1') ||
    lower.startsWith('http://localhost');
  if (!allowed) return false;
  const host = trimmed.split('://')[1]?.split('/')[0] ?? '';
  return Boolean(host) && !/\s/.test(host);
}

export function formatJiraError(err: unknown, fallback: string): string {
  if (err instanceof Error && err.message.trim()) return err.message.trim();
  if (typeof err === 'string' && err.trim()) return err.trim();
  return fallback;
}
