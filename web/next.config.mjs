import { PHASE_DEVELOPMENT_SERVER, PHASE_PRODUCTION_BUILD } from 'next/constants.js';
import { securityHeaders } from './security-headers.mjs';
import { assertUpdateManifest, downloadRedirects } from './static-downloads.mjs';

/** @type {(phase: string) => import('next').NextConfig} */
const nextConfig = (phase) => ({
  reactStrictMode: true,
  poweredByHeader: false,
  devIndicators: false,
  distDir: process.env.NOYCE_NEXT_DIST_DIR || '.next',
  async redirects() {
    return [
      // Gnomcode is now Noyce: every path on the old host, downloads included, moves to noyce.dev.
      {
        source: "/:path*",
        has: [{ type: "host", value: "gnomcode.vercel.app" }],
        destination: "https://noyce.dev/:path*",
        permanent: true,
      },
      { source: "/docs/proof", destination: "/docs/pull-requests", permanent: true },
      { source: "/pricing", destination: "/docs/getting-started", permanent: true },
      // One app address. The old names stay as permanent redirects because installed phones, home-screen
      // apps, notifications and bookmarks still open them.
      { source: "/app", destination: "/console", permanent: true },
      { source: "/app/:path*", destination: "/console", permanent: true },
      { source: "/remote", destination: "/console", permanent: true },
      { source: "/remote/:path*", destination: "/console", permanent: true },
      { source: "/settings", destination: "/console#settings", permanent: true },
      // Installers and archives are on the GitHub release; no request runs code to be sent there.
      ...downloadRedirects(),
    ];
  },
  // Every fixed response header (security-headers.mjs). The site has no middleware: it would run on
  // every request, and these are the same for everybody.
  async headers() {
    return securityHeaders(process.env, phase === PHASE_DEVELOPMENT_SERVER);
  },
  async rewrites() {
    return [
      {
        source: "/win",
        destination: "/downloads/install.ps1",
      },
      {
        source: "/sh",
        destination: "/downloads/install.sh",
      },
      {
        // The model price list a daily GitHub Action publishes.
        source: "/prices.json",
        destination: "https://raw.githubusercontent.com/NoyceDev/prices/main/prices.json",
      },
      {
        source: "/install.sh",
        destination: "/downloads/install.sh",
      },
    ];
  },
});

export default (phase) => {
  // Every installed Noyce asks the production site for updates: it is never built without the signed manifest.
  if (phase === PHASE_PRODUCTION_BUILD && process.env.VERCEL_ENV === 'production') assertUpdateManifest();
  return nextConfig(phase);
};
