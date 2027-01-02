// Security and crawling policy of the site: fixed response headers per path. `next.config.mjs` hands
// them to Next, so the host sets them from its routing table and no request runs code for them.
// They used to be set by a middleware, which ran on every page, prefetch, redirect and API request.

const LOOPBACK_ORIGIN = /^(?:http|ws):\/\/(?:127\.0\.0\.1|localhost|\[::1\]):\d{2,5}$/;

/**
 * Test-only: loopback services the Remote harness (scripts/remote-harness) runs next to a local
 * production build. Never honored on Vercel, and anything that is not a loopback http or ws origin
 * is dropped. The headers are fixed when the site is built, so the variable must be set for
 * `next build` (the harness sets it for both the build and the server).
 */
export function testConnectSources(env) {
  if (env.VERCEL) return "";
  return (env.REMOTE_TEST_CONNECT_SRC ?? "").split(/\s+/).filter((origin) => LOOPBACK_ORIGIN.test(origin)).join(" ");
}

/** What the app and website may load. Inline scripts are needed by Next.js and the theme bootstrap. */
export function contentSecurityPolicy({ dev, secure, testConnectSrc }) {
  const supabase = "https://*.supabase.co wss://*.supabase.co";
  const relay = "wss://relay.noyce.dev";
  return [
    "default-src 'self'",
    `script-src 'self' 'unsafe-inline'${dev ? " 'unsafe-eval'" : ""}`,
    "style-src 'self' 'unsafe-inline'",
    "img-src 'self' data: blob: https:",
    "font-src 'self' data:",
    `connect-src 'self' ${supabase} ${relay}${dev ? " ws://localhost:* http://localhost:*" : ""}${testConnectSrc ? ` ${testConnectSrc}` : ""}`,
    "media-src 'self' blob:",
    "worker-src 'self' blob:",
    "manifest-src 'self'",
    "object-src 'none'",
    "base-uri 'self'",
    "form-action 'self' https://*.supabase.co",
    // The landing page embeds /demo from the same origin; nothing else may frame the site.
    "frame-ancestors 'self'",
    "frame-src 'self'",
    ...(secure ? ["upgrade-insecure-requests"] : []),
  ].join("; ");
}

/** Pages, redirects and the API. Build assets and static files are skipped. */
export const EVERY_PAGE = "/((?!_next/static|_next/image|favicon.ico|icons/|fonts/|vendor/|agents/|downloads/).*)";
/** The signed-in app and its helpers are not for search results or caches. */
export const PRIVATE = "/:area(console|auth|demo|api|join)/:path*";
/** Addresses that carry a secret: an invitation, and the code a sign-in comes back with. */
export const NO_REFERRER = ["/join", "/api/oauth/:provider/callback"];

/**
 * The `headers()` of the Next config. A later rule wins over an earlier one for the same header.
 * `dev` is `next dev`. A Vercel deployment is always served over https; a local build is not.
 */
export function securityHeaders(env, dev) {
  const secure = Boolean(env.VERCEL) && !dev;
  const list = (headers) => Object.entries(headers).map(([key, value]) => ({ key, value }));
  return [
    {
      source: EVERY_PAGE,
      headers: list({
        "Content-Security-Policy": contentSecurityPolicy({ dev, secure, testConnectSrc: testConnectSources(env) }),
        "X-Content-Type-Options": "nosniff",
        "X-Frame-Options": "SAMEORIGIN",
        "Referrer-Policy": "strict-origin-when-cross-origin",
        "X-DNS-Prefetch-Control": "off",
        "Permissions-Policy": "camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()",
        ...(secure ? { "Strict-Transport-Security": "max-age=63072000; includeSubDomains; preload" } : {}),
      }),
    },
    { source: PRIVATE, headers: list({ "X-Robots-Tag": "noindex, nofollow, noarchive", "Cache-Control": "no-store" }) },
    ...NO_REFERRER.map((source) => ({ source, headers: list({ "Referrer-Policy": "no-referrer" }) })),
    // The worker that draws an agent's diagrams may reach nothing.
    { source: "/vendor/mermaid-worker.js", headers: list({ "Content-Security-Policy": "default-src 'none'" }) },
  ];
}
