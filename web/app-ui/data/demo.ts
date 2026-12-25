// DemoSource: a fixed, made-up workspace for the live demo on the website. It runs the real
// app with no desktop, no account and no network. The story: Claude Code is close to its
// limit on a checkout task, and one press moves the conversation to Codex.
import type { PullRequest, PullRequestPage } from './pull-requests';
import { DemoAutomations } from './demoAutomations';
import { DemoSpotify } from './demoSpotify';
import { DEMO_DEVICE_MESSAGES, DemoDevice } from './demo-device';
import { DemoJake } from './demo-jake';
import { DemoPlugins } from './demo-plugins';
import { demoAgentGraph, demoAgentGraphSession } from './demo-graph';
import type { ActivityDismissRequest, ActivityFeedPage, ActivityFeedQuery, ActivityItem, Agent, Approval, Change, Chat, DeleteChatOptions, Insights, Message, Model, Project, ProviderLimits, Range, Reply, Source, PreparedHandoff, SwitchResult, Today } from './source';

const NOW = Date.now();
const ago = (min: number) => new Date(NOW - min * 60000).toISOString();
const ahead = (min: number) => new Date(NOW + min * 60000).toISOString();

const PATCH = `@@ -12,6 +12,18 @@ export function CheckoutForm({ cart }: Props) {
   const [address, setAddress] = useState<Address | null>(null);
+  const saved = useSavedAddresses();
+
+  // Offer saved addresses first; a new one can still be typed.
+  if (saved.length && !address) {
+    return (
+      <AddressPicker
+        addresses={saved}
+        onPick={setAddress}
+        onNew={() => setAddress(emptyAddress())}
+      />
+    );
+  }
-  return <AddressForm onSubmit={setAddress} />;
+  return <AddressForm initial={address} onSubmit={setAddress} />;
`;

const TEST_PATCH = `@@ -4,7 +4,9 @@ describe('checkout', () => {
-  it('submits an address', async () => {
+  it('offers saved addresses before the form', async () => {
+    mockSaved([home]);
     render(<CheckoutForm cart={cart} />);
-    await fill(address);
+    await pick('Home');
+    expect(screen.getByText('Pay now')).toBeEnabled();
`;

/** A file as runs of unchanged lines and edits, so the demo can print its diff with any amount of context. */
type DemoSegment = { same: string[] } | { del: string[]; add: string[] };

/** The unified diff of `segments` with `context` unchanged lines around each edit (git's hunk merging included). */
function demoUnified(segments: DemoSegment[], context: number): string {
  const lines: { mark: ' ' | '-' | '+'; text: string; oldLine: number; newLine: number }[] = [];
  let oldLine = 1;
  let newLine = 1;
  for (const seg of segments) {
    if ('same' in seg) for (const text of seg.same) lines.push({ mark: ' ', text, oldLine: oldLine++, newLine: newLine++ });
    else {
      for (const text of seg.del) lines.push({ mark: '-', text, oldLine: oldLine++, newLine });
      for (const text of seg.add) lines.push({ mark: '+', text, oldLine, newLine: newLine++ });
    }
  }
  const near = lines.map(() => false);
  lines.forEach((line, i) => {
    if (line.mark === ' ') return;
    for (let k = Math.max(0, i - context); k <= Math.min(lines.length - 1, i + context); k++) near[k] = true;
  });
  let out = '';
  for (let i = 0; i < lines.length;) {
    if (!near[i]) { i += 1; continue; }
    let j = i;
    while (j < lines.length && near[j]) j += 1;
    const hunk = lines.slice(i, j);
    const oldCount = hunk.filter((l) => l.mark !== '+').length;
    const newCount = hunk.filter((l) => l.mark !== '-').length;
    out += `@@ -${hunk[0].oldLine},${oldCount} +${hunk[0].newLine},${newCount} @@\n` + hunk.map((l) => l.mark + l.text + '\n').join('');
    i = j;
  }
  return out;
}

const range = (from: number, to: number, line: (n: number) => string) => Array.from({ length: to - from + 1 }, (_, i) => line(from + i));

/** A longer file with edits far apart: shows folds, Next change, Ignore whitespace and Wrap lines. */
const ADDRESS_SEGMENTS: DemoSegment[] = [
  { same: ["import { useEffect, useState } from 'react';", "import { api } from '../api';", "import type { Address } from './types';", ''] },
  { del: ['const CACHE_MS = 30_000;'], add: ['// Saved addresses change rarely; a minute keeps checkout snappy.', 'const CACHE_MS = 60_000;'] },
  { same: ['', 'let cached: { at: number; list: Address[] } | null = null;', '', ...range(9, 30, (n) => `// Notes on address rules, part ${n - 8}: keep this list in sync with the server.`), ''] },
  { same: ['export function useSavedAddresses(): Address[] {', '  const [list, setList] = useState<Address[]>(cached?.list ?? []);', '  useEffect(() => {'] },
  { del: ['    if (cached && Date.now() - cached.at < CACHE_MS) return;', '    api.get("/addresses").then((r) => { cached = { at: Date.now(), list: r }; setList(r); });'],
    add: ['      if (cached && Date.now() - cached.at < CACHE_MS) return;', '      api.get("/addresses").then((r) => { cached = { at: Date.now(), list: r }; setList(r); });'] },
  { same: ['  }, []);', '  return list;', '}', '', ...range(39, 62, (n) => `// Formatting helper ${n - 38} for postcodes and street names in every supported country.`), ''] },
  { same: ['export function formatAddress(a: Address): string {'] },
  { del: ['  return [a.line1, a.city].join(", ");'],
    add: ['  // One line for the picker: street, optional second line, city and postcode, skipping any part the customer left empty so there are no double commas.', '  return [a.line1, a.line2, a.city, a.postcode].filter(Boolean).join(", ");'] },
  { same: ['}', ''] },
];

const CHANGES: Change[] = [
  { file: 'src/checkout/CheckoutForm.tsx', added: 13, removed: 1, patch: PATCH },
  { file: 'src/checkout/useSavedAddresses.ts', added: 6, removed: 4, patch: demoUnified(ADDRESS_SEGMENTS, 3) },
  { file: 'src/checkout/checkout.test.tsx', added: 4, removed: 2, patch: TEST_PATCH },
];

