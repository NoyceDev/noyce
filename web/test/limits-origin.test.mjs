import assert from 'node:assert/strict';
import test from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { limitsForOrigin, limitsOriginOfWorkspace, originOfWorkspace, originOfDistro, originName, noLimitsText } = await import(new URL('../app-ui/data/limits-origin.ts', import.meta.url));

const card = (provider, leftPct, origins) => ({ provider, name: provider, plan: null, headline: { leftPct }, windows: [], note: null, ...(origins ? { account: 'x', origins } : {}) });
const limits = [
  card('claude', 0, ['']),
  card('claude', 80, ['wsl:Ubuntu-22.04']),
  card('claude', 33, ['wsl:Debian']),
  card('codex', 55, ['', 'wsl:Debian']),
  card('antigravity', 12),
  card('gemini', 70, ['wsl:Ubuntu-22.04']),
];

test('each environment gets its own reading for the same provider', () => {
  assert.equal(limitsForOrigin(limits, 'claude', '').headline.leftPct, 0);
  assert.equal(limitsForOrigin(limits, 'claude', 'wsl:Ubuntu-22.04').headline.leftPct, 80);
  assert.equal(limitsForOrigin(limits, 'claude', 'wsl:Debian').headline.leftPct, 33);
});

test('a card covering several origins serves each of them', () => {
  assert.equal(limitsForOrigin(limits, 'codex', '').headline.leftPct, 55);
  assert.equal(limitsForOrigin(limits, 'codex', 'wsl:Debian').headline.leftPct, 55);
  assert.equal(limitsForOrigin(limits, 'codex', 'wsl:Ubuntu-22.04'), null);
});

test('a provider without origins is a host reading and never shown for another environment', () => {
  assert.equal(limitsForOrigin(limits, 'antigravity', '').headline.leftPct, 12);
  assert.equal(limitsForOrigin(limits, 'antigravity', 'wsl:Debian'), null);
});

test('an environment that never reported gets null, not the other environment number', () => {
  assert.equal(limitsForOrigin(limits, 'gemini', ''), null);
  assert.equal(limitsForOrigin(limits, 'claude', 'wsl:Arch'), null);
  assert.equal(limitsForOrigin(null, 'claude', ''), null);
});

test('origins come from workspace paths and distro names', () => {
  assert.equal(originOfWorkspace('\\\\wsl.localhost\\Ubuntu-22.04\\home\\me\\app'), 'wsl:Ubuntu-22.04');
  assert.equal(originOfWorkspace('//wsl$/Debian/home'), 'wsl:Debian');
  assert.equal(originOfWorkspace('C:\\Users\\me\\app'), '');
  assert.equal(originOfWorkspace(undefined), '');
  assert.equal(originOfDistro('Debian'), 'wsl:Debian');
  assert.equal(originOfDistro(null), '');
});

test('the empty message names the agent and the environment from data', () => {
  assert.equal(noLimitsText('Codex', originName('wsl:Debian')), 'No Codex limits reported from WSL: Debian yet');
  assert.equal(noLimitsText('Gemini', originName('')), 'No Gemini limits reported from this computer yet');
});

test('a chat on an SSH machine uses that machine reading, named by its address', () => {
  assert.equal(limitsOriginOfWorkspace('ssh://dev@box:2222/srv/app'), 'ssh:dev@box:2222');
  assert.equal(limitsOriginOfWorkspace('//wsl$/Debian/home'), 'wsl:Debian');
  assert.equal(limitsOriginOfWorkspace('/srv/app'), '');
  const both = [card('codex', 55, ['']), card('codex', 7, ['ssh:dev@box:2222'])];
  assert.equal(limitsForOrigin(both, 'codex', 'ssh:dev@box:2222').headline.leftPct, 7);
  assert.equal(originName('ssh:dev@box'), 'SSH: dev@box');
});

test('the status bar and the Overview name where the open chat runs, not always this computer', async () => {
  const { readFile } = await import('node:fs/promises');
  const read = (file) => readFile(new URL(`../app-ui/shell/${file}`, import.meta.url), 'utf8');
  assert.equal(originName(limitsOriginOfWorkspace('\\\\wsl.localhost\\Ubuntu-22.04\\home\\me\\app')), 'WSL: Ubuntu-22.04');
  assert.match(await read('App.tsx'), /<StatusBar [^>]*origin=\{openChatOrigin\}/);
  assert.match(await read('StatusBar.tsx'), /origin \? <span className="status-name"[^>]*>\{originName\(origin\)\}/);
  assert.match(await read('MachineRow.tsx'), /distro \? originName\(distro\)/);
});
