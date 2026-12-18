import Link from "next/link";
import branding from "../branding.json";
import { BrandMark } from "./BrandMark";

const NAME = branding.productName;

/** Footer for every marketing page. */
export default function SiteFooter() {
  return <footer className="pm-footer">
    <div className="pm-width pm-footer-grid">
      <div className="pm-footer-intro">
        <Link className="pm-brand" href="/"><BrandMark /><span>{NAME}</span></Link>
        <p>{branding.description}.</p>
      </div>
      <nav aria-label="Product"><h2>Product</h2><Link href="/downloads">Download</Link><Link href="/#demo">Live demo</Link><Link href="/changelog">Changelog</Link><Link href="/console">Open the web app</Link><Link href="/docs/alternatives">Alternatives</Link></nav>
      <nav aria-label="Resources"><h2>Resources</h2><Link href="/docs">Documentation</Link><Link href="/docs/getting-started">Get started</Link><Link href="/docs/supported-agents">Supported agents</Link><Link href="/docs/switch-when-limit-reached">When a limit runs out</Link><Link href="/docs/approve-from-phone">Approve from your phone</Link><Link href="/docs/agentic-development-environment">Agentic development environments</Link><a href={branding.sourceRepository} rel="noopener">GitHub</a><a href="https://discord.gg/PbGx9hz766" rel="noopener">Discord</a></nav>
      <nav aria-label="Company"><h2>Legal</h2><Link href="/privacy">Privacy</Link><Link href="/terms">Terms</Link><Link href="/auth">Account</Link></nav>
    </div>
    <div className="pm-width pm-footer-bottom"><span>© 2026 {NAME}. Open source under Apache-2.0.</span><span>No telemetry. Your code stays on your machine.</span></div>
  </footer>;
}
