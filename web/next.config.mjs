/** @type {import('next').NextConfig} */
const nextConfig = {
  reactStrictMode: true,
  poweredByHeader: false,
  devIndicators: false,
  distDir: process.env.GNOMCODE_NEXT_DIST_DIR || '.next',
  async redirects() {
    return [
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
  async rewrites() {
    return [
      {
        source: "/win",
        destination: "/downloads/install.ps1",
      },
      {
        source: "/download",
        destination: "/downloads/Gnomcode-Setup.exe",
      },
      {
        source: "/sh",
        destination: "/downloads/install.sh",
      },
      {
        source: "/install.sh",
        destination: "/downloads/install.sh",
      },
    ];
  },
};

export default nextConfig;
