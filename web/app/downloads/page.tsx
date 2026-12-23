import { pageMetadata, buildSoftwareAppJsonLd } from "../../lib/seo";
import Link from "next/link";
import packageInfo from "../../package.json";
import { PlatformDownloads } from "./PlatformDownloads";
import branding from "../../branding.json";

export const metadata = pageMetadata("/downloads", `Download Noyce v${packageInfo.version}`, "Download Noyce for Windows, macOS, Linux and Android: desktop app, CLI archives, .deb and the Android APK, with SHA-256 checksums for every file.");

export default function DownloadsPage() {
  return (
    <>
    <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(buildSoftwareAppJsonLd()).replace(/</g, "\\u003c") }} />
    <div className="pm-page pm-downloads-page pm-width">
      <header className="pm-downloads-head"><h1>Download {branding.productName}</h1></header>
      <PlatformDownloads />
      <p className="sp-download-terms">Version {packageInfo.version}. By downloading, you agree to the <Link href="/terms">Terms of Service</Link>. Read our <Link href="/privacy">Privacy notice</Link>.</p>
    </div>
    </>
  );
}
