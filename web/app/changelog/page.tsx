import Link from "next/link";
import branding from "../../branding.json";
import { pageMetadata } from "../../lib/seo";
import { loadReleases } from "../../lib/changelog";

export const metadata = pageMetadata(
  "/changelog",
  "Noyce Changelog: What's New in Each Release",
  "Noyce release notes: new features, fixes and platform changes in every version of the Agentic Development Environment.",
);

export default function ChangelogPage() {
  const releases = loadReleases();
  const schema = {
    "@context": "https://schema.org",
    "@type": "ItemList",
    "name": "Noyce release notes",
    "itemListElement": releases.map((r, index) => ({
      "@type": "ListItem",
      "position": index + 1,
      "name": `Noyce ${r.version}`,
      "url": `${branding.baseUrl}/changelog#v${r.version}`,
    })),
  };
  return (
    <div className="pm-page pm-doc pm-changelog pm-width">
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(schema).replace(/</g, "\\u003c") }} />
      <article className="pm-prose">
        <header className="pm-doc-header">
          <h1>Changelog</h1>
          <p>What changed in each Noyce release. Downloads and checksums for the current version are on the <Link href="/downloads">downloads page</Link>; every build is also on <a href="https://github.com/mwahaj36/gnomcode/releases">GitHub Releases</a>.</p>
        </header>
        {releases.length === 0 && <p>Release notes are on <a href="https://github.com/mwahaj36/gnomcode/releases">GitHub Releases</a>.</p>}
        {releases.map(r => (
          <section key={r.version} id={`v${r.version}`}>
            <h2><span className="pm-version">{r.version}</span>{r.date && <time dateTime={r.date}>{r.date}</time>}</h2>
            {r.groups.map((g, i) => (
              <div key={i}>
                {g.title && <h3>{g.title}</h3>}
                <ul>{g.items.map((item, j) => <li key={j}>{item}</li>)}</ul>
              </div>
            ))}
          </section>
        ))}
      </article>
    </div>
  );
}
