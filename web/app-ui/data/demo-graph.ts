// Demo agent graphs for the website demo, in the shape the daemon's `agent_graph` command answers.
// The story matches the rest of the demo: the checkout chat ran on Claude Code, which started two
// subagents, hit its limit and handed off to Codex; Codex is now waiting for a permission, one
// earlier test run failed, and a Codex worker fixed the flaky cart test.

type Node = Record<string, unknown> & { id: string; kind: string; parent?: string };
type Edge = { from: string; to: string; kind: string; at?: string; reason?: string };

const at = (min: number) => new Date(Date.now() - min * 60000).toISOString();

const CLAUDE_TURNS: [string, string, [string, string][]][] = [
  ['Build the checkout flow with saved addresses.', 'I mapped the checkout pages and the address API.', [['Read', 'src/checkout/CheckoutForm.tsx'], ['Grep', 'useAddress in src/']]],
  ['Use the design from the Figma frame I shared.', 'Matched the spacing and the address card from the frame.', [['mcp__figma__get_design_context', 'frame Checkout / Saved addresses']]],
  ['Keep the old form working for new addresses.', 'The old form stays as the fallback for a new address.', [['Edit', 'src/checkout/CheckoutForm.tsx'], ['Bash', 'npm run typecheck']]],
  ['Add a hook that caches saved addresses.', 'Added useSavedAddresses with a short cache.', [['Write', 'src/checkout/useSavedAddresses.ts'], ['Bash', 'npm test -- useSavedAddresses']]],
  ['Show the picker before the form when there are saved addresses.', 'The picker shows first and Enter picks the focused address.', [['Edit', 'src/checkout/AddressPicker.tsx'], ['Skill', 'frontend-design'], ['Bash', 'npm test -- checkout']]],
  ['Make the picker work with the keyboard.', 'Arrow keys move between addresses; I started two subagents for tests and an API check.', [['Task', 'Write picker keyboard tests'], ['Task', 'Check address API for edge cases'], ['Edit', 'src/checkout/AddressPicker.tsx']]],
];
const EARLIER = 6;
const CODEX_TURNS: [string, string, [string, string, string?][]][] = [
  ['Keep going from where Claude stopped.', 'Read the handoff and the open diff. The picker tests from the subagent fail on one case.', [['shell', 'git diff --stat'], ['shell', 'npm test -- checkout', 'error']]],
  ['Fix the failing picker test, then run the end to end checks.', 'Fixed the focus bug. The end to end run needs your OK because it opens a browser.', [['apply_patch', 'src/checkout/AddressPicker.tsx'], ['shell', 'npm test -- checkout'], ['shell', 'npm run e2e -- --project=checkout', 'working']]],
];

