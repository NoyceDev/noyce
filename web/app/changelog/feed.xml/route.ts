import branding from "../../../branding.json";
import { loadReleases } from "../../../lib/changelog";

export const dynamic = "force-static";

const escape = (text: string) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

// RSS 2.0 feed of the release notes, linked from every page's <head>.
export function GET() {
  const items = loadReleases().map(release => {
    const link = `${branding.baseUrl}/changelog#v${release.version}`;
    const body = release.groups.map(g => `${g.title ? `<h3>${escape(g.title)}</h3>` : ""}<ul>${g.items.map(i => `<li>${escape(i)}</li>`).join("")}</ul>`).join("");
    const date = /^\d{4}-\d{2}-\d{2}$/.test(release.date) ? `<pubDate>${new Date(`${release.date}T00:00:00Z`).toUTCString()}</pubDate>` : "";
    return `<item><title>Noyce ${release.version}</title><link>${link}</link><guid isPermaLink="false">noyce-${release.version}</guid>${date}<description>${escape(body)}</description></item>`;
  }).join("");
  const xml = `<?xml version="1.0" encoding="UTF-8"?><rss version="2.0"><channel><title>Noyce changelog</title><link>${branding.baseUrl}/changelog</link><description>What changed in each Noyce release.</description><language>en</language>${items}</channel></rss>`;
  return new Response(xml, { headers: { "Content-Type": "application/rss+xml; charset=utf-8" } });
}
