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
export const EPOCH_RETENTION_MS = 24 * 60 * 60 * 1000;
export const LEASE_PATH = /^\/lease\/([a-f0-9]{64})$/;
const HOLDER = /^[A-Za-z0-9_-]{8,64}$/;
const MAX_LABEL = 512;
export const MAX_BODY = 2048;

function view(lease, now, epoch = 0) {
  if (!lease) return { holder: null, label: null, expires_in: 0, previous: null, epoch };
  return {
    holder: lease.holder,
    label: lease.label,
    expires_in: Math.max(0, lease.expires - now),
    previous: lease.previous ?? null,
    epoch,
  };
}

/**
 * Applies one request to the stored lease. Returns `{ status, body, next }`, where `next` is the
 * lease to store (`null` deletes it, `undefined` leaves it alone).
 */
export function applyLease(current, request, now) {
  const prevEpoch = Number.isInteger(current?.epoch) ? current.epoch : 0;
  const lease = current && current.holder && current.expires > now ? current : null;
  const { action, holder } = request ?? {};
  const rawEpoch = request?.epoch;
  let reqEpoch;
  if (rawEpoch !== undefined && rawEpoch !== null) {
    if (!Number.isInteger(rawEpoch) || rawEpoch < 0) {
      return { status: 400, body: { error: 'bad_epoch' }, next: undefined };
    }
    reqEpoch = rawEpoch;
  }
  const label = typeof request?.label === 'string' ? request.label.slice(0, MAX_LABEL) : '';
  if (action === 'read') return { status: 200, body: view(lease, now, prevEpoch), next: undefined };
  if (typeof holder !== 'string' || !HOLDER.test(holder)) {
    return { status: 400, body: { error: 'bad_holder' }, next: undefined };
  }
  switch (action) {
    case 'renew': {
      if (reqEpoch !== undefined && reqEpoch < prevEpoch) {
        const next = lease && lease.previous === holder ? { ...lease, previous: null } : undefined;
        return { status: 409, body: { ...view(next ?? lease, now, prevEpoch), stale_epoch: true }, next };
      }
      if (lease && lease.holder !== holder) {
        // The computer that was taken over has now heard it; the new holder can start.
        const next = lease.previous === holder ? { ...lease, previous: null } : undefined;
        return { status: 409, body: view(next ?? lease, now, prevEpoch), next };
      }
      const nextEpoch = lease && lease.holder === holder
        ? Math.max(prevEpoch, reqEpoch ?? 0, 1)
        : (prevEpoch > 0 ? Math.max(prevEpoch, reqEpoch ?? 0) + 1 : Math.max(reqEpoch ?? 0, 1));
      const next = {
        holder,
        label,
        expires: now + TTL_MS,
        previous: lease?.previous ?? null,
        epoch: nextEpoch,
        updatedAt: now,
      };
      return { status: 200, body: view(next, now, nextEpoch), next };
    }
    case 'take': {
      const previous = lease && lease.holder !== holder ? lease.holder : lease?.previous ?? null;
      const nextEpoch = Math.max(prevEpoch, reqEpoch ?? 0) + 1;
      const next = {
        holder,
        label,
        expires: now + TTL_MS,
        previous,
        epoch: nextEpoch,
        updatedAt: now,
      };
      return { status: 200, body: view(next, now, nextEpoch), next };
    }
    case 'release': {
      if (lease && lease.holder === holder) {
        const next = { holder: null, label: null, expires: 0, previous: null, epoch: prevEpoch, updatedAt: now };
        return { status: 200, body: view(null, now, prevEpoch), next };
      }
      return { status: 200, body: view(lease, now, prevEpoch), next: undefined };
    }
    default:
      return { status: 400, body: { error: 'bad_action' }, next: undefined };
  }
}