function chatGraph(expand: Record<string, number>): { nodes: Node[]; edges: Edge[] } {
  const nodes: Node[] = [];
  const edges: Edge[] = [];
  const add = (node: Node, edgeKind = 'flow') => {
    nodes.push(node);
    if (node.parent) edges.push({ from: node.parent, to: node.id, kind: edgeKind });
  };
  add({ id: 'task:prompt:checkout', kind: 'task', rank: 0, title: 'Your request', subtitle: 'Build the checkout flow with saved addresses.', status: 'needs_you',
    input: 'Build the checkout flow with saved addresses. Offer saved addresses first and keep the old form for new ones.', started_at: at(240), chat_id: 'checkout' });
  add({ id: 'chat:checkout', kind: 'chat', rank: 1, parent: 'task:prompt:checkout', title: 'Build the checkout flow', subtitle: 'storefront', status: 'needs_you',
    chat_id: 'checkout', started_at: at(240), updated_at: at(1),
    links: [{ kind: 'open_chat', label: 'Open chat', target: 'checkout' }, { kind: 'open_diff', label: 'Open changes', target: 'checkout' }] });
  add({ id: 'session:claude-code:demo', kind: 'session', rank: 2, parent: 'chat:checkout', title: 'Claude Code · claude-opus-4-5', subtitle: `${CLAUDE_TURNS.length + EARLIER} turns`,
    status: 'done', agent: 'claude-code', model: 'claude-opus-4-5', chat_id: 'checkout', started_at: at(240), updated_at: at(44),
    input: 'Build the checkout flow with saved addresses. Offer saved addresses first and keep the old form for new ones.',
    output: 'Arrow keys move between addresses; I started two subagents for tests and an API check.', links: [{ kind: 'open_chat', label: 'Open chat', target: 'checkout' }] });
  const claudeShown = Math.min(CLAUDE_TURNS.length + EARLIER, expand['session:claude-code:demo'] ?? CLAUDE_TURNS.length);
  const claudeHidden = CLAUDE_TURNS.length + EARLIER - claudeShown;
  if (claudeHidden > 0) add({ id: 'more:session:claude-code:demo', kind: 'more', rank: 3, parent: 'session:claude-code:demo', title: `${claudeHidden} earlier turns`, subtitle: '', status: 'done',
    expand: { key: 'session:claude-code:demo', hidden: claudeHidden, shown: claudeShown } });
  const earlier: typeof CLAUDE_TURNS = Array.from({ length: EARLIER }, (_, i) => [`Early setup step ${i + 1}: read the cart and checkout code.`, 'Read the files and summarized them.', [['Read', `src/cart/part-${i + 1}.ts`]]]);
  const all = [...earlier, ...CLAUDE_TURNS];
  all.forEach(([prompt, reply, tools], index) => {
    if (index < all.length - claudeShown) return;
    const id = `turn:claude-${index + 1}`;
    const minutes = 200 - index * 8;
    add({ id, kind: 'turn', rank: 3, parent: 'session:claude-code:demo', title: `Turn ${index + 1}`, subtitle: prompt, status: 'done', input: prompt, output: reply,
      started_at: at(minutes), updated_at: at(minutes - 5), chat_id: 'checkout' });
    tools.forEach(([tool, input], step) => {
      if (tool === 'Task') return;
      const kind = tool === 'Skill' ? 'skill' : tool.startsWith('mcp__') ? 'mcp' : 'tool';
      add({ id: `step:${id}:${step}`, kind, rank: 4, parent: id, title: kind === 'mcp' ? 'figma: get_design_context' : kind === 'skill' ? `Skill: ${input}` : tool,
        subtitle: kind === 'skill' ? 'Skill' : input, status: 'done', input, started_at: at(minutes - 1), chat_id: 'checkout',
        note: "The agent's log keeps what each step was asked to do, not its result.",
        links: ['Edit', 'Write'].includes(tool) ? [{ kind: 'open_diff', label: 'Open diff', target: 'checkout' }] : [] });
    });
  });
  const subTurn = `turn:claude-${all.length}`;
  add({ id: 'subagent:checkout-sub-1', kind: 'subagent', rank: 4, parent: subTurn, title: 'Write picker keyboard tests', subtitle: 'Claude Code · claude-sonnet-4-5', status: 'working',
    agent: 'claude-code', model: 'claude-sonnet-4-5', chat_id: 'checkout-sub-1', started_at: at(50), updated_at: at(0),
    input: 'Write tests for AddressPicker: arrow keys move focus, Enter picks, Escape returns to the form.', output: 'Added 5 tests. Running them now.',
    links: [{ kind: 'open_chat', label: 'Open subagent', target: 'checkout-sub-1' }] }, 'spawned');
  add({ id: 'step:sub1:1', kind: 'tool', rank: 5, parent: 'subagent:checkout-sub-1', title: 'Write', subtitle: 'src/checkout/AddressPicker.test.tsx', status: 'done', input: 'src/checkout/AddressPicker.test.tsx', chat_id: 'checkout-sub-1' });
  add({ id: 'step:sub1:2', kind: 'tool', rank: 5, parent: 'subagent:checkout-sub-1', title: 'Bash', subtitle: 'npm test -- AddressPicker', status: 'working', input: 'npm test -- AddressPicker', chat_id: 'checkout-sub-1' });
  add({ id: 'subagent:checkout-sub-2', kind: 'subagent', rank: 4, parent: subTurn, title: 'Check address API for edge cases', subtitle: 'Claude Code · claude-sonnet-4-5', status: 'done',
    agent: 'claude-code', model: 'claude-sonnet-4-5', chat_id: 'checkout-sub-2', started_at: at(49), updated_at: at(40),
    input: 'Read the address API and list inputs that could break the picker (empty lines, very long names, missing postcode).',
    output: 'Found 3 edge cases: empty second line, names over 80 characters, and addresses without a postcode.',
    links: [{ kind: 'open_chat', label: 'Open subagent', target: 'checkout-sub-2' }] }, 'spawned');
  add({ id: 'step:sub2:1', kind: 'tool', rank: 5, parent: 'subagent:checkout-sub-2', title: 'Read', subtitle: 'src/api/addresses.ts', status: 'done', input: 'src/api/addresses.ts', chat_id: 'checkout-sub-2' });

  add({ id: 'session:codex:demo', kind: 'session', rank: 2, parent: 'chat:checkout', title: 'Codex · gpt-5-codex', subtitle: `${CODEX_TURNS.length} turns`, status: 'needs_you',
    agent: 'codex', model: 'gpt-5-codex', chat_id: 'checkout', started_at: at(43), updated_at: at(1),
    output: CODEX_TURNS[CODEX_TURNS.length - 1][1], links: [{ kind: 'open_chat', label: 'Open chat', target: 'checkout' }] }, 'handoff');
  edges[edges.length - 1] = { from: 'session:claude-code:demo', to: 'session:codex:demo', kind: 'handoff', at: at(43), reason: 'limit reached' };
  CODEX_TURNS.forEach(([prompt, reply, tools], index) => {
    const id = `turn:codex-${index + 1}`;
    const last = index === CODEX_TURNS.length - 1;
    const failed = tools.some(([, , state]) => state === 'error');
    add({ id, kind: 'turn', rank: 3, parent: 'session:codex:demo', title: `Turn ${index + 1}`, subtitle: prompt, status: last ? 'needs_you' : failed ? 'error' : 'done',
      input: prompt, output: failed ? 'npm test failed: AddressPicker > Enter picks the focused address (expected "12 Mall Road", got null)' : reply,
      started_at: at(40 - index * 20), updated_at: at(last ? 1 : 25), chat_id: 'checkout' });
    tools.forEach(([tool, input, state], step) => {
      add({ id: `step:${id}:${step}`, kind: 'tool', rank: 4, parent: id, title: tool, subtitle: input, status: state === 'error' ? 'error' : state === 'working' ? 'working' : 'done',
        input, started_at: at(38 - index * 20 - step), chat_id: 'checkout',
        output: state === 'error' ? 'npm test failed: 1 failing, 23 passing' : undefined,
        note: state === 'error' ? undefined : "The agent's log keeps what each step was asked to do, not its result.",
        links: tool === 'apply_patch' ? [{ kind: 'open_diff', label: 'Open diff', target: 'checkout' }] : [] });
    });
    if (last) {
      add({ id: 'permission:demo-1', kind: 'permission', rank: 4, parent: id, title: 'Permission: shell', subtitle: 'npm run e2e -- --project=checkout', status: 'needs_you',
        approval_id: 'demo-approval-e2e', input: 'npm run e2e -- --project=checkout\n\nOpens a browser and runs the checkout end to end tests.', started_at: at(1), updated_at: new Date(Date.now() + 9 * 60000).toISOString(),
        chat_id: 'checkout', links: [{ kind: 'approve', label: 'Approve or deny', target: 'demo-approval-e2e' }, { kind: 'open_chat', label: 'Open chat', target: 'checkout' }] }, 'waiting');
    }
  });
  add({ id: 'worker:wkr-demo-1', kind: 'worker', rank: 2, parent: 'chat:checkout', title: 'Worker · Codex', subtitle: 'Fix the flaky cart total test.', status: 'done',
    agent: 'codex', chat_id: 'flaky', started_at: at(130), updated_at: at(120), input: 'Fix the flaky cart total test.',
    output: 'The test read the total before the discount request settled. It now waits for it; 200 runs in a row pass.',
    links: [{ kind: 'open_chat', label: 'Open worker chat', target: 'flaky' }, { kind: 'open_graph', label: 'Open its graph', target: 'flaky' }] }, 'spawned');
  return { nodes, edges };
}