/** One demo file's unstaged diff in the Git pane's line view, parsed from its patch. */
function demoFileDiffs(path: string) {
  const change = CHANGES.find((c) => c.file === path);
  const hunks: { header: string; old_start: number; old_lines: number; new_start: number; new_lines: number; lines: { kind: 'ctx' | 'add' | 'del'; text: string; old: number | null; new: number | null }[] }[] = [];
  let oldNo = 0;
  let newNo = 0;
  for (const line of (change?.patch ?? '').split('\n')) {
    const head = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(line);
    if (head) {
      oldNo = Number(head[1]);
      newNo = Number(head[3]);
      hunks.push({ header: line, old_start: oldNo, old_lines: Number(head[2] ?? 1), new_start: newNo, new_lines: Number(head[4] ?? 1), lines: [] });
      continue;
    }
    const hunk = hunks[hunks.length - 1];
    if (!hunk || line.startsWith('\\')) continue;
    if (line.startsWith('+')) hunk.lines.push({ kind: 'add', text: line.slice(1), old: null, new: newNo++ });
    else if (line.startsWith('-')) hunk.lines.push({ kind: 'del', text: line.slice(1), old: oldNo++, new: null });
    else if (line.startsWith(' ')) hunk.lines.push({ kind: 'ctx', text: line.slice(1), old: oldNo++, new: newNo++ });
  }
  const unstaged = hunks.length > 0 ? { path, kind: 'modified', revision: 'demo', whole_file_only: null, hunks } : null;
  return { path, staged: null, unstaged, untracked: false };
}

/** The diff text `session_changes` returns: every file, or one file with `context` unchanged lines. */
function demoDiff(path?: string, context?: number): string {
  const header = (file: string) => `diff --git a/${file} b/${file}\n--- a/${file}\n+++ b/${file}\n`;
  if (path === 'src/checkout/useSavedAddresses.ts' && context) return header(path) + demoUnified(ADDRESS_SEGMENTS, context);
  return CHANGES.filter((c) => !path || c.file === path).map((c) => header(c.file) + c.patch).join('');
}

/** The pull request the checkout chat opened, as the PR tab and the Git pane read it. */
function demoPrView() {
  const yes = { available: true, reason: null };
  const hunk = PATCH.split('\n').slice(0, 6).join('\n');
  return {
    forge: 'github', number: 128, title: 'Offer saved addresses at checkout', url: 'https://github.com/acme/storefront/pull/128',
    body: 'Checkout shows saved addresses before the address form. A new address still opens the full form.\n\nTested with the checkout suite and by hand in Chrome and Safari.',
    state: 'OPEN', is_draft: false, author: 'demo', head_branch: 'feat/checkout-a11y', base_branch: 'main', mergeable: 'MERGEABLE', review_decision: 'CHANGES_REQUESTED',
    checks: [
      { name: 'build', state: 'passed', conclusion: 'SUCCESS', duration_secs: 94, details_url: 'https://github.com/acme/storefront/actions/runs/1/job/11', run_id: '11' },
      { name: 'test (ubuntu-latest)', state: 'failed', conclusion: 'FAILURE', duration_secs: 212, details_url: 'https://github.com/acme/storefront/actions/runs/1/job/12', run_id: '12' },
      { name: 'lint', state: 'passed', conclusion: 'SUCCESS', duration_secs: 31, details_url: 'https://github.com/acme/storefront/actions/runs/1/job/13', run_id: '13' },
    ],
    reviews: [
      { id: 'r1', author: 'maya', state: 'CHANGES_REQUESTED', body: 'The picker needs keyboard support before this ships.', submitted_at: ago(50) },
      { id: 'r2', author: 'li', state: 'APPROVED', body: '', submitted_at: ago(20) },
    ],
    comments: [{ id: 'c1', author: 'li', body: 'Screens look right on mobile too.', created_at: ago(25) }],
    threads: [
      {
        id: 'PRRT_demo1', path: 'src/checkout/CheckoutForm.tsx', line: 16, original_line: 16, start_line: null, side: 'new', diff_hunk: hunk,
        is_resolved: false, is_outdated: false, can_reply: true, can_resolve: true, resolve_note: null,
        comments: [
          { id: 't1', author: 'maya', body: 'Arrow keys should move between saved addresses, and Enter should pick one.', created_at: ago(50) },
          { id: 't2', author: 'demo', body: 'Agreed. I will add it with a test.', created_at: ago(45) },
        ],
      },
      {
        id: 'PRRT_demo2', path: 'src/checkout/useSavedAddresses.ts', line: 9, original_line: 9, start_line: null, side: 'new',
        diff_hunk: '@@ -6,4 +6,6 @@\n export function useSavedAddresses() {\n-  return cache.get();\n+  const list = cache.get() ?? [];\n+  return list.filter((a) => !a.archived);',
        is_resolved: false, is_outdated: false, can_reply: true, can_resolve: true, resolve_note: null,
        comments: [{ id: 't3', author: 'maya', body: 'Archived addresses should still show when they were used for this order.', created_at: ago(48) }],
      },
      {
        id: 'PRRT_demo3', path: 'src/checkout/checkout.test.tsx', line: 6, original_line: 6, start_line: null, side: 'new', diff_hunk: TEST_PATCH.split('\n').slice(0, 4).join('\n'),
        is_resolved: true, is_outdated: false, can_reply: true, can_resolve: true, resolve_note: null,
        comments: [{ id: 't4', author: 'li', body: 'Name the test after what the customer sees.', created_at: ago(60) }],
      },
    ],
    capabilities: {
      approve: { available: false, reason: 'You opened this pull request, and GitHub does not let authors approve their own work.' },
      request_changes: { available: false, reason: 'You opened this pull request, and GitHub does not let authors request changes on their own work.' },
      comment: yes, ready: { available: false, reason: 'Only an open draft can be marked ready for review.' }, draft: yes, merge: yes, close: yes,
      reopen: { available: false, reason: 'Only a closed pull request can be reopened.' }, failing_logs: yes,
    },
    notes: [],
    viewer: 'demo',
  };
}

