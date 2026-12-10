// Puts the scripted agent first on PATH as `claude` and makes a git workspace for it to run in.
import { chmod, copyFile, mkdir, writeFile } from 'node:fs/promises';
import { execFile } from 'node:child_process';
import path from 'node:path';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';

const run = promisify(execFile);

export async function installFakeAgent(scratch) {
  const bin = path.join(scratch, 'bin');
  await mkdir(bin, { recursive: true });
  const target = path.join(bin, 'claude.mjs');
  await copyFile(path.join(path.dirname(fileURLToPath(import.meta.url)), 'claude.mjs'), target);
  await chmod(target, 0o755);
  // The launcher resolves `claude` by name, so a shim that runs the script with this node.
  await writeFile(path.join(bin, 'claude'), `#!/bin/sh\nexec "${process.execPath}" "${target}" "$@"\n`);
  await chmod(path.join(bin, 'claude'), 0o755);
  await writeFile(path.join(bin, 'claude.cmd'), `@echo off\r\n"${process.execPath}" "${target}" %*\r\n`);
  const pkg = path.join(bin, 'node_modules', '@anthropic-ai', 'claude-code');
  await mkdir(pkg, { recursive: true });
  await copyFile(target, path.join(pkg, 'cli.mjs'));
  await writeFile(path.join(pkg, 'package.json'), JSON.stringify({ name: '@anthropic-ai/claude-code', bin: { claude: 'cli.mjs' } }));
  const workspace = path.join(scratch, 'workspace');
  await mkdir(workspace, { recursive: true });
  await writeFile(path.join(workspace, 'README.md'), '# Harness workspace\n');
  const git = (...args) => run('git', ['-C', workspace, ...args]);
  await git('init', '-q', '-b', 'main');
  await git('-c', 'user.name=Harness', '-c', 'user.email=harness@noyce.test', 'add', '.');
  await git('-c', 'user.name=Harness', '-c', 'user.email=harness@noyce.test', 'commit', '-q', '-m', 'init');
  return { bin, workspace };
}
