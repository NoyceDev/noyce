import test from 'node:test';
import assert from 'node:assert/strict';
import { renderPrMarkdown } from '../app-ui/ui/pr-markdown.ts';

test('headings and lists render instead of showing literal markers', () => {
  const html = renderPrMarkdown('## Summary\n\n- one\n- two');
  assert.match(html, /<h2>Summary<\/h2>/);
  assert.match(html, /<li>one<\/li>/);
  assert.doesNotMatch(html, /##/);
});

test('raw HTML is escaped and links are not navigable', () => {
  const html = renderPrMarkdown('<img src=x onerror=alert(1)> [site](https://example.com)');
  assert.doesNotMatch(html, /<img/);
  assert.doesNotMatch(html, /<a /);
  assert.match(html, /class="md-link"/);
});