function chat(id: string, title: string, agent: Agent, project: string, state: Chat['state'], min: number, cost: number): Chat {
  return { id, title, agent, project, state, lastAt: ago(min), subagents: [], costUsd: cost, costBasis: 'estimated' };
}

const SEED_MESSAGES: Record<string, Message[]> = {
  checkout: [
    { id: 'm1', role: 'user', text: 'Build checkout with saved addresses. Keep the existing form for new ones.', tool: null, at: ago(42) },
    { id: 'm2', role: 'tool', text: '', tool: 'Read', at: ago(41) },
    { id: 'm3', role: 'tool', text: '', tool: 'Grep', at: ago(41) },
    { id: 'm4', role: 'assistant', text: 'The form lives in `src/checkout/CheckoutForm.tsx`. Saved addresses already come from `useSavedAddresses()`, so I will show a picker first and fall back to the form.', tool: null, at: ago(40) },
    { id: 'm5', role: 'tool', text: '', tool: 'Edit', at: ago(30) },
    { id: 'm6', role: 'tool', text: '', tool: 'Edit', at: ago(29) },
    { id: 'm7', role: 'tool', text: '', tool: 'Bash', at: ago(28) },
    { id: 'm8', role: 'assistant', text: 'Checkout now offers saved addresses before the form, and the test covers it.\n\n- **Picker first** when the customer has saved addresses\n- **New address** still opens the full form\n\nKeyboard navigation in the picker still needs a test.', tool: null, at: ago(4) },
  ],
  flaky: [
    { id: 'f1', role: 'user', text: 'The cart total test fails about one run in ten. Find out why.', tool: null, at: ago(130) },
    { id: 'f2', role: 'tool', text: '', tool: 'Bash', at: ago(128) },
    { id: 'f3', role: 'assistant', text: 'The test reads the total before the discount request settles. I added an await on the discount response; 200 runs in a row pass now.', tool: null, at: ago(120) },
  ],
  pipeline: [
    { id: 'p1', role: 'user', text: 'Clean up the deploy pipeline: one job per environment.', tool: null, at: ago(300) },
    { id: 'p2', role: 'assistant', text: 'Split into `deploy-staging` and `deploy-production`, sharing one build artifact. Production still waits for a manual approval.', tool: null, at: ago(290) },
    { id: 'p3', role: 'assistant', text: 'Should production also wait for the staging smoke test to pass, or only for the manual approval?', tool: null, at: ago(286) },
  ],
  device: DEMO_DEVICE_MESSAGES(ago),
};

const DEMO_NOTE = 'This is a demo. Download Noyce to do this with your own agents.';

const DEMO_WORKER_AGENTS = [
  { id: 'claude-code', name: 'Claude Code', installed: true, provider: 'claude-code', used_pct: 92, stop_pct: 95, blocked: false },
  { id: 'codex', name: 'Codex', installed: true, provider: 'codex', used_pct: 36, stop_pct: 90, blocked: false },
  { id: 'antigravity', name: 'Antigravity', installed: true, provider: 'antigravity', used_pct: 19, stop_pct: 90, blocked: false },
  { id: 'opencode', name: 'OpenCode', installed: true, provider: 'opencode', used_pct: null, stop_pct: 90, blocked: false },
  { id: 'generic-cli:aider', name: 'Aider', installed: true, provider: 'generic-cli:aider', used_pct: null, stop_pct: 90, blocked: false },
];

/** A one-task worker of the checkout chat: finished, checks passed, its pull request not opened yet. */
function demoWorkers(): Record<string, unknown>[] {
  return [{
    id: 'wkr-demo-1', lead_id: 'checkout', agent: 'codex', agent_name: 'Codex', provider: 'codex', task: 'Fix the flaky cart total test.',
    session_id: 'flaky', state: 'finished', started_at: ago(130), finished_at: ago(120), last_output_at: ago(120), last_line: 'Report written',
    limit_used_pct: 36, report: 'The test read the total before the discount request settled. It now waits for it; 200 runs in a row pass.',
    error: null, pr_url: null, pr_number: null, retried_as: null, worktree_path: '~/.noyce/worktrees/storefront/wkr-demo-1',
    branch: 'worker/fix-the-flaky-cart-total-test-3f2a1c', base_branch: 'main',
    steps: [{ name: 'checks', state: 'passed', detail: 'npm test passed in 41s.' }, { name: 'pr', state: 'pending', detail: '' }, { name: 'merge', state: 'pending', detail: '' }],
  }];
}

/** A plan of three workers: one done, one working, one waiting for the first two. */
function demoPlan(): Record<string, unknown> {
  const worker = (id: string, label: string, prompt: string, status: string, session: string | null, deps: string[] = []) => ({
    id, label, agent: 'claude-code', prompt, depends_on: deps, status, dispatched: status !== 'pending', session_id: session,
    worktree_branch: session ? `orch/plan-demo-${id}` : null, output_summary: status === 'completed' ? 'Found 6 places that still render the old address form.' : null, error: null,
    ...(status === 'completed' ? { steps: [{ name: 'checks', state: 'passed', detail: 'npm test passed in 38s.' }, { name: 'pr', state: 'pending', detail: '' }, { name: 'merge', state: 'pending', detail: '' }] } : {}),
  });
  return {
    id: 'plan-demo', title: 'Saved addresses polish', repo_path: '~/code/storefront', max_concurrency: 2, budget_usd: 5, spend: { usd: 1.2, trust: 'estimated', unreported: 0, level: 'below' }, state: 'running',
    workers: [
      worker('w1', 'Worker 1', 'Find every use of the old address form', 'completed', 'checkout-sub-3'),
      worker('w2', 'Worker 2', 'Write keyboard tests for the address picker', 'running', 'checkout-sub-1'),
      worker('w3', 'Worker 3', 'Replace the old form everywhere it is still used', 'pending', null, ['w1', 'w2']),
    ],
  };
}