function allGraph(expand: Record<string, number>): { nodes: Node[]; edges: Edge[] } {
  const chat = chatGraph(expand);
  const nodes = chat.nodes.filter((n) => !(n.kind === 'turn' && /claude-(\d+)/.test(n.id) && Number(/claude-(\d+)/.exec(n.id)![1]) < 10));
  const keep = new Set(nodes.map((n) => n.id));
  const kept = nodes.filter((n) => !n.parent || keep.has(n.parent));
  const ids = new Set(kept.map((n) => n.id));
  const edges = chat.edges.filter((e) => ids.has(e.from) && ids.has(e.to));
  const plan: Node[] = [
    { id: 'task:plan:plan-demo', kind: 'task', rank: 0, title: 'Plan: Saved addresses polish', subtitle: '1 of 3 steps done', status: 'working' },
    { id: 'plan-step:w2', kind: 'worker', rank: 1, parent: 'task:plan:plan-demo', title: 'Worker 2', subtitle: 'Swap the old form for the picker in every place found', status: 'working', agent: 'claude-code', chat_id: 'checkout-sub-4',
      input: 'Swap the old form for the picker in every place found', links: [{ kind: 'open_chat', label: 'Open worker chat', target: 'checkout-sub-4' }] },
    { id: 'plan-step:w3', kind: 'worker', rank: 1, parent: 'task:plan:plan-demo', title: 'Worker 3', subtitle: 'Waiting to start · Update the checkout docs', status: 'done', agent: 'claude-code',
      input: 'Update the checkout docs' },
    { id: 'task:prompt:pipeline', kind: 'task', rank: 0, title: 'Your request', subtitle: 'Clean up the deploy pipeline', status: 'error', input: 'Clean up the deploy pipeline and drop the unused staging job.' },
    { id: 'chat:pipeline', kind: 'chat', rank: 1, parent: 'task:prompt:pipeline', title: 'Clean up deploy pipeline', subtitle: 'infra', status: 'error', chat_id: 'pipeline',
      links: [{ kind: 'open_chat', label: 'Open chat', target: 'pipeline' }] },
    { id: 'session:antigravity:demo', kind: 'session', rank: 2, parent: 'chat:pipeline', title: 'Antigravity · gemini-3-pro', subtitle: '3 turns', status: 'error', agent: 'antigravity', chat_id: 'pipeline',
      output: 'Usage limit reached: Gemini 3 Pro quota exhausted. It resets at 18:00.' },
    { id: 'turn:agy-3', kind: 'turn', rank: 3, parent: 'session:antigravity:demo', title: 'Turn 3', subtitle: 'Drop the unused staging job', status: 'error', chat_id: 'pipeline',
      input: 'Drop the unused staging job', output: 'Usage limit reached: Gemini 3 Pro quota exhausted. It resets at 18:00.' },
    { id: 'step:agy-3:1', kind: 'tool', rank: 4, parent: 'turn:agy-3', title: 'run_command', subtitle: 'git rm .github/workflows/staging.yml', status: 'done', input: 'git rm .github/workflows/staging.yml', chat_id: 'pipeline' },
  ];
  const planEdges: Edge[] = plan.filter((n) => n.parent).map((n) => ({ from: n.parent!, to: n.id, kind: n.kind === 'worker' ? 'spawned' : 'flow' }));
  return { nodes: [...kept, ...plan], edges: [...edges, ...planEdges] };
}

