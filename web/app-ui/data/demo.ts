// DemoSource: a fixed, made-up workspace for the live demo on the website. It runs the real
// app with no desktop, no account and no network. The story: Claude Code is close to its
// limit on a checkout task, and one press moves the conversation to Codex.
import type { Agent, Approval, Change, Chat, Insights, Message, Model, Project, ProviderLimits, Range, Reply, Source, Today } from './source';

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

const CHANGES: Change[] = [
  { file: 'src/checkout/CheckoutForm.tsx', added: 13, removed: 1, patch: PATCH },
  { file: 'src/checkout/checkout.test.tsx', added: 4, removed: 2, patch: TEST_PATCH },
];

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
  ],
};

const DEMO_NOTE = 'This is a demo. Download Gnomcode to do this with your own agents.';

export class DemoSource implements Source {
  readonly kind = 'local' as const;
  readonly desktop = null;
  private list: Chat[] = [
    chat('checkout', 'Build the checkout flow', 'claude-code', 'storefront', 'running', 1, 4.12),
    chat('flaky', 'Fix flaky cart test', 'codex', 'storefront', 'idle', 120, 0.84),
    chat('pipeline', 'Clean up deploy pipeline', 'antigravity', 'infra', 'idle', 290, 0.37),
    chat('docs', 'Write the API changelog', 'claude-code', 'docs-site', 'idle', 1500, 0.21),
  ];
  private msgs: Record<string, Message[]> = JSON.parse(JSON.stringify(SEED_MESSAGES));
  private claudeLeft = 8;

  async chats(): Promise<Chat[]> {
    return this.list.map((c) => ({ ...c }));
  }

  async limits(): Promise<ProviderLimits[]> {
    const w = (label: string, left: number, runsOut: number | null, reset: number): ProviderLimits['windows'][number] => ({ label, leftPct: left, resetsAt: ahead(reset), runsOutAt: runsOut == null ? null : ahead(runsOut), basis: 'api', stale: false });
    const claude = [w('5-hour', this.claudeLeft, this.claudeLeft < 20 ? 18 : null, 95), w('Weekly', 41, null, 3 * 1440)];
    const codex = [w('5-hour', 64, null, 180), w('Weekly', 77, null, 4 * 1440)];
    const agy = [w('Daily', 81, null, 600)];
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

  async messages(chatId: string, before?: string): Promise<Message[]> {
    if (before) return [];
    return [...(this.msgs[chatId] || [])];
  }

  async send(chatId: string, text: string): Promise<void> {
    const list = (this.msgs[chatId] ??= []);
    list.push({ id: `u${list.length}`, role: 'user', text, tool: null, at: new Date().toISOString() });
    const c = this.list.find((x) => x.id === chatId);
    setTimeout(() => {
      list.push({ id: `a${list.length}`, role: 'assistant', text: `On it. (${DEMO_NOTE})`, tool: null, at: new Date().toISOString() });
      if (c) c.lastAt = new Date().toISOString();
    }, 900);
  }

  async interrupt(chatId: string): Promise<void> {
    const c = this.list.find((x) => x.id === chatId);
    if (c) c.state = 'idle';
  }

  async switchModel(chatId: string, agent: Agent): Promise<void> {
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

  async decide(): Promise<void> {
    /* nothing to decide in the demo */
  }

  async launch(): Promise<string> {
    throw new Error(DEMO_NOTE);
  }

  async chooseFolder(): Promise<string | null> {
    return null;
  }

  async projects(): Promise<Project[]> {
    return ['storefront', 'infra', 'docs-site'].map((name) => ({ id: name, name, folder: `~/code/${name}`, archived: false }));
  }

  async archiveProject(): Promise<void> {
    throw new Error(DEMO_NOTE);
  }

  async deleteChat(): Promise<void> {
    throw new Error(DEMO_NOTE);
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
        { name: 'storefront', chats: 38, tokens: Math.round(260_000_000 * scale), costUsd: 198.2 * scale },
        { name: 'infra', chats: 14, tokens: Math.round(98_000_000 * scale), costUsd: 77.4 * scale },
        { name: 'docs-site', chats: 9, tokens: Math.round(54_000_000 * scale), costUsd: 43 * scale },
      ],
    };
  }

  async command(request: Record<string, unknown>, reply: string): Promise<Reply> {
    const id = String(request.session_id || '');
    const r = (body: Record<string, unknown>): Reply => ({ type: reply, session_id: id, ...body });
    switch (request.type) {
      case 'setup': return r({ blocker: null, agent: 'Claude Code', folder: '~/code/storefront', limit_message: null });
      case 'session_changes': return r({ diff: id === 'checkout' ? CHANGES.map((c) => `diff --git a/${c.file} b/${c.file}\n${c.patch}`).join('') : '', branch: null });
      case 'schedules': return r({ messages: [], reset_armed: false });
      case 'artifacts': return r({ artifacts: [] });
      case 'repo_files': return r({ path: '', entries: [{ name: 'src', path: 'src', kind: 'dir' }, { name: 'package.json', path: 'package.json', kind: 'file' }, { name: 'README.md', path: 'README.md', kind: 'file' }], truncated: false });
      case 'repo_file': return r({ path: request.path, name: String(request.path), kind: 'text', language: 'markdown', content: '# storefront\n\nA demo project for the Gnomcode website.\n', truncated: false });
      case 'quick_actions': return r({ actions: [{ id: 'tests', label: 'Run tests', prompt: 'Run the relevant tests and summarize any failures.' }, { id: 'review', label: 'Review this change', prompt: 'Review the last change for bugs and explain any you find.' }] });
      case 'wsl_distros': return r({ distros: [] });
      case 'notification_settings': return r({ settings: { approval_waiting: true, turn_finished: true, turn_finished_min_minutes: 2, limit_low: true, limit_reset: true, session_stopped: true, needs_attention: true, budget_alert: true, managed_only: false } });
      case 'terminal_screen': return r({ terminal_data: Array.from(new TextEncoder().encode(request.after ? '' : '\x1b[1mclaude\x1b[0m  ~/code/storefront\r\n\r\n> Writing the keyboard navigation test...\r\n')), cursor: 1, reset: !request.after });
      case 'git_branches': return r({ branches: ['main', 'feat/checkout-a11y'], dirty: id === 'checkout', details: [{ name: 'main', upstream: 'origin/main', ahead: 0, behind: 0, current: id !== 'checkout' }, { name: 'feat/checkout-a11y', upstream: 'origin/feat/checkout-a11y', ahead: 1, behind: 0, current: id === 'checkout' }] });
      case 'git_stashes': return r({ stashes: [{ reference: 'stash@{0}', sha: 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678', message: 'wip checkout form', branch: 'main', created_at: new Date(Date.now() - 3_600_000).toISOString(), gnomcode: false }] });
      case 'git_log': return r({ commits: [{ sha: 'a1b2c3d', full_sha: 'a1b2c3d4e5f6', subject: 'Add keyboard navigation to checkout', author: 'Demo', committed_at: new Date(Date.now() - 3600_000).toISOString() }] });
      default: throw new Error(DEMO_NOTE);
    }
  }
}
