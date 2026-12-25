// Export and delete for the signed-in account (Settings > Account on the website and phone).
// The export reads only what row-level security lets this user read; deletion runs on the server.
import { supabase } from '../../lib/supabase';
import { disableDeviceNotifications } from '../../lib/notifications';
import { forgetAllDevices } from '../../lib/remote-device';
import { clearOutbox } from './outbox';
import { clearAllOfflineHistory } from './offline-history';

const PAGE = 1000;
/** A table that was never created holds nothing to export. */
const MISSING = new Set(['42P01', 'PGRST205']);

/** Every row of one account table, a page at a time in primary-key order. */
async function rows(table: string, owner: string, columns: string, order: string[]): Promise<unknown[]> {
  const all: unknown[] = [];
  for (let from = 0; ; from += PAGE) {
    let query = supabase.from(table).select(columns).eq('user_id', owner);
    for (const column of order) query = query.order(column);
    const { data, error } = await query.range(from, from + PAGE - 1);
    if (error) {
      if (MISSING.has(error.code)) return all;
      throw new Error(`could not read ${table}`);
    }
    all.push(...(data || []));
    if (!data || data.length < PAGE) return all;
  }
}

/** Everything the account holds about the signed-in user, as one JSON document. */
export async function exportAccountData(now = new Date()): Promise<string> {
  const { data, error } = await supabase.auth.getUser();
  if (error || !data.user) throw new Error('your sign-in has ended; sign in again');
  const user = data.user;
  const id = user.id;
  const [desktops, devices, sessions, usage, push, deliveries, syncHosts, syncItems, jakeDevices, jakeState, jakeKeys, jakeItems, jakeInbox, jakeClosed, lost] = await Promise.all([
    rows('spawnt_desktops', id, '*', ['id']),
    rows('spawnt_device_requests', id, '*', ['desktop_id', 'id']),
    rows('gnomcode_session_meta', id, '*', ['session_id']),
    rows('gnomcode_usage_record', id, '*', ['dedup_key']),
    // The browser's push encryption keys are left out: they only matter to the push service.
    rows('gnomcode_push_subscription', id, 'endpoint,updated_at', ['endpoint']),
    rows('gnomcode_push_delivery', id, 'event_id,created_at', ['event_id']),
    rows('noyce_credential_hosts', id, '*', ['id']),
    // Envelopes are ciphertext only your hosts can open.
    rows('noyce_credential_items', id, '*', ['item']),
    // Jake: the devices that may read him, and what he knows as ciphertext only they can open.
    rows('noyce_jake_devices', id, '*', ['id']),
    rows('noyce_jake_holder', id, '*', ['user_id']),
    rows('noyce_jake_keys', id, '*', ['generation', 'recipient']),
    rows('noyce_jake_items', id, '*', ['name']),
    rows('noyce_jake_inbox', id, '*', ['id']),
    rows('noyce_jake_closed', id, '*', ['generation']),
    rows('noyce_lost', id, '*', ['user_id']),
  ]);
  return JSON.stringify({
    format: 'noyce-account-export',
    version: 1,
    exported_at: now.toISOString(),
    note: 'Everything your Noyce account holds. Chats, code and history stay on your computer in ~/.noyce and are not part of your account.',
    account: {
      id,
      email: user.email ?? null,
      created_at: user.created_at,
      last_sign_in_at: user.last_sign_in_at ?? null,
      sign_in_methods: (user.identities || []).map((i) => i.provider),
    },
    desktops,
    paired_devices: devices,
    usage_history_backup: { sessions, usage_records: usage },
    notifications: { push_addresses: push, recent_deliveries: deliveries },
    sign_in_sync: { hosts: syncHosts, encrypted_sign_ins: syncItems },
    jake: { devices: jakeDevices, state: jakeState, sealed_keys: jakeKeys, sealed_items: jakeItems, waiting_messages: jakeInbox, sealed_closing_lists: jakeClosed },
    lost_devices: lost,
  }, null, 2);
}

/** Removes Noyce's keys from this browser's storage (display preferences, app lock, drafts, push state). */
export function clearNoyceStorage(stores: Storage[] = [localStorage, sessionStorage]): void {
  for (const store of stores) {
    try {
      const keys: string[] = [];
      for (let i = 0; i < store.length; i++) {
        const key = store.key(i);
        if (key && /^(noyce|gnomcode)/i.test(key)) keys.push(key);
      }
      for (const key of keys) store.removeItem(key);
    } catch { /* storage unavailable */ }
  }
}

export type DeleteResult = { ok: true } | { ok: false; error: string; fallback: boolean };

/** Deletes the account on the server, then clears this device: push, sign-in, paired desktops and storage. */
export async function deleteAccount(email: string): Promise<DeleteResult> {
  const { data: { session } } = await supabase.auth.getSession();
  if (!session) return { ok: false, error: 'Your sign-in has ended. Sign in again, then delete your account.', fallback: false };
  let response: Response;
  try {
    response = await fetch('/api/account/delete', { method: 'POST', signal: AbortSignal.timeout(20000), headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${session.access_token}` }, body: JSON.stringify({ email }) });
  } catch {
    return { ok: false, error: 'Noyce did not answer. Check your connection and try again.', fallback: false };
  }
  if (!response.ok) {
    const body = (await response.json().catch(() => ({}))) as { error?: string; fallback?: string };
    return { ok: false, error: body.error || 'Your account was not deleted. Try again in a moment.', fallback: body.fallback === 'email' };
  }
  // The account copy of the push address is already gone; only this device's registration remains.
  await disableDeviceNotifications({ localOnly: true, timeoutMs: 3000 }).catch(() => false);
  await supabase.auth.signOut({ scope: 'local' }).catch(() => undefined);
  await forgetAllDevices().catch(() => undefined);
  await clearOutbox();
  await clearAllOfflineHistory().catch(() => undefined);
  clearNoyceStorage();
  return { ok: true };
}
