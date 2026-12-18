// Tells IndexNow search engines (Bing and others; Google ignores it) that the pages in the live sitemap changed.
// Run it after a deploy: node scripts/indexnow.mjs [--dry-run]. --dry-run prints the request and sends nothing.
import { readFileSync } from 'node:fs';

const { baseUrl } = JSON.parse(readFileSync(new URL('../web/branding.json', import.meta.url), 'utf8'));
// Public by design: the engines read it back from web/public/<key>.txt to prove the site sent the request.
const key = '05c82a6cc5721f68ed552e9e4259f1cc';
const sitemap = await (await fetch(`${baseUrl}/sitemap.xml`)).text();
const urlList = [...sitemap.matchAll(/<loc>([^<]+)<\/loc>/g)].map(match => match[1]);
if (!urlList.length) throw new Error('The sitemap lists no pages.');
const payload = { host: new URL(baseUrl).host, key, keyLocation: `${baseUrl}/${key}.txt`, urlList };
if (process.argv.includes('--dry-run')) console.log(JSON.stringify(payload, null, 2));
else {
  const response = await fetch('https://api.indexnow.org/indexnow', { method: 'POST', headers: { 'content-type': 'application/json; charset=utf-8' }, body: JSON.stringify(payload) });
  console.log(response.status);
  if (!response.ok) process.exitCode = 1;
}
