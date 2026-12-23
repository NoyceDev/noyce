import Link from "next/link";
import branding from "../branding.json";
import { BrandMark } from "./BrandMark";

const NAME = branding.productName;

/** Footer for every marketing page: where to go, and the small print. The guides are all listed on /docs. */
export default function SiteFooter() {
  return <footer className="pm-footer">
    <div className="pm-width pm-footer-main">
      <Link className="pm-brand" href="/"><BrandMark /><span>{NAME}</span></Link>
      <nav aria-label="Footer">
        <Link href="/downloads">Download</Link>
        <Link href="/docs">Docs</Link>
        <Link href="/changelog">Changelog</Link>
        <Link href="/docs/alternatives">Compare</Link>
        <Link href="/console">Web app</Link>
        <a href={branding.sourceRepository} rel="noopener">GitHub</a>
        <a href="https://discord.gg/PbGx9hz766" rel="noopener">Discord</a>
      </nav>
    </div>
    <div className="pm-width pm-footer-small">
      <p>{branding.description}.</p>
      <p><span>© 2026 {NAME}</span><Link href="/privacy">Privacy</Link><Link href="/terms">Terms</Link></p>
    </div>
  </footer>;
}
