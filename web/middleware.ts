import { NextResponse, type NextRequest } from "next/server";

// Security and crawling policy for every request. Pages stay static; nothing here reads a body.

const isDev = process.env.NODE_ENV !== "production";

/**
 * Test-only: loopback services the Remote harness (scripts/remote-harness) runs next to a
 * production build. Unset in every deployment; anything that is not a loopback http or ws origin is ignored.
 */
const LOOPBACK_ORIGIN = /^(?:http|ws):\/\/(?:127\.0\.0\.1|localhost|\[::1\]):\d{2,5}$/;
const testConnectSrc = (process.env.REMOTE_TEST_CONNECT_SRC ?? "").split(/\s+/).filter((origin) => LOOPBACK_ORIGIN.test(origin)).join(" ");

/** What the app and website may load. Inline scripts are needed by Next.js and the theme bootstrap. */
function contentSecurityPolicy(secure: boolean): string {
  const supabase = "https://*.supabase.co wss://*.supabase.co";
  const relay = "wss://relay.noyce.dev";
  return [
    "default-src 'self'",
    `script-src 'self' 'unsafe-inline'${isDev ? " 'unsafe-eval'" : ""}`,
    "style-src 'self' 'unsafe-inline'",
    "img-src 'self' data: blob: https:",
    "font-src 'self' data:",
    `connect-src 'self' ${supabase} ${relay}${isDev ? " ws://localhost:* http://localhost:*" : ""}${testConnectSrc ? ` ${testConnectSrc}` : ""}`,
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

/** The signed-in app and its helpers are not for search results or caches. */
const PRIVATE = /^\/(console|auth|demo|api)(\/|$)/;


export function middleware(request: NextRequest) {
  const { pathname } = request.nextUrl;

  // The push endpoints change state. Browsers must come from this site; native callers use a bearer token.
  if (pathname.startsWith("/api/") && !["GET", "HEAD", "OPTIONS"].includes(request.method)) {
    const origin = request.headers.get("origin");
    const bearer = request.headers.get("authorization")?.startsWith("Bearer ");
    if (origin && origin !== request.nextUrl.origin && !bearer) {
      return NextResponse.json({ error: "Cross-origin requests are not allowed." }, { status: 403 });
    }
  }

  const secure = request.nextUrl.protocol === "https:";
  const response = NextResponse.next();
  response.headers.set("Content-Security-Policy", contentSecurityPolicy(secure));
  response.headers.set("X-Content-Type-Options", "nosniff");
  response.headers.set("X-Frame-Options", "SAMEORIGIN");
  response.headers.set("Referrer-Policy", "strict-origin-when-cross-origin");
  response.headers.set("X-DNS-Prefetch-Control", "off");
  response.headers.set("Permissions-Policy", "camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()");
  if (secure && !isDev) response.headers.set("Strict-Transport-Security", "max-age=63072000; includeSubDomains; preload");
  if (PRIVATE.test(pathname)) {
    response.headers.set("X-Robots-Tag", "noindex, nofollow, noarchive");
    response.headers.set("Cache-Control", "no-store");
  }
  return response;
}

export const config = {
  // Skip build assets and static files; pages, redirects and the API pass through.
  matcher: ["/((?!_next/static|_next/image|favicon.ico|icons/|fonts/|vendor/|agents/|downloads/).*)"],
};
