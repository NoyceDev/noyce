// Demo agent graphs for the website demo, in the shape the daemon's `agent_graph` command answers.
// The story matches the rest of the demo: the checkout chat ran on Claude Code, which started two
// subagents, looked at the checkout page in the browser app, hit its limit and handed off to Codex;
// Codex is now waiting for a permission, one earlier test run failed, and a Codex worker fixed the
// flaky cart test.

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

function chatGraph(): { nodes: Node[]; edges: Edge[] } {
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
    status: 'done', agent: 'claude-code', model: 'claude-opus-4-5', chat_id: 'checkout', session_id: 'claude-code:demo', started_at: at(240), updated_at: at(44),
    stats: { turns: CLAUDE_TURNS.length + EARLIER, tools: 15, skills: 1, mcp: 1, files_changed: 3, duration_ms: 196 * 60000, cost_usd: 1.42, cost_trust: 'estimated', error_count: 0 },
    input: 'Build the checkout flow with saved addresses. Offer saved addresses first and keep the old form for new ones.',
    output: 'Arrow keys move between addresses; I started two subagents for tests and an API check.', links: [{ kind: 'open_chat', label: 'Open chat', target: 'checkout' }] });
  add({ id: 'subagent:checkout-sub-1', kind: 'subagent', rank: 3, parent: 'session:claude-code:demo', title: 'Write picker keyboard tests', subtitle: 'Claude Code · claude-sonnet-4-5', status: 'working',
    agent: 'claude-code', model: 'claude-sonnet-4-5', chat_id: 'checkout-sub-1', session_id: 'checkout-sub-1', started_at: at(50), updated_at: at(0),
    stats: { turns: 1, tools: 2, skills: 0, mcp: 0, files_changed: 1, duration_ms: 50 * 60000, cost_trust: 'unknown', error_count: 0 },
    input: 'Write tests for AddressPicker: arrow keys move focus, Enter picks, Escape returns to the form.', output: 'Added 5 tests. Running them now.',
    links: [{ kind: 'open_chat', label: 'Open subagent', target: 'checkout-sub-1' }] }, 'spawned');
  add({ id: 'subagent:checkout-sub-2', kind: 'subagent', rank: 3, parent: 'session:claude-code:demo', title: 'Check address API for edge cases', subtitle: 'Claude Code · claude-sonnet-4-5', status: 'done',
    agent: 'claude-code', model: 'claude-sonnet-4-5', chat_id: 'checkout-sub-2', session_id: 'checkout-sub-2', started_at: at(49), updated_at: at(40),
    stats: { turns: 1, tools: 1, skills: 0, mcp: 0, files_changed: 0, duration_ms: 9 * 60000, cost_trust: 'unknown', error_count: 0 },
    input: 'Read the address API and list inputs that could break the picker (empty lines, very long names, missing postcode).',
    output: 'Found 3 edge cases: empty second line, names over 80 characters, and addresses without a postcode.',
    links: [{ kind: 'open_chat', label: 'Open subagent', target: 'checkout-sub-2' }] }, 'spawned');
  add({ id: 'computer_use:demo-1', kind: 'computer_use', rank: 3, parent: 'session:claude-code:demo', title: 'Computer use: Firefox', subtitle: '6 calls', status: 'done',
    agent: 'claude-code', model: 'claude-opus-4-5', chat_id: 'checkout', started_at: at(70), updated_at: at(67),
    computer_use: { calls: 6, duration_ms: 3 * 60000, actions: { looked: 2, acted: 1, pictures: 1, opened: 1, steps: 3 }, stopped: false, hidden_calls: 0, list: [
      { at: at(70), title: 'Open Firefox' },
      { at: at(69.5), title: 'Read the window' },
      { at: at(69), title: 'Run 3 steps', detail: 'Clicking Checkout, Typing into Address, Pressing a key' },
      { at: at(68.5), title: 'Run 1 step', outcome: 'refused' },
      { at: at(68), title: 'Read the window' },
      { at: at(67), title: 'Take a picture' },
    ] },
    links: [{ kind: 'open_chat', label: 'Open chat', target: 'checkout' }] }, 'spawned');

  add({ id: 'session:codex:demo', kind: 'session', rank: 2, parent: 'chat:checkout', title: 'Codex · gpt-5-codex', subtitle: `${CODEX_TURNS.length} turns`, status: 'needs_you',
    agent: 'codex', model: 'gpt-5-codex', chat_id: 'checkout', session_id: 'codex:demo', started_at: at(43), updated_at: at(1),
    stats: { turns: CODEX_TURNS.length, tools: 5, skills: 0, mcp: 0, files_changed: 1, duration_ms: 42 * 60000, cost_usd: 0.38, cost_trust: 'estimated', error_count: 1 },
    output: CODEX_TURNS[CODEX_TURNS.length - 1][1], links: [{ kind: 'open_chat', label: 'Open chat', target: 'checkout' }] }, 'handoff');
  edges[edges.length - 1] = { from: 'session:claude-code:demo', to: 'session:codex:demo', kind: 'handoff', at: at(43), reason: 'limit reached' };
  add({ id: 'permission:demo-1', kind: 'permission', rank: 3, parent: 'session:codex:demo', title: 'Permission: shell', subtitle: 'npm run e2e -- --project=checkout', status: 'needs_you',
    approval_id: 'demo-approval-e2e', input: 'npm run e2e -- --project=checkout\n\nOpens a browser and runs the checkout end to end tests.', started_at: at(1), updated_at: new Date(Date.now() + 9 * 60000).toISOString(),
    chat_id: 'checkout', links: [{ kind: 'approve', label: 'Approve or deny', target: 'demo-approval-e2e' }, { kind: 'open_chat', label: 'Open chat', target: 'checkout' }] }, 'waiting');
  add({ id: 'worker:wkr-demo-1', kind: 'worker', rank: 2, parent: 'chat:checkout', title: 'Worker · Codex', subtitle: 'Fix the flaky cart total test.', status: 'done',
    agent: 'codex', chat_id: 'flaky', started_at: at(130), updated_at: at(120), input: 'Fix the flaky cart total test.',
    output: 'The test read the total before the discount request settled. It now waits for it; 200 runs in a row pass.',
    links: [{ kind: 'open_chat', label: 'Open worker chat', target: 'flaky' }, { kind: 'open_graph', label: 'Open its graph', target: 'flaky' }] }, 'spawned');
  add({ id: 'result:pr:128', kind: 'result', rank: 3, parent: 'worker:wkr-demo-1', title: 'PR #128', subtitle: 'https://github.com/acme/storefront/pull/128', status: 'done',
    chat_id: 'checkout', links: [{ kind: 'open_url', label: 'Open PR #128', target: 'https://github.com/acme/storefront/pull/128' }] });
  return { nodes, edges };
}