/** The demo's answer to `agent_graph`. */
export function demoAgentGraph(request: Record<string, unknown>): Record<string, unknown> {
  const expand = (request.expand && typeof request.expand === 'object' ? request.expand : {}) as Record<string, number>;
  const all = request.scope === 'all-active';
  const id = String(request.session_id || '');
  const compact = typeof window !== 'undefined' && (window as unknown as Record<string, unknown>).__readmeCompactGraph === true;
  const { nodes, edges } = all ? allGraph(expand) : id === 'checkout' ? chatGraph(expand) : {
    nodes: [
      { id: `chat:${id}`, kind: 'chat', rank: 1, title: 'This chat', subtitle: '', status: 'done', chat_id: id, links: [{ kind: 'open_chat', label: 'Open chat', target: id }] },
      { id: `session:${id}`, kind: 'session', rank: 2, parent: `chat:${id}`, title: 'Codex · gpt-5-codex', subtitle: '1 turn', status: 'done', agent: 'codex', chat_id: id },
      { id: `turn:${id}:1`, kind: 'turn', rank: 3, parent: `session:${id}`, title: 'Turn 1', subtitle: 'Fix the flaky cart total test.', status: 'done', input: 'Fix the flaky cart total test.', output: 'Report written.' },
    ],
    edges: [{ from: `chat:${id}`, to: `session:${id}`, kind: 'flow' }, { from: `session:${id}`, to: `turn:${id}:1`, kind: 'flow' }],
  };
  // README clip only: a small tree (three Claude Code turns, no subagents) so it fits the frame at a readable zoom.
  if (compact && !all && id === 'checkout') {
    const gone = new Set<string>();
    for (const n of nodes) {
      const turn = /^turn:claude-(\d+)$/.exec(n.id);
      if (n.kind === 'more' || n.kind === 'subagent' || (turn && Number(turn[1]) < 10) || (n.parent && gone.has(n.parent))) gone.add(n.id);
      if (/^step:turn:(claude-10:1|claude-11:[02]|claude-12:[01]|codex-1:0|codex-2:[01])$/.test(n.id)) gone.add(n.id);
    }
    const session = nodes.find((n) => n.id === 'session:claude-code:demo');
    if (session) session.subtitle = '3 turns';
    gone.add('task:prompt:checkout');
    const chat = nodes.find((n) => n.id === 'chat:checkout');
    if (chat) delete chat.parent;
    for (let i = nodes.length - 1; i >= 0; i--) if (gone.has(nodes[i].id)) nodes.splice(i, 1);
    for (let i = edges.length - 1; i >= 0; i--) if (gone.has(edges[i].from) || gone.has(edges[i].to)) edges.splice(i, 1);
  }
  const counts: Record<string, number> = {};
  for (const n of nodes) counts[n.kind] = (counts[n.kind] ?? 0) + 1;
  return { scope: all ? 'all' : 'chat', revision: `demo-${JSON.stringify(expand)}`, generated_at: new Date().toISOString(), nodes, edges, counts, truncated: false, more_chats: 0, expand_step: 40 };
}