/** The demo's answer to `export_chat`: the same Markdown shape the desktop builds from its database. */
function demoExport(chat: Chat | undefined, list: Message[], brief: boolean): Record<string, unknown> {
  const title = chat?.title || 'Demo chat';
  const names: Record<string, string> = { 'claude-code': 'Claude Code', codex: 'Codex', antigravity: 'Antigravity' };
  const agent = (chat && names[chat.agent]) || 'Agent';
  const stamp = (at: string) => `${at.slice(0, 19).replace('T', ' ')} UTC`;
  const said = list.filter((m) => m.role !== 'tool' && m.text.trim());
  const tools = list.filter((m) => m.role === 'tool');
  const asks = said.filter((m) => m.role === 'user');
  const reply = [...said].reverse().find((m) => m.role === 'assistant');
  const questions = (reply?.text.match(/[^.!?\n]+\?/g) || []).map((q) => `- ${q.trim()}`);
  const lines = [
    `# ${title}`, '',
    `_Exported from Noyce on ${stamp(new Date().toISOString())}. Anything that looked like a key, token or password was replaced with \`<REDACTED>\`._`, '',
    `- **Project folder:** \`~/code/${chat?.project || 'storefront'}\``,
    ...(chat?.id === 'checkout' ? ['- **Branch:** `feat/checkout-a11y`'] : []),
    `- **Agent:** ${agent}`,
    `- **History:** ${said.length} message${said.length === 1 ? '' : 's'} and ${tools.length} tool step${tools.length === 1 ? '' : 's'}`,
    `- **Chat id:** \`${chat?.id || 'demo'}\``, '',
    '## Handoff brief', '',
    '_Written by Noyce from this chat. It is a starting point: check it against the transcript._', '',
    `**Goal (first request):** ${asks[0]?.text || 'No request from you is stored for this chat.'}`, '',
    ...(asks.length > 1 ? [`**Latest request:** ${asks[asks.length - 1].text}`, ''] : []),
    `**Current state:** ${chat?.state === 'running' ? 'The agent was still working when this was exported.' : 'The agent finished its turn and is waiting for you.'}${reply ? ' Its last reply:' : ''}`, '',
    ...(reply ? reply.text.split('\n').map((line) => `> ${line}`) : []), '',
    '**Open questions:**', ...(questions.length ? questions : ["- None asked in the agent's last reply."]), '',
    ...(said.length > 1 ? ['**Recent messages:**', ...said.filter((m) => m !== reply && (m.role === 'user' || m.role === 'assistant')).slice(-10).map((m) => `- **${m.role === 'user' ? 'You' : 'Agent'}:** ${m.text.replace(/\s+/g, ' ').slice(0, 300)}`), ''] : []),
    ...(chat?.id === 'checkout' ? ['**Files touched (uncommitted changes in the folder now):**', ...CHANGES.map((c) => `- \`${c.file}\``), ''] : []),
  ];
  if (brief) lines.push('_The transcript is not included. Export the whole chat from Noyce to add it._');
  else {
    lines.push('## Transcript', '');
    for (const m of list) {
      if (m.role === 'tool') lines.push(`**Tool step** · ${stamp(m.at)}`, '', `- \`${m.tool || 'tool'}\``, '');
      else if (m.text.trim()) lines.push(`### ${m.role === 'user' ? 'You' : agent} · ${stamp(m.at)}`, '', m.text, '');
    }
  }
  const markdown = `${lines.join('\n')}\n`;
  const slug = title.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '') || 'noyce-chat';
  return { markdown, title, file_name: `${slug}-${new Date().toISOString().slice(0, 10)}.md`, messages: said.length, tool_steps: tools.length, omitted: 0, truncated: false, bytes: markdown.length, brief_only: brief };
}

/** The Pull requests page: one from a chat, one that waits for the visitor, one that fails. */
function demoPullRequests(): PullRequestPage {
  const at = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();
  const pr = (number: number, title: string, more: Partial<PullRequest>): PullRequest => ({
    provider: 'github', repo: 'acme/storefront', number, title, url: `https://github.com/acme/storefront/pull/${number}`, draft: false, author: 'sam', mine: false, review_requested: false,
    created_at: at(50), updated_at: at(2), checks: 'passing', review: 'none', conflicts: false, source_branch: `feat/${number}`, target_branch: 'main', fork: false,
    projects: [{ id: 'storefront', name: 'storefront', folder: '~/code/storefront', place: { kind: 'local' } }], chat_id: null, ...more,
  });
  return {
    reading: false,
    pull_requests: [
      pr(128, 'Checkout works with a keyboard', { mine: true, author: 'you', chat_id: 'checkout', source_branch: 'feat/checkout-a11y', review: 'approved', updated_at: at(1) }),
      pr(126, 'Show delivery dates in the cart', { review_requested: true, review: 'waiting', updated_at: at(5) }),
      pr(121, 'Move prices to the new API', { checks: 'failing', review: 'changes_requested', updated_at: at(30) }),
    ],
    hosts: [{ id: 'default|github|github.com', provider: 'github', name: 'GitHub', host: 'github.com', profile: null, projects: 1, left_out: 0, reading: false, read_at: at(0), next_read_in: 60, error: null, unseen: [], asleep: [], more: [] }],
    machines: [], elsewhere: [], without: [],
  };
}

