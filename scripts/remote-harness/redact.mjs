#!/usr/bin/env node
// Rewrites the harness logs in place without any token the run held, before they are uploaded.
import { existsSync, readFileSync, writeFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { outDir } from './config.mjs';
import { redact, secretsOf } from './helpers.mjs';

let state = {};
try { state = JSON.parse(readFileSync(path.join(outDir, 'state.json'), 'utf8')); } catch { /* no state: nothing to redact by value */ }
const secrets = secretsOf(state);
if (existsSync(outDir)) for (const name of readdirSync(outDir).filter((file) => file.endsWith('.log') || file.endsWith('.json'))) {
  const file = path.join(outDir, name);
  writeFileSync(file, redact(readFileSync(file, 'utf8'), secrets));
}
