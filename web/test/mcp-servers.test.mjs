import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  agyAddCommand, draftFromServer, draftProblem, draftToRequest, emptyDraft, missingValues, parseArgs, recordSummary, scopeSummary, toolList, transportSummary,
} from '../app-ui/ui/mcp-servers.ts';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const agents = [{ id: 'claude-code', label: 'Claude Code' }, { id: 'codex', label: 'Codex' }, { id: 'antigravity', label: 'Antigravity' }];
const github = {
  id: 'm1', name: 'github', enabled: true,
  transport: { type: 'stdio', command: 'npx', args: ['-y', '@acme/github mcp'], env_keys: ['GITHUB_TOKEN'] },
  agents: null, projects: null, has_value: { GITHUB_TOKEN: true },
};

test('a saved server becomes an editor draft without any value, and back', () => {
  const draft = draftFromServer(github);
  assert.deepEqual(draft.rows, [{ key: 'GITHUB_TOKEN', value: '', saved: true }]);
  assert.equal(draft.args, '-y\n@acme/github mcp');
  const { server, values } = draftToRequest(draft);
  assert.deepEqual(server.transport, { type: 'stdio', command: 'npx', args: ['-y', '@acme/github mcp'], env_keys: [] });
  assert.deepEqual(values, [{ key: 'GITHUB_TOKEN', value: null }], 'an empty field keeps the saved value');
  assert.equal(server.agents, null);
  assert.equal(server.projects, null);
});

test('arguments are one per line, keeping spaces inside a line', () => {
  assert.deepEqual(parseArgs('-y\r\n\n  @x/y  \nC:\\My Code\n'), ['-y', '  @x/y  ', 'C:\\My Code']);
});

test('draft problems say what to fix', () => {
  const d = emptyDraft();
  assert.match(draftProblem(d), /Enter a name/);
  assert.match(draftProblem({ ...d, name: 'my server' }), /letters, numbers/);
  assert.match(draftProblem({ ...d, name: 'ok' }), /Enter the command/);
  assert.match(draftProblem({ ...d, name: 'ok', kind: 'http', url: 'example.com' }), /http:\/\//);
  assert.match(draftProblem({ ...d, name: 'ok', command: 'x', rows: [{ key: 'T', value: '', saved: false }] }), /Enter a value for T/);
  assert.equal(draftProblem({ ...d, name: 'ok', command: 'x', rows: [{ key: 'T', value: '', saved: true }] }), '');
  assert.match(draftProblem({ ...d, name: 'ok', command: 'x', allAgents: false }), /at least one agent/);
  assert.match(draftProblem({ ...d, name: 'ok', command: 'x', allProjects: false }), /project folder/);
});

test('summaries read plainly', () => {
  assert.equal(transportSummary(github.transport), 'npx -y "@acme/github mcp"');
  assert.equal(scopeSummary(github, agents), 'All agents, all projects');
  assert.equal(scopeSummary({ agents: ['claude-code', 'codex'], projects: ['C:\\code\\shop'] }, agents), 'Claude Code and Codex, only in shop');
  assert.equal(scopeSummary({ agents: ['codex'], projects: ['/a', '/b'] }, agents), 'Codex, in 2 project folders');
  assert.deepEqual(missingValues({ ...github, has_value: { GITHUB_TOKEN: false } }), ['GITHUB_TOKEN']);
  assert.deepEqual(missingValues({ ...github, has_value: { GITHUB_TOKEN: null } }), [], 'unknown is not reported as missing');
  assert.equal(toolList(['a', 'b', 'c'], 2), 'a, b and 1 more');
});

test('the Antigravity command never carries a value', () => {
  assert.equal(agyAddCommand(github), 'agy mcp add --env GITHUB_TOKEN=<value> github -- npx -y "@acme/github mcp"');
  const http = { ...github, name: 'docs', transport: { type: 'http', url: 'https://d.example/mcp', header_keys: ['Authorization'] } };
  assert.equal(agyAddCommand(http), 'agy mcp add --header "Authorization: <value>" docs https://d.example/mcp');
});

test('a chat record summary counts servers', () => {
  const base = { agent: 'codex', launched_at: '', noyce_tools: false, attached: [], skipped: [] };
  assert.equal(recordSummary(base), "This chat's agent got no MCP servers from Noyce.");
  assert.equal(recordSummary({ ...base, noyce_tools: true, attached: [{ name: 'a', attached_as: 'a', transport: 'stdio' }] }), "This chat's agent got 1 MCP server from Noyce, plus Noyce's own tools.");
});

test('MCP screens use no em dashes and never render values', () => {
  for (const file of ['app-ui/screens/McpServersSettings.tsx', 'app-ui/shell/McpSection.tsx', 'app-ui/ui/mcp-servers.ts']) {
    const text = readFileSync(resolve(root, file), 'utf8');
    assert.ok(!text.includes('\u2014'), `${file} has an em dash`);
  }
  const settings = readFileSync(resolve(root, 'app-ui/screens/McpServersSettings.tsx'), 'utf8');
  assert.match(settings, /<PasswordInput/, 'values are typed into password fields');
});
