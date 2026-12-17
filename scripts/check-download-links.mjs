#!/usr/bin/env node
// Every download link in the README and its translations must resolve.
//
// Checks each link to a release asset or the downloads page (GitHub releases, noyce.dev/downloads)
// with HEAD, following redirects, and falls back to a one-byte GET where a host refuses HEAD.
// Run after a release is published, and in CI (readme-links.yml), so a renamed or missing
// asset is caught before people click it.
//   node scripts/check-download-links.mjs [files...]
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const defaults = ['README.md', ...readdirSync(path.join(root, 'docs/readme')).filter((n) => /^README\..+\.md$/.test(n)).map((n) => `docs/readme/${n}`)];
const files = process.argv.slice(2).length ? process.argv.slice(2) : defaults;
const isDownload = (url) => /^https:\/\/github\.com\/NoyceDev\/noyce\/releases\//.test(url) || /^https:\/\/noyce\.dev\/downloads(\/|$)/.test(url);

export function downloadLinks(markdown) {
  const found = new Set();
  for (const match of markdown.matchAll(/(?:\]\(|href=")(https:\/\/[^)"\s]+)/g)) if (isDownload(match[1])) found.add(match[1]);
  return [...found];
}

async function resolves(url) {
  const attempt = async (method) => {
    const response = await fetch(url, { method, redirect: 'follow', headers: method === 'GET' ? { Range: 'bytes=0-0' } : {}, signal: AbortSignal.timeout(30_000) });
    if (method === 'GET') await response.body?.cancel();
    return response.status;
  };
  let status = await attempt('HEAD').catch(() => 0);
  if (status === 0 || status === 403 || status === 405) status = await attempt('GET').catch(() => 0);
  return status;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const links = new Map();
  for (const file of files) for (const url of downloadLinks(readFileSync(path.join(root, file), 'utf8'))) links.set(url, [...(links.get(url) ?? []), file]);
  const failures = [];
  await Promise.all([...links].map(async ([url, where]) => {
    const status = await resolves(url);
    const ok = status >= 200 && status < 300;
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${status || 'no answer'}  ${url}`);
    if (!ok) failures.push(`${url} (${status || 'no answer'}), linked from ${where.join(', ')}`);
  }));
  if (failures.length) {
    console.error(`\n${failures.length} download link(s) do not resolve:\n${failures.map((f) => `  ${f}`).join('\n')}\nFix the link or publish the asset before sharing the README.`);
    process.exitCode = 1;
  } else console.log(`\nAll ${links.size} download links resolve.`);
}