export class DemoSource implements Source {
  readonly kind = 'local' as const;
  readonly demo = true;
  readonly desktop = null;
  private automations = new DemoAutomations();
  private jake = new DemoJake();
  private plugins = new DemoPlugins();
  private spotify = new DemoSpotify();
  private device = new DemoDevice();
  /** Views listening for news, so the device chat's steps show as they happen. */
  private listeners = new Set<(change: { topics: string[]; chats?: string[] }) => void>();
  private list: Chat[] = [
    {
      ...chat('checkout', 'Build the checkout flow', 'claude-code', 'storefront', 'running', 1, 4.12),
      // Subagents the lead agent started: two working now, the rest finished.
      subagents: [
        chat('checkout-sub-1', 'Write picker keyboard tests', 'claude-code', 'storefront', 'running', 0, 0.31),
        chat('checkout-sub-2', 'Check address API for edge cases', 'claude-code', 'storefront', 'running', 1, 0.22),
        chat('checkout-sub-3', 'Find every use of the old form', 'claude-code', 'storefront', 'idle', 18, 0.09),
        chat('checkout-sub-4', 'Review CheckoutForm accessibility', 'claude-code', 'storefront', 'idle', 25, 0.14),
      ],
    },
    chat('device', 'Test sign-in on the emulator', 'codex', 'notes-app', 'idle', 34, 0.46),
    chat('flaky', 'Fix flaky cart test', 'codex', 'storefront', 'idle', 120, 0.84),
    chat('pipeline', 'Clean up deploy pipeline', 'antigravity', 'infra', 'waiting', 286, 0.37),
    chat('docs', 'Write the API changelog', 'claude-code', 'docs-site', 'idle', 1500, 0.21),
  ];
  private msgs: Record<string, Message[]> = JSON.parse(JSON.stringify(SEED_MESSAGES));
  // Activity rows dismissed in this visit (id -> item time) and the batches Undo restores.
  private dismissed = new Map<string, string>();
  private batches = new Map<string, string[]>();
  private claudeLeft = 8;
  /** Files attached in the demo, kept in memory so their thumbnails show in the chat. */
  private uploads = new Map<string, string>();
  // One comment from an earlier review: it was sent, and the agent has since rewritten its line, so it shows as Outdated.
  /** Project trust for this visit: storefront trusts edits; the other projects never chose. */
  private trust: Record<string, string> = { '~/code/storefront': 'edits' };
  private drafts: Record<string, unknown[]> = {
    checkout: [{
      id: 'demo-review-1', file: 'src/checkout/useSavedAddresses.ts', side: 'new', line: 5,
      baseRevision: 'demo', hunkFingerprint: 'demo', quote: 'const CACHE_MS = 45_000;',
      before: ["import type { Address } from './types';", ''], after: ['', 'let cached: { at: number; list: Address[] } | null = null;'],
      body: 'Why 45 seconds? Use the same cache time as the server.', createdAt: ago(50), sentAt: ago(45),
    }],
  };

  async chats(): Promise<Chat[]> {
    return this.list.map((c) => ({ ...c }));
  }

  async limits(): Promise<ProviderLimits[]> {
    const w = (label: string, left: number, runsOut: number | null, reset: number): ProviderLimits['windows'][number] => ({ label, leftPct: left, resetsAt: ahead(reset), runsOutAt: runsOut == null ? null : ahead(runsOut), basis: 'api', stale: false });
    const claude = [w('5-hour', this.claudeLeft, this.claudeLeft < 20 ? 18 : null, 95), w('Weekly', 41, null, 3 * 1440)];
    const codex = [w('5-hour', 64, null, 180), w('Weekly', 77, null, 4 * 1440)];
    const agy = [w('5-hour', 81, null, 200), w('Weekly', 88, null, 5 * 1440)];
    return [
      { provider: 'claude-code', name: 'Claude Code', plan: 'Max', headline: claude[0], windows: claude, note: null },
      { provider: 'codex', name: 'Codex', plan: 'Pro', headline: codex[0], windows: codex, note: null },
      { provider: 'antigravity', name: 'Antigravity', plan: null, headline: agy[0], windows: agy, note: null },
    ];
  }

  async today(): Promise<Today> {
    return { tokens: 18_400_000, costUsd: 23.4, basis: 'estimated' };
  }

  async userName(): Promise<string | null> {
    return null;
  }

  async messages(chatId: string, before?: string, limit?: number): Promise<Message[]> {
    if (before) return [];
    const all = this.msgs[chatId] || [];
    return limit ? all.slice(-limit) : [...all];
  }

  async send(chatId: string, text: string): Promise<void> {
    const list = (this.msgs[chatId] ??= []);
    list.push({ id: `u${list.length}`, role: 'user', text, tool: null, at: new Date().toISOString() });
    const c = this.list.find((x) => x.id === chatId);
    // Answering a waiting chat resolves its Activity item, as on a real desktop.
    const answers = chatId === 'pipeline' && c?.state === 'waiting';
    if (c?.state === 'waiting') { c.state = 'idle'; c.lastAt = new Date().toISOString(); }
    // The device chat plays one agent turn that drives the demo emulator through noyce_device.
    if (c && chatId === 'device' && this.device.play(list, () => this.announce(chatId), () => { c.state = 'idle'; c.lastAt = new Date().toISOString(); this.announce(chatId); })) {
      c.state = 'running';
      c.lastAt = new Date().toISOString();
      this.announce(chatId);
      return;
    }
    this.announce(chatId);
    // The one question an agent asks in the demo gets a real answer; everything else says what this is.
    const said = answers ? 'Done. Production now waits for the staging smoke test and for your approval.' : `On it. (${DEMO_NOTE})`;
    setTimeout(() => {
      list.push({ id: `a${list.length}`, role: 'assistant', text: said, tool: null, at: new Date().toISOString() });
      if (c) c.lastAt = new Date().toISOString();
      this.announce(chatId);
    }, 900);
  }

  onDataChanged(fn: (change: { topics: string[]; chats?: string[] }) => void): () => void {
    this.listeners.add(fn);
    return () => { this.listeners.delete(fn); };
  }

  private announce(chatId: string) {
    for (const fn of this.listeners) fn({ topics: ['messages', 'chats'], chats: [chatId] });
  }

  async interrupt(chatId: string): Promise<void> {
    const c = this.list.find((x) => x.id === chatId);
    if (c) c.state = 'idle';
  }

  async switchModel(chatId: string, agent: Agent, _model?: string, _prepared?: PreparedHandoff): Promise<SwitchResult> {
    const c = this.list.find((x) => x.id === chatId);
    if (!c) return;
    const from = c.agent;
    c.agent = agent;
    c.lastAt = new Date().toISOString();
    const names: Record<string, string> = { 'claude-code': 'Claude Code', codex: 'Codex', antigravity: 'Antigravity' };
    (this.msgs[chatId] ??= []).push({ id: `s${Date.now()}`, role: 'assistant', text: `Picked up from ${names[from] || from} with a handoff: the task, the two changed files and what is left (keyboard navigation in the picker). Writing that test now.`, tool: null, at: new Date().toISOString() });
    if (from === 'claude-code') this.claudeLeft = 8;
  }