function allGraph(): { nodes: Node[]; edges: Edge[] } {
  const chat = chatGraph();
  const plan: Node[] = [
    { id: 'task:plan:plan-demo', kind: 'task', rank: 0, title: 'Plan: Saved addresses polish', subtitle: '1 of 3 steps done', status: 'working' },
    { id: 'plan-step:w2', kind: 'worker', rank: 1, parent: 'task:plan:plan-demo', title: 'Worker 2', subtitle: 'Swap the old form for the picker in every place found', status: 'working', agent: 'claude-code', chat_id: 'checkout-sub-4',
      input: 'Swap the old form for the picker in every place found', links: [{ kind: 'open_chat', label: 'Open worker chat', target: 'checkout-sub-4' }] },
    { id: 'plan-step:w3', kind: 'worker', rank: 1, parent: 'task:plan:plan-demo', title: 'Worker 3', subtitle: 'Waiting to start · Update the checkout docs', status: 'done', agent: 'claude-code',
      input: 'Update the checkout docs' },
    { id: 'task:prompt:pipeline', kind: 'task', rank: 0, title: 'Your request', subtitle: 'Clean up the deploy pipeline', status: 'error', input: 'Clean up the deploy pipeline and drop the unused staging job.' },
    { id: 'chat:pipeline', kind: 'chat', rank: 1, parent: 'task:prompt:pipeline', title: 'Clean up deploy pipeline', subtitle: 'infra', status: 'error', chat_id: 'pipeline',
      links: [{ kind: 'open_chat', label: 'Open chat', target: 'pipeline' }] },
    { id: 'session:antigravity:demo', kind: 'session', rank: 2, parent: 'chat:pipeline', title: 'Antigravity · gemini-3-pro', subtitle: '3 turns', status: 'error', agent: 'antigravity', chat_id: 'pipeline', session_id: 'antigravity:demo',
      stats: { turns: 3, tools: 4, skills: 0, mcp: 0, files_changed: 1, duration_ms: 14 * 60000, cost_trust: 'unknown', error_count: 1 },
      output: 'Usage limit reached: Gemini 3 Pro quota exhausted. It resets at 18:00.' },
  ];
  const planEdges: Edge[] = plan.filter((n) => n.parent).map((n) => ({ from: n.parent!, to: n.id, kind: n.kind === 'worker' ? 'spawned' : 'flow' }));
  return { nodes: [...chat.nodes, ...plan], edges: [...chat.edges, ...planEdges] };
}

