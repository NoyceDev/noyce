import Link from "next/link";

export const metadata = {title: "Page not found", robots: {index: false, follow: false}};

export default function NotFound() {
  return <section className="pm-page pm-not-found pm-width">
    <p className="pm-kicker">404</p>
    <h1>This page isn&rsquo;t here.</h1>
    <p>It may have moved, or the link may be wrong. These will get you back on track.</p>
    <nav aria-label="Page recovery">
      <Link className="pm-btn pm-btn-primary pm-btn-lg" href="/">Go to the homepage</Link>
      <Link className="pm-btn pm-btn-ghost pm-btn-lg" href="/docs">Documentation</Link>
      <Link className="pm-btn pm-btn-ghost pm-btn-lg" href="/downloads">Downloads</Link>
    </nav>
  </section>;
}
