import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import test from 'node:test';

const { SITE_UPDATED, lastUpdatedIn } = await import(new URL('../lib/site.ts', import.meta.url));

test('a page with its own updated date gets that date in the sitemap', () => {
  assert.equal(lastUpdatedIn('<DocPage path="/docs/x" updated="2026-12-19" title="X">'), '2026-12-19');
  assert.equal(lastUpdatedIn('<DocPage path="/docs/x" updated="2026-12-19" published="2026-12-18">'), '2026-12-19');
  const insights = readFileSync(new URL('../app/docs/insights/page.tsx', import.meta.url), 'utf8');
  assert.equal(lastUpdatedIn(insights), /\bupdated="([\d-]+)"/.exec(insights)?.[1] ?? SITE_UPDATED);
});

test('a page without an updated date falls back to the site review date', () => {
  assert.equal(lastUpdatedIn('<DocPage path="/docs/x" title="X">'), SITE_UPDATED);
  // A page added after that review is never dated before it went up.
  assert.equal(lastUpdatedIn('<DocPage path="/docs/x" published="2099-01-01">'), '2099-01-01');
});

test('no docs page says it was updated before it was published', () => {
  const docs = new URL('../app/docs/', import.meta.url);
  for (const entry of readdirSync(docs, { withFileTypes: true }).filter(e => e.isDirectory())) {
    const source = readFileSync(new URL(`${entry.name}/page.tsx`, docs), 'utf8');
    const published = /\bpublished="([\d-]+)"/.exec(source)?.[1];
    const updated = /\bupdated="([\d-]+)"/.exec(source)?.[1];
    if (published && updated) assert.ok(published <= updated, `${entry.name}: published ${published} after updated ${updated}`);
  }
});
