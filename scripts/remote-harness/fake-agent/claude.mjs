#!/usr/bin/env node
// Scripted stand-in for the Claude Code CLI, used by the Remote harness. It behaves like an
// interactive agent in a terminal: echoes keystrokes, and on Enter writes a user and an assistant
// entry to the Claude project log (which the daemon ingests like any real session) after a fixed
// delay. No network, no model, no account. Never reads or writes anything outside its own home.
import { appendFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { randomUUID } from 'node:crypto';
import path from 'node:path';

// The daemon also runs `claude` for version and model probes; answer those without a session.
if (process.argv.includes('--version')) { console.log('2.1.252 (Claude Code)'); process.exit(0); }
if (!process.stdin.isTTY) process.exit(0);

const delay = Number(process.env.HARNESS_FAKE_DELAY_MS || 400);
const config = process.env.CLAUDE_CONFIG_DIR || path.join(process.env.HOME || '.', '.claude');
const cwd = process.cwd();
const dir = path.join(config, 'projects', cwd.replace(/[^A-Za-z0-9]/g, '-'));
const sessionId = randomUUID();
const file = path.join(dir, `${sessionId}.jsonl`);
mkdirSync(dir, { recursive: true });
const trace = (line) => { if (process.env.HARNESS_FAKE_LOG) try { appendFileSync(process.env.HARNESS_FAKE_LOG, `${new Date().toISOString()} ${line}\n`); } catch { /* optional */ } };

let last = null;
const write = (entry) => {
  const base = { parentUuid: last, isSidechain: false, uuid: randomUUID(), timestamp: new Date().toISOString(), userType: 'external', entrypoint: 'cli', cwd, sessionId, version: '2.1.252', gitBranch: 'main' };
  const full = { ...base, ...entry };
  last = full.uuid;
  appendFileSync(file, `${JSON.stringify(full)}\n`);
};

// Claude writes its log once the first prompt is sent; the file must exist for ingest to see a session.
writeFileSync(file, '');
// The daemon waits for Claude's own ready marker before it types a chat prompt.
process.stdout.write('Fake agent ready.\r\n\r\n> \r\n  ? for shortcuts\r\n');
if (process.stdin.isTTY) process.stdin.setRawMode(true);
process.stdin.setEncoding('utf8');

let line = '';
let busy = false;
// Prompts from the daemon arrive as bracketed paste; a real agent strips the markers too.
process.stdin.on('data', (raw) => {
  const chunk = raw.replaceAll('\u001b[200~', '').replaceAll('\u001b[201~', '');
  for (const ch of chunk) {
    if (ch === '\r' || ch === '\n') {
      const text = line.trim();
      line = '';
      process.stdout.write('\r\n');
      if (!text || busy) { process.stdout.write('> '); continue; }
      busy = true;
      trace(`prompt ${JSON.stringify(text)}`);
      write({ type: 'user', message: { role: 'user', content: [{ type: 'text', text }] } });
      setTimeout(() => {
        const reply = `Fake reply to: ${text}`;
        write({ type: 'assistant', requestId: `req_${randomUUID()}`, message: { model: 'claude-opus-5', id: `msg_${randomUUID()}`, type: 'message', role: 'assistant', content: [{ type: 'text', text: reply }], stop_reason: 'end_turn', stop_sequence: null, usage: { input_tokens: 10, output_tokens: 8, cache_creation_input_tokens: 0, cache_read_input_tokens: 0 } } });
        process.stdout.write(`${reply}\r\n> `);
        busy = false;
      }, delay);
    } else if (ch === '\u0003') {
      process.exit(0);
    } else if (ch === '\u007f') {
      if (line) { line = line.slice(0, -1); process.stdout.write('\b \b'); }
    } else {
      line += ch;
      process.stdout.write(ch);
    }
  }
});
process.stdin.on('end', () => process.exit(0));
