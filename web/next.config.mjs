/** @type {import('next').NextConfig} */
const nextConfig = {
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
    ];
  },
  // The worker that draws an agent's diagrams may reach nothing (the middleware skips /vendor).
  async headers() {
    return [{ source: "/vendor/mermaid-worker.js", headers: [{ key: "Content-Security-Policy", value: "default-src 'none'" }] }];
  },
  async rewrites() {
    return [
      {
        source: "/win",
        destination: "/downloads/install.ps1",
      },
      {
        source: "/download",
        destination: "/downloads/Noyce-Setup.exe",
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
};

export default nextConfig;
