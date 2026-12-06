/**
 * Bot leases: which one computer runs a chat bot (Discord) at a time.
 *
 * The key is an HMAC of the bot token made on the desktop, so only someone holding the token can
 * find or change a lease, and the relay never sees the token, the bot's ID or the computer's name
 * (the label is sealed with a key also derived from the token). A lease lasts TTL_MS unless its
 * holder renews it.
 *
 * Actions:
 *   read    -> the current lease
 *   renew   -> keep or claim a free lease; refused (409) when another computer holds it
 *   take    -> hand the lease to this computer; the previous holder learns it lost on its next renew
 *   release -> give up a lease this computer holds
 */

export const TTL_MS = 60_000;
export const LEASE_PATH = /^\/lease\/([a-f0-9]{64})$/;
const HOLDER = /^[A-Za-z0-9_-]{8,64}$/;
const MAX_LABEL = 512;
export const MAX_BODY = 2048;

function view(lease, now) {
  if (!lease) return { holder: null, label: null, expires_in: 0, previous: null };
  return {
    holder: lease.holder,
    label: lease.label,
    expires_in: Math.max(0, lease.expires - now),
    previous: lease.previous ?? null,
  };
}

/**
 * Applies one request to the stored lease. Returns `{ status, body, next }`, where `next` is the
 * lease to store (`null` deletes it, `undefined` leaves it alone).
 */
export function applyLease(current, request, now) {
  const lease = current && current.expires > now ? current : null;
  const { action, holder } = request ?? {};
  const label = typeof request?.label === 'string' ? request.label.slice(0, MAX_LABEL) : '';
  if (action === 'read') return { status: 200, body: view(lease, now), next: undefined };
  if (typeof holder !== 'string' || !HOLDER.test(holder)) {
    return { status: 400, body: { error: 'bad_holder' }, next: undefined };
  }
  switch (action) {
    case 'renew': {
      if (lease && lease.holder !== holder) {
        // The computer that was taken over has now heard it; the new holder can start.
        const next = lease.previous === holder ? { ...lease, previous: null } : undefined;
        return { status: 409, body: view(next ?? lease, now), next };
      }
      const next = { holder, label, expires: now + TTL_MS, previous: lease?.previous ?? null };
      return { status: 200, body: view(next, now), next };
    }
    case 'take': {
      const previous = lease && lease.holder !== holder ? lease.holder : lease?.previous ?? null;
      const next = { holder, label, expires: now + TTL_MS, previous };
      return { status: 200, body: view(next, now), next };
    }
    case 'release': {
      if (lease && lease.holder === holder) return { status: 200, body: view(null, now), next: null };
      return { status: 200, body: view(lease, now), next: undefined };
    }
    default:
      return { status: 400, body: { error: 'bad_action' }, next: undefined };
  }
}
