import assert from 'node:assert/strict';
import { test } from 'node:test';
import { forgeLabels } from '../app-ui/shell/forge.ts';

test('forgeLabels returns uniform labels for Bitbucket, GitLab, GitHub, and unknown', () => {
  const bb = forgeLabels('bitbucket');
  assert.equal(bb.forgeName, 'Bitbucket');
  assert.equal(bb.requestLabel, 'Pull request');
  assert.equal(bb.shortLabel, 'PR');
  assert.equal(bb.numberPrefix, '#');
  assert.equal(bb.checksLabel, 'Bitbucket Pipelines');
  assert.match(bb.commentsLabel, /PR comments/);

  const gl = forgeLabels('gitlab');
  assert.equal(gl.forgeName, 'GitLab');
  assert.equal(gl.requestLabel, 'Merge request');
  assert.equal(gl.shortLabel, 'MR');
  assert.equal(gl.numberPrefix, '!');
  assert.equal(gl.checksLabel, 'Pipelines');

  const gh = forgeLabels('github');
  assert.equal(gh.forgeName, 'GitHub');
  assert.equal(gh.requestLabel, 'Pull request');
  assert.equal(gh.checksLabel, 'CI checks');

  const unknown = forgeLabels('unknown');
  assert.equal(unknown.requestLabel, 'Pull request');
  assert.equal(unknown.numberPrefix, '#');
});
