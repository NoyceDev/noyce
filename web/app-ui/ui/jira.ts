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
  priority?: string;
  updated?: string;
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

/** The command that searches Jira: custom JQL alone, or Assigned to me and a key or summary search. */
export function jiraSearchRequest(opts: {
  jql?: string;
  q?: string;
  mine?: boolean;
}): Record<string, unknown> {
  const customJql = opts.jql?.trim();
  if (customJql) return { type: 'jira_issues', jql: customJql };
  const query = opts.q?.trim();
  return { type: 'jira_issues', mine: opts.mine ?? true, ...(query ? { q: query } : {}) };
}

/** Jira goes through the console's command channel, so a paired phone reaches it over Remote as the computer does. */
type Commands = { command(request: Record<string, unknown>, reply: string, timeoutMs?: number): Promise<Record<string, unknown>> };

export async function searchJiraIssues(source: Commands, opts: Parameters<typeof jiraSearchRequest>[0]): Promise<JiraIssue[]> {
  const reply = await source.command(jiraSearchRequest(opts), 'jira_issues', 20000);
  return Array.isArray(reply.issues) ? (reply.issues as JiraIssue[]) : [];
}

/** A chat's linked issue: reads it, links `issue`, or unlinks it when `issue` is null. */
export async function jiraLink(source: Commands, sessionId: string, issue?: JiraSessionLink | null): Promise<JiraSessionLink | null> {
  const change = issue === null ? { clear: true } : issue ? { issue } : {};
  const reply = await source.command({ type: 'jira_link', session_id: sessionId, ...change }, 'jira_link', 20000);
  return (reply.issue as JiraSessionLink | null | undefined) ?? null;
}

export function isValidJiraSiteUrl(raw: string): boolean {
  const trimmed = raw.trim().replace(/\/+$/, '');
  if (!trimmed) return false;
  const match = /^(https?):\/\/([^/?#]*)/i.exec(trimmed);
  if (!match) return false;
  const host = match[2];
  if (!host || /[\s@]/.test(host)) return false;
  if (match[1].toLowerCase() === 'https') return true;
  const bare = host.replace(/:\d+$/, '').toLowerCase();
  return bare === 'localhost' || bare === '127.0.0.1';
}

/** Jira project keys are an uppercase letter followed by uppercase letters or digits. */
export function isValidJiraProjectKey(raw: string): boolean {
  return /^[A-Z][A-Z0-9]+$/.test(raw.trim().toUpperCase());
}

export function formatJiraError(err: unknown, fallback: string): string {
  if (err instanceof Error && err.message.trim()) return err.message.trim();
  if (typeof err === 'string' && err.trim()) return err.trim();
  return fallback;
}

/** The daemon's machine-readable code (for example jira_not_configured), when it sent one. */
export function jiraErrorCode(err: unknown): string {
  const e = err as { code?: unknown; reply?: { code?: unknown } } | null;
  const code = e?.code ?? e?.reply?.code;
  return typeof code === 'string' ? code : '';
}

/** Errors that the Jira settings screen can fix. */
export function jiraErrorNeedsSettings(code: string): boolean {
  return code === 'jira_not_configured' || code === 'jira_bad_token' || code === 'jira_site_unreachable';
}

/** A status colour from its words, since Jira workflows are free text. Always shown with the label. */
export function jiraStatusTone(status: string): 'ok' | 'info' | 'danger' | 'warn' | 'muted' {
  const s = status.toLowerCase();
  if (/(done|closed|resolved|complete|released|shipped)/.test(s)) return 'ok';
  if (/(block|reject|won't|wont|cancel)/.test(s)) return 'danger';
  if (/(review|qa|test|verify|validation)/.test(s)) return 'warn';
  if (/(progress|doing|develop|started)/.test(s)) return 'info';
  return 'muted';
}

/** Jira sends `2026-12-09T14:30:24.000+0000`; show it as a local, readable date. */
export function jiraUpdated(value: string): string {
  const time = Date.parse(value.replace(/([+-]\d\d)(\d\d)$/, '$1:$2'));
  return Number.isNaN(time) ? value : new Date(time).toLocaleDateString(undefined, { dateStyle: 'medium' });
}
