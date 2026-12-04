import { pageMetadata, buildSoftwareAppJsonLd } from "../../lib/seo";
import Link from "next/link";
import packageInfo from "../../package.json";
import { PlatformDownloads } from "./PlatformDownloads";

export const metadata = pageMetadata("/downloads", `Download Gnomcode v${packageInfo.version}`, "Download Gnomcode for Windows, macOS, Linux and Android: desktop app, CLI archives, .deb and the Android APK, with SHA-256 checksums for every file.");

export default function DownloadsPage() {
  return (
    <>
    <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(buildSoftwareAppJsonLd()).replace(/</g, "\\u003c") }} />
    <div className="sp-console-shell sp-downloads-page mx-auto max-w-7xl px-6 py-16 font-sans">
      <header className="sp-downloads-header">
        <div>
          <h1>Download gnomcode</h1>
          <p>Run, review and switch supported AI coding agents in one local workspace. Release builds are available for Windows, macOS, Linux and Android.</p>
        </div>
        <span className="sp-download-release">Gnomcode v{packageInfo.version}</span>
      </header>

      <PlatformDownloads />
      <p className="sp-download-terms">By downloading, you agree to the <Link href="/terms">Terms of Service</Link>. Read our <Link href="/privacy">Privacy notice</Link>.</p>

      <section className="sp-download-help" aria-label="Release verification">
        <div>
          <h2>Verify the release</h2>
          <p>Check the versioned SHA-256 manifest and release notes before installing. Windows installers are unsigned and macOS apps are unnotarized. Windows automatic updates install only installers whose Ed25519 signature matches the key built into Gnomcode.</p>
        </div>
        <Link href="/docs/getting-started">Read installation guide <span aria-hidden="true">→</span></Link>
      </section>
    </div>
    </>
  );
}