  async models(): Promise<Model[]> {
    return [
      { agent: 'claude-code', id: 'opus', name: 'Opus' },
      { agent: 'codex', id: 'gpt-5-codex', name: 'GPT-5 Codex' },
      { agent: 'antigravity', id: 'gemini', name: 'Gemini' },
    ];
  }

  async changes(chatId: string): Promise<Change[]> {
    return chatId === 'checkout' ? CHANGES : [];
  }

  async queue(): Promise<{ id: string; text: string }[]> {
    return [];
  }

  async approvals(): Promise<Approval[]> {
    return [];
  }

  /** Activity built from the demo chats' live state, the way the desktop builds it. */
  private activityItems(): ActivityItem[] {
    const by = (id: string) => this.list.find((c) => c.id === id)!;
    const worktree: Record<string, string> = { checkout: 'feat/checkout-a11y' };
    const item = (id: string, chatId: string, kind: string, at: string, summary: string, extra: Partial<ActivityItem> = {}): ActivityItem => {
      const c = by(chatId);
      return { id, kind, timestamp: at, agent: c.agent, session_id: c.id, session_title: c.title, worktree: worktree[c.id] || c.project, project: c.project, summary, target: 'chat', needs_attention: false, ...extra };
    };
    const items: ActivityItem[] = [
      item('start-checkout', 'checkout', 'started', ago(42), 'Started session in feat/checkout-a11y'),
      item('evt-edits-checkout', 'checkout', 'files_changed', ago(29), '2 edits in feat/checkout-a11y', { files_changed: 2, target: 'diff' }),
      item('start-flaky', 'flaky', 'started', ago(130), 'Started session in storefront'),
      item('evt-error-flaky', 'flaky', 'error_logged', ago(124), 'cart.test.ts: expected 42.00, received 46.20', { repeat: 3 }),
      item('start-pipeline', 'pipeline', 'started', ago(300), 'Started session in infra'),
      item('evt-approval-pipeline', 'pipeline', 'approval_requested', ago(295), 'Run terraform plan in infra/'),
      item('start-docs', 'docs', 'started', ago(1510), 'Started session in docs-site'),
    ];
    for (const c of this.list) {
      if (c.state === 'waiting') {
        const what = `${c.title} is waiting for you`;
        items.push(item(`wait-${c.id}`, c.id, 'input_waiting', c.lastAt, what, { needs_attention: true, attention: { what, why: 'The agent is blocked until you approve or answer.', next_step: 'Open the chat or terminal to respond.' } }));
      } else if (c.state === 'idle') items.push(item(`done-${c.id}`, c.id, 'finished', c.lastAt, `${c.title} finished its turn`));
    }
    return items
      .filter((i) => !(this.dismissed.has(i.id) && Date.parse(i.timestamp) <= Date.parse(this.dismissed.get(i.id)!)))
      .sort((a, b) => Date.parse(b.timestamp) - Date.parse(a.timestamp));
  }

  async activityFeed(query: ActivityFeedQuery = {}): Promise<ActivityFeedPage> {
    const all = this.activityItems();
    const shown = all.filter((i) => (!query.agent || query.agent === 'all' || i.agent === query.agent)
      && (!query.worktree || query.worktree === 'all' || i.worktree === query.worktree || i.project === query.worktree)
      && (!query.needsAttention || i.needs_attention));
    const limit = query.limit || 30;
    const page = query.page || 1;
    const items = shown.slice((page - 1) * limit, page * limit);
    return {
      items, total: shown.length, page, limit, has_more: page * limit < shown.length,
      worktrees: [...new Set(all.map((i) => i.worktree))].sort(), agents: [...new Set(all.map((i) => i.agent))].sort(),
      attention: shown.filter((i) => i.needs_attention).length,
    };
  }

  async dismissActivity(request: ActivityDismissRequest): Promise<{ batch: string; dismissed: number }> {
    const page = await this.activityFeed({ agent: request.agent, worktree: request.worktree, needsAttention: request.needsAttention, limit: 1000 });
    const rows = request.ids?.length ? page.items.filter((i) => request.ids!.includes(i.id)) : page.items;
    const batch = `demo-${Date.now()}`;
    for (const row of rows) this.dismissed.set(row.id, row.timestamp);
    this.batches.set(batch, rows.map((r) => r.id));
    return { batch, dismissed: rows.length };
  }

  async undoActivityDismiss(batch: string): Promise<void> {
    for (const id of this.batches.get(batch) || []) this.dismissed.delete(id);
    this.batches.delete(batch);
  }

  async decide(): Promise<void> {
    /* nothing to decide in the demo */
  }

  async launch(): Promise<string> {
    throw new Error(DEMO_NOTE);
  }

  async chooseFolder(): Promise<string | null> {
    return null;
  }

  /** Projects archived during this visit. */
  private archivedProjects = new Set<string>();

  async projects(): Promise<Project[]> {
    return ['storefront', 'infra', 'docs-site'].map((name) => ({ id: name, name, folder: `~/code/${name}`, archived: this.archivedProjects.has(name) }));
  }

  async archiveProject(id: string, archived: boolean): Promise<void> {
    if (archived) this.archivedProjects.add(id);
    else this.archivedProjects.delete(id);
  }

  async deleteChat(id: string, options?: DeleteChatOptions): Promise<void> {
    await this.command({
      type: 'chat_presentation',
      session_id: id,
      action: 'delete',
      ...(options?.deleteEverywhere ? { delete_everywhere: true } : {}),
    }, 'chat_presentation_ack');
  }

  async suggestion(current: Agent): Promise<Agent | null> {
    return current === 'claude-code' ? 'codex' : null;
  }

