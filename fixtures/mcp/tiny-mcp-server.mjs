#!/usr/bin/env node
// A tiny stdio MCP server used by Noyce's MCP server tests and end-to-end checks.
// It speaks newline-delimited JSON-RPC on stdin/stdout and offers two tools.
//
// Environment:
//   TINY_MCP_LOG    append a line per event to this file (never secret values, only lengths)
//   TINY_MCP_CHECK  name of a variable whose presence and length are logged at start
//   TINY_MCP_MODE   "exit" prints to stderr and exits with code 3 before answering,
//                   "hang" never answers, "flood" writes one endless line to stdout and a
//                   very long line to stderr without answering, anything else behaves normally
import { appendFileSync } from 'node:fs';
import { createInterface } from 'node:readline';

const log = (line) => {
  if (process.env.TINY_MCP_LOG) appendFileSync(process.env.TINY_MCP_LOG, `${new Date().toISOString()} ${line}\n`);
};
const mode = process.env.TINY_MCP_MODE || '';
const check = process.env.TINY_MCP_CHECK;
log(`start pid=${process.pid}${check ? ` ${check}=${process.env[check] ? `set(length ${process.env[check].length})` : 'missing'}` : ''}`);

if (mode === 'exit') {
  process.stderr.write('starting tiny server\n');
  process.stderr.write(`could not sign in with token ${process.env.TINY_MCP_SECRET || 'none'}\n`);
  process.exit(3);
}

if (mode === 'flood') {
  process.stderr.write(`${'e'.repeat(1 << 20)}\n`);
  const block = 'x'.repeat(1 << 16);
  const pump = () => {
    while (process.stdout.write(block)) { /* keep the pipe full */ }
    process.stdout.once('drain', pump);
  };
  pump();
}

const tools = [
  { name: 'probe_echo', description: 'Echoes the text it is given.', inputSchema: { type: 'object', properties: { text: { type: 'string' } }, required: ['text'] } },
  { name: 'probe_time', description: 'Returns the server time.', inputSchema: { type: 'object', properties: {} } },
];

const send = (message) => process.stdout.write(`${JSON.stringify(message)}\n`);

createInterface({ input: process.stdin }).on('line', (line) => {
  if (!line.trim() || mode === 'hang') return;
  let request;
  try { request = JSON.parse(line); } catch { return; }
  const { id, method, params } = request;
  log(`request ${method}${method === 'initialize' ? ` from ${params?.clientInfo?.name || 'unknown'}` : ''}`);
  if (id === undefined) return;
  if (method === 'initialize') {
    send({ jsonrpc: '2.0', id, result: { protocolVersion: params?.protocolVersion || '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'tiny-mcp-server', version: '1.0.0' } } });
  } else if (method === 'tools/list') {
    send({ jsonrpc: '2.0', id, result: { tools } });
  } else if (method === 'tools/call') {
    const text = params?.name === 'probe_echo' ? String(params?.arguments?.text ?? '') : new Date().toISOString();
    send({ jsonrpc: '2.0', id, result: { content: [{ type: 'text', text }] } });
  } else if (method === 'ping') {
    send({ jsonrpc: '2.0', id, result: {} });
  } else {
    send({ jsonrpc: '2.0', id, error: { code: -32601, message: `Method not found: ${method}` } });
  }
});
