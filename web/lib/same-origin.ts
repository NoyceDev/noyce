/**
 * First line of every API handler that changes state. A browser must come from this site; native
 * callers (the desktop, the phone app) send no Origin or carry a bearer token. Answers with the
 * refusal, or `null` when the request may go on. `test/api-routes.test.mjs` fails for a handler
 * without it.
 */
export function crossOrigin(request: Request): Response | null {
  const origin = request.headers.get('origin');
  if (!origin) return null;
  // A local server names itself localhost whatever address it was reached at, so the Host header,
  // which a page cannot set, counts as this site too.
  const here = new URL(request.url);
  if ([here.host, request.headers.get('host')].some((host) => host && origin === `${here.protocol}//${host}`)) return null;
  if (request.headers.get('authorization')?.startsWith('Bearer ')) return null;
  return Response.json({ error: 'Cross-origin requests are not allowed.' }, { status: 403 });
}
