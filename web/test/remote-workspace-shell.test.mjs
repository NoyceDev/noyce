import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);

const { planWorkspaceShells, workspaceShellFailure } = await import('../app-ui/screens/workspace-shell.ts');

test('workspace terminal starts a shell when none runs, else shows the running ones', () => {
  assert.deepEqual(planWorkspaceShells([], 3), { kind: 'start' });
  assert.deepEqual(planWorkspaceShells(['a', 'b', 'c'], 2), { kind: 'show', ids: ['a', 'b'], hidden: 1 });
  assert.deepEqual(planWorkspaceShells(['a'], 0), { kind: 'show', ids: ['a'], hidden: 0 });
});

test('a workspace terminal that does not open says why and what to do', () => {
  assert.match(workspaceShellFailure(new Error('Your desktop did not answer.')), /did not answer in time.*tap Workspace terminal again/);
  assert.equal(workspaceShellFailure(new Error('No shell was found on this computer.')), 'No shell was found on this computer.');
});
