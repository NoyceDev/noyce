// When the public pages were last reviewed against the product. Update it with each release that
// changes what they describe: search engines and answer engines read it as freshness.
export const SITE_UPDATED = "2026-12-04";

/** The date a page shows as last updated: its own `updated`, else the site review date, never before it was published. */
export function lastUpdated(updated?: string, published?: string): string {
  const date = updated ?? SITE_UPDATED;
  return published && published > date ? published : date;
}

/** {@link lastUpdated} read from a page's source, the way the sitemap dates each page. */
export function lastUpdatedIn(source: string): string {
  const prop = (name: string) => new RegExp(`\\b${name}="(\\d{4}-\\d{2}-\\d{2})"`).exec(source)?.[1];
  return lastUpdated(prop("updated"), prop("published"));
}