  async insights(range: Range): Promise<Insights> {
    const scale = { today: 0.04, '7d': 0.25, '30d': 1, all: 3.4 }[range];
    const days = Array.from({ length: 53 * 7 }, (_, i) => {
      const seed = Math.sin(i * 12.9898) * 43758.5453;
      const r = seed - Math.floor(seed);
      const level = i > 300 ? Math.min(4, Math.floor(r * 5)) : r > 0.55 ? Math.floor(r * 4) : 0;
      return { date: new Date(NOW - (53 * 7 - i) * 86400000).toISOString().slice(0, 10), tokens: level * 900_000, level };
    });
    return {
      tokens: Math.round(412_000_000 * scale),
      costUsd: 318.6 * scale,
      basis: 'estimated',
      cacheSavedUsd: 1204.2 * scale,
      days,
      activeDays: days.filter((d) => d.level > 0).length,
      streak: 23,
      agents: [
        { name: 'Claude Code', costUsd: 201.3 * scale, basis: 'estimated', planUsd: 100, multiplier: range === 'all' ? 6.8 : 2.0 },
        { name: 'Codex', costUsd: 92.7 * scale, basis: 'estimated', planUsd: 200, multiplier: range === 'all' ? 1.6 : 0.5 },
        { name: 'Antigravity', costUsd: 24.6 * scale, basis: 'estimated', planUsd: 0, multiplier: null },
      ],
      projects: [
        { name: 'storefront', chats: 38, tokens: Math.round(260_000_000 * scale), costUsd: 198.2 * scale, basis: 'estimated' },
        { name: 'infra', chats: 14, tokens: Math.round(98_000_000 * scale), costUsd: 77.4 * scale, basis: 'estimated' },
        { name: 'docs-site', chats: 9, tokens: Math.round(54_000_000 * scale), costUsd: 43 * scale, basis: 'estimated' },
      ],
    };
  }

