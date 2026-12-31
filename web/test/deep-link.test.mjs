import test from 'node:test';
import assert from 'node:assert/strict';
import { legacyLink } from '../app-ui/ui/deep-link.ts';

test('#/settings opens Settings over Home, like the old #settings links', () => {
  assert.deepEqual(legacyLink('#/settings'), { route: '#/home', settings: true });
  assert.deepEqual(legacyLink('#/settings/agents'), { route: '#/home', settings: true, section: 'agents' });
  assert.deepEqual(legacyLink('#/settings/MCP%20servers?from=docs'.replace('%20', ' ')), { route: '#/home', settings: true, section: 'mcp-servers' });
  assert.deepEqual(legacyLink('#settings'), { route: '#/home', settings: true });
});

test('real routes and unknown links are left alone', () => {
  assert.deepEqual(legacyLink('#/insights'), {});
  assert.deepEqual(legacyLink('#/chat/abc'), {});
  assert.deepEqual(legacyLink(''), {});
  assert.deepEqual(legacyLink('#usage'), { route: '#/insights' });
  assert.deepEqual(legacyLink('#chat?folder=%2Fa'), { route: '#/home', folder: '/a' });
});
