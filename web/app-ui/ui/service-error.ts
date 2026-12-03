// Turns bare transport and HTTP failures into what happened, why, and what to do next.
// Messages the daemon already wrote in full are passed through untouched.

export interface ServiceError {
  text: string;
  /** True when trying again can help: the service was busy, slow, or unreachable. */
  retryable: boolean;
}

const BARE_STATUS: Record<string, number> = {
  unauthorized: 401,
  forbidden: 403,
  'not found': 404,
  'too many requests': 429,
  'internal server error': 500,
  'bad gateway': 502,
  'service unavailable': 503,
  'gateway timeout': 504,
};

function statusOf(err: unknown, message: string): number {
  const status = (err as { status?: unknown } | null)?.status;
  if (typeof status === 'number') return status;
  const parsed = /^request failed \((\d{3})\)/i.exec(message);
  return parsed ? Number(parsed[1]) : 0;
}

export function explainServiceError(err: unknown, service: string, fallback: string): ServiceError {
  const name = (err as { name?: unknown } | null)?.name;
  if (name === 'TimeoutError' || name === 'AbortError') {
    return { text: `${service} did not answer in time. The network may be slow or the service busy. Try again in a moment.`, retryable: true };
  }
  const message = err instanceof Error ? err.message.trim() : typeof err === 'string' ? err.trim() : '';
  const status = statusOf(err, message);
  if (!status && (err instanceof TypeError || /failed to fetch|networkerror|load failed/i.test(message))) {
    return { text: 'Could not reach the Gnomcode background service. It may have stopped or restarted. Try again, or restart Gnomcode.', retryable: true };
  }
  if (!message) return { text: fallback, retryable: false };
  const bare = /^request failed \(\d{3}\)\.?$/i.test(message) || message.replace(/\.$/, '').toLowerCase() in BARE_STATUS;
  const code = status || BARE_STATUS[message.replace(/\.$/, '').toLowerCase()] || 0;
  if (!bare) return { text: message, retryable: code >= 500 };
  if (code === 401) return { text: `${service} did not accept the saved credentials. The token may have been revoked or expired. Paste a fresh token and save it again.`, retryable: false };
  if (code === 403) return { text: `${service} refused this request. The token is missing a permission it needs. Check the token's scopes, then try again.`, retryable: false };
  if (code === 404) return { text: `${service} could not find what Gnomcode asked for. Gnomcode's background service may be out of date, or the address in these settings is wrong. Check the address, or restart Gnomcode.`, retryable: false };
  if (code === 429) return { text: `${service} is limiting requests because too many were sent in a short time. Wait a minute, then try again.`, retryable: true };
  if (code >= 500) return { text: `${service} or Gnomcode's background service hit a problem (HTTP ${code}). This is usually temporary. Try again, and restart Gnomcode if it keeps happening.`, retryable: true };
  return { text: fallback, retryable: false };
}