  async command(request: Record<string, unknown>, reply: string): Promise<Reply> {
    const id = String(request.session_id || '');
    const r = (body: Record<string, unknown>): Reply => ({ type: reply, session_id: id, ...body });
    switch (request.type) {
      case 'setup': return r({ blocker: null, agent: 'Claude Code', folder: '~/code/storefront', limit_message: null });
      case 'session_changes': return r({ diff: id === 'checkout' ? demoDiff(typeof request.path === 'string' ? request.path : undefined, typeof request.context === 'number' ? request.context : undefined) : '', branch: null,
        // The checkout chat's branch tracks origin, so the Git pane can show its pull request.
        ...(id === 'checkout' ? { has_origin: true, git_branch: { name: 'feat/checkout-a11y', upstream: 'origin/feat/checkout-a11y', ahead: 1, behind: 0 } } : {}) });
      case 'review_drafts': {
        // Review comments live for this visit, with the desktop's check that nobody else changed them meanwhile.
        if (Array.isArray(request.comments)) {
          if (JSON.stringify(request.expected ?? []) !== JSON.stringify(this.drafts[id] ?? [])) throw new Error('Review drafts changed in another view. Reopen the diff to load the latest drafts.');
          this.drafts[id] = JSON.parse(JSON.stringify(request.comments));
        }
        return r({ comments: this.drafts[id] ?? [] });
      }
      case 'project_trust':
      case 'set_project_trust': {
        const chat = this.list.find((c) => c.id === id);
        const folder = String(request.folder || (chat ? `~/code/${chat.project}` : ''));
        const project = folder.replace(/\/(src|packages)(\/.*)?$/, '');
        const before = this.trust[project];
        if (request.type === 'set_project_trust') this.trust[project] = String(request.level);
        // The checkout chat keeps the mode it started with until it restarts.
        const running = request.type === 'set_project_trust' && project === '~/code/storefront' && this.trust[project] !== 'edits' && before !== undefined
          ? [{ host: 'checkout', chat: 'checkout', agent: 'claude-code', launched: 'edits' }] : [];
        return { type: reply, folder, project_folder: project, level: this.trust[project] ?? null, trust: this.trust[project] ?? 'ask', projects: Object.entries(this.trust).map(([f, level]) => ({ folder: f, level })), running };
      }
      case 'chat_presentation': {
        // Rename, archive and delete last for this visit, like the desktop's own lists.
        const target = this.list.find((c) => c.id === id);
        if (request.action === 'delete') { this.list = this.list.filter((c) => c.id !== id); delete this.msgs[id]; return r({}); }
        if (!target) throw new Error('This chat was not found. It may have been deleted in another window; the list is up to date now.');
        if (request.action === 'rename') target.title = String(request.title || target.title).trim() || target.title;
        else if (request.action === 'archive' || request.action === 'restore') target.archived = request.action === 'archive';
        else if (request.action === 'pin' || request.action === 'unpin') target.pinned = request.action === 'pin';
        else if (request.action === 'snooze' || request.action === 'unsnooze') target.snoozedUntil = request.action === 'snooze' ? String(request.until) : undefined;
        return r({});
      }
      case 'restart_agent': return r({});
      case 'schedules': return r({ messages: [], reset_armed: false });
      // The checkout chat's merge prediction is clean; its Workers pane has a running plan and one finished worker.
      case 'conflicts': return r({ report: { items: [{ session_id: 'checkout', branch: 'feat/checkout-a11y', base_branch: 'main', uncommitted: 'included', status: 'clean', conflict_files: 0, collisions: [] }] } });
      case 'workers_list': return r({ workers: request.lead_id === 'checkout' ? demoWorkers() : [], agents: DEMO_WORKER_AGENTS, auto_merge: false });
      case 'workers_of': return r({ worker_of: null });
      case 'turns_list': return r({ turns: [] });
      case 'orchestration_list': return r({ plans: [demoPlan()] });
      case 'artifacts': return r({ artifacts: [] });
      case 'chat_mcp_servers': return r({ record: { agent: 'claude-code', launched_at: new Date(Date.now() - 600_000).toISOString(), noyce_tools: true, attached: [{ name: 'github', attached_as: 'github', transport: 'stdio' }, { name: 'docs', attached_as: 'docs', transport: 'http' }], skipped: [{ name: 'sentry', reason: 'Its saved value for SENTRY_TOKEN could not be read. Open Settings > MCP servers, enter the value again and save.' }] } });
      case 'repo_files': return r({ path: '', entries: [{ name: 'src', path: 'src', kind: 'dir' }, { name: 'package.json', path: 'package.json', kind: 'file' }, { name: 'README.md', path: 'README.md', kind: 'file' }], truncated: false });
      case 'browser_library': return r({ entries: [] });
      case 'upload_attachment': {
        const path = `~/.noyce/attachments/${id}/${String(request.filename || 'file')}`;
        this.uploads.set(path, `data:${String(request.mime_type || 'application/octet-stream')};base64,${String(request.data_base64 || '')}`);
        return r({ workspace_path: path });
      }
      case 'repo_file': if (this.uploads.has(String(request.path))) return r({ path: request.path, name: String(request.path).split('/').pop(), kind: 'image', language: '', data_url: this.uploads.get(String(request.path)), attachment: true, truncated: false });
        return r({ path: request.path, name: String(request.path), kind: 'text', language: 'markdown', content: '# storefront\n\nA demo project for the Noyce website.\n', truncated: false });
      case 'quick_actions': return r({ actions: [{ id: 'tests', label: 'Run tests', prompt: 'Run the relevant tests and summarize any failures.' }, { id: 'review', label: 'Review this change', prompt: 'Review the last change for bugs and explain any you find.' }] });
      case 'agent_commands': return r({ items: [...(request.agent === 'claude-code' ? [{ kind: 'skill', name: 'release-notes', insert: '/release-notes ', description: 'Draft release notes from the merged changes.', source: 'project' }, { kind: 'command', name: 'review', insert: '/review ', description: 'Review the current diff for bugs.', source: 'user' }] : []), ...this.plugins.contributions().commands.map((c) => ({ kind: 'command', name: c.name, insert: c.prompt, description: c.description, source: `plugin:${c.plugin}` }))], truncated: false });
      case 'wsl_distros': return r({ distros: [] });
      case 'pull_requests': return r({ ...demoPullRequests() });
      case 'media': return r({ status: { supported: true, players: [], now: null } });
      case 'spotify': return r(this.spotify.command(request));
      case 'notification_settings': return r({ settings: { approval_waiting: true, turn_finished: true, turn_finished_min_minutes: 2, limit_low: true, limit_reset: true, session_stopped: true, needs_attention: true, budget_alert: true, background_finished: true, background_failed: true, limit_running_out: true, preview: true, managed_only: false } });
      case 'terminal_screen': return r({ terminal_data: Array.from(new TextEncoder().encode(request.after ? '' : '\x1b[1mclaude\x1b[0m  ~/code/storefront\r\n\r\n> Writing the keyboard navigation test...\r\n')), cursor: 1, reset: !request.after });
      case 'git_branches': return r({ branches: ['main', 'feat/checkout-a11y'], dirty: id === 'checkout', details: [{ name: 'main', upstream: 'origin/main', ahead: 0, behind: 0, current: id !== 'checkout' }, { name: 'feat/checkout-a11y', upstream: 'origin/feat/checkout-a11y', ahead: 1, behind: 0, current: id === 'checkout' }] });
      case 'git_stashes': return r({ stashes: [{ reference: 'stash@{0}', sha: 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678', message: 'wip checkout form', branch: 'main', created_at: new Date(Date.now() - 3_600_000).toISOString(), noyce: false }] });
      case 'agent_graph': return r(demoAgentGraph(request));
      case 'agent_graph_session': return r(demoAgentGraphSession(request));
      case 'export_chat': return r(demoExport(this.list.find((c) => c.id === id), this.msgs[id] || [], request.brief === true));
      case 'git_log': return r({ commits: [{ sha: 'a1b2c3d', full_sha: 'a1b2c3d4e5f6', subject: 'Add keyboard navigation to checkout', author: 'Demo', committed_at: new Date(Date.now() - 3600_000).toISOString() }] });
      case 'git_repo_state': return r({ state: { operation: null, conflicted: [], repo: '~/code/storefront', branch: 'feat/checkout-a11y', incoming: null } });
      case 'git_file_diff': return r({ diff: demoFileDiffs(String(request.path || '')) });
      case 'git_pr_status': return r({ pr: { forge: 'github', branch: 'feat/checkout-a11y', remote: 'origin', dirty: id === 'checkout', approvals: null, gh_error: null,
        existing_pr: { number: 128, url: 'https://github.com/acme/storefront/pull/128', state: 'OPEN', title: 'Offer saved addresses at checkout', base_branch: 'main', is_draft: false },
        checks: demoPrView().checks.map((c) => ({ name: c.name, status: 'COMPLETED', conclusion: c.conclusion, details_url: c.details_url })),
        reviews: demoPrView().reviews.filter((v) => v.body).map((v) => ({ author: v.author, state: v.state, body: v.body })) } });
      case 'pr_review_view': return r({ pr: demoPrView() });
      case 'pr_review_diff': return r({ number: 128, diff: demoDiff(), truncated: false });
      case 'pr_review_check_log': return r({ log: 'FAIL src/checkout/checkout.test.tsx\n  checkout > picks a saved address with the keyboard\n    Expected: "12 Mall Road"\n    Received: null\n\nTests: 1 failed, 23 passed\n##[error]Process completed with exit code 1.' });
      case 'git_write_commit_message': return r({ message: 'Add keyboard navigation to the checkout form\n\nArrow keys move between saved addresses and Enter picks one.', written: { source: 'template', agent: null, note: `Template: ${DEMO_NOTE}` }, staged: false });
      case 'jake': return r({ ...this.jake.command(request, DEMO_NOTE) });
      default: {
        const device = this.device.command(request);
        if (device) return r(device);
        const plugin = this.plugins.command(request, DEMO_NOTE);
        if (plugin) return r(plugin);
        const automation = this.automations.command(request);
        if (automation) return r(automation);
        throw new Error(DEMO_NOTE);
      }
    }
  }
}