/** The demo's answer to `agent_graph`. */
export function demoAgentGraph(request: Record<string, unknown>): Record<string, unknown> {
  const expand = (request.expand && typeof request.expand === 'object' ? request.expand : {}) as Record<string, number>;
  const all = request.scope === 'all-active';
  const id = String(request.session_id || '');
  const compact = typeof window !== 'undefined' && (window as unknown as Record<string, unknown>).__readmeCompactGraph === true;
  const { nodes, edges } = all ? allGraph() : id === 'checkout' ? chatGraph() : {
    nodes: [
      { id: `chat:${id}`, kind: 'chat', rank: 1, title: 'This chat', subtitle: '', status: 'done', chat_id: id, links: [{ kind: 'open_chat', label: 'Open chat', target: id }] },
      { id: `session:${id}`, kind: 'session', rank: 2, parent: `chat:${id}`, title: 'Codex · gpt-5-codex', subtitle: '1 turn', status: 'done', agent: 'codex', chat_id: id, session_id: id,
        stats: { turns: 1, tools: 2, skills: 0, mcp: 0, files_changed: 1, duration_ms: 120000, cost_trust: 'unknown', error_count: 0 } },
    ],
    edges: [{ from: `chat:${id}`, to: `session:${id}`, kind: 'flow' }],
  };
  if (compact && !all && id === 'checkout') {
    const gone = new Set<string>(['task:prompt:checkout', 'subagent:checkout-sub-1', 'subagent:checkout-sub-2', 'computer_use:demo-1']);
    const chat = nodes.find((n) => n.id === 'chat:checkout');
    if (chat) delete chat.parent;
    for (let i = nodes.length - 1; i >= 0; i--) if (gone.has(nodes[i].id)) nodes.splice(i, 1);
    for (let i = edges.length - 1; i >= 0; i--) if (gone.has(edges[i].from) || gone.has(edges[i].to)) edges.splice(i, 1);
  }
  const counts: Record<string, number> = {};
  for (const n of nodes) counts[n.kind] = (counts[n.kind] ?? 0) + 1;
  return { scope: all ? 'all' : 'chat', revision: `demo-${JSON.stringify(expand)}`, generated_at: new Date().toISOString(), nodes, edges, counts, truncated: false, more_chats: 0, expand_step: 40 };
}

/** The demo's answer to `agent_graph_session` for the side panel. */
export function demoAgentGraphSession(request: Record<string, unknown>): Record<string, unknown> {
  const sid = String(request.session_id || '').replace(/^(session|subagent):/, '');
  if (sid === 'claude-code:demo') {
    const earlier: typeof CLAUDE_TURNS = Array.from({ length: EARLIER }, (_, i) => [`Early setup step ${i + 1}: read the cart and checkout code.`, 'Read the files and summarized them.', [['Read', `src/cart/part-${i + 1}.ts`]]]);
    const all = [...earlier, ...CLAUDE_TURNS];
    return {
      type: 'agent_graph_session',
      session_id: sid,
      agent: 'claude-code',
      model: 'claude-opus-4-5',
      hidden_turns: 0,
      turns: all.map(([prompt, reply, tools], index) => ({
        id: `turn:claude-${index + 1}`,
        title: `Turn ${index + 1}`,
        status: 'done',
        started_at: at(200 - index * 8),
        prompt,
        reply,
        steps: tools.filter(([t]) => t !== 'Task').map(([tool, input], step) => {
          const kind = tool === 'Skill' ? 'skill' : tool.startsWith('mcp__') ? 'mcp' : 'tool';
          return {
            id: `step:claude-${index + 1}:${step}`,
            kind,
            title: kind === 'mcp' ? 'figma: get_design_context' : kind === 'skill' ? `Skill: ${input}` : tool,
            subtitle: kind === 'skill' ? tool : input,
            status: 'done',
            started_at: at(199 - index * 8),
            input,
            edits_files: ['Edit', 'Write'].includes(tool),
          };
        }),
      })),
    };
  }
  if (sid === 'codex:demo') {
    return {
      type: 'agent_graph_session',
      session_id: sid,
      agent: 'codex',
      model: 'gpt-5-codex',
      hidden_turns: 0,
      turns: CODEX_TURNS.map(([prompt, reply, tools], index) => {
        const last = index === CODEX_TURNS.length - 1;
        const failed = tools.some(([, , state]) => state === 'error');
        return {
          id: `turn:codex-${index + 1}`,
          title: `Turn ${index + 1}`,
          status: last ? 'needs_you' : failed ? 'error' : 'done',
          started_at: at(40 - index * 20),
          prompt,
          reply,
          error: failed ? 'npm test failed: AddressPicker > Enter picks the focused address' : undefined,
          steps: tools.map(([tool, input, state], step) => ({
            id: `step:codex-${index + 1}:${step}`,
            kind: 'tool',
            title: tool,
            subtitle: input,
            status: state === 'error' ? 'error' : state === 'working' ? 'working' : 'done',
            started_at: at(38 - index * 20 - step),
            input,
            output: state === 'error' ? 'npm test failed: 1 failing, 23 passing' : undefined,
            edits_files: tool === 'apply_patch',
          })),
        };
      }),
    };
  }
  return {
    type: 'agent_graph_session',
    session_id: sid,
    hidden_turns: 0,
    turns: [{ id: `turn:${sid}:1`, title: 'Turn 1', status: 'done', started_at: at(10), prompt: 'Inspect and update the target files.', reply: 'Done.', steps: [] }],
  };
}
