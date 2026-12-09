const LOOPBACK_ORIGIN = /^(?:http|ws):\/\/(?:127\.0\.0\.1|localhost|\[::1\]):\d{2,5}$/;

/**
 * Test-only: loopback services the Remote harness (scripts/remote-harness) runs next to a local
 * production build. Never honored on Vercel, and anything that is not a loopback http or ws origin
 * is dropped. `middleware.ts` reads the variable per server process (Edge runtime), so it is a
 * runtime setting of the process that serves the site, not a value baked in at build time.
 */
export function testConnectSources(env: Record<string, string | undefined>): string {
  if (env.VERCEL) return "";
  return (env.REMOTE_TEST_CONNECT_SRC ?? "").split(/\s+/).filter((origin) => LOOPBACK_ORIGIN.test(origin)).join(" ");
}
