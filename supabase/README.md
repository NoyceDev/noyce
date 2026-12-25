# Supabase schema

SQL for the optional Noyce account: the device directory behind account-wide Remote, desktop summaries and push subscriptions, the usage-history backup, sign-in sync, sealed storage for Jake (not in use yet), and account deletion. Noyce works without any of it.

Apply the files in `migrations/` once each, in filename order, in the project's SQL Editor (or with the Supabase CLI). `20261101160844_account_wide_remote_access.sql` is standalone and repeat-safe, and supports a fresh database or one that already has the earlier device directory.

| Migration | Adds |
| :--- | :--- |
| `20261101152752_account_devices.sql` | Desktop and device directory (discovery and revocation metadata only; pinned keys on the desktop authorize Remote). |
| `20261101160844_account_wide_remote_access.sql` | `remote_enabled` (default `false`), account-owner RLS and authenticated grants. It does not enable Remote on existing native links; each native app asks for the account-access confirmation once. |
| `20261106152914_desktop_snapshots_and_notifications.sql` | Opt-in usage metadata snapshots per desktop and push subscription and delivery tables. Never conversation content, paths or credentials. |
| `20261204120000_usage_history_backup.sql` | Opt-in usage backup tables (usage figures only; no chat text, titles or paths). |
| `20261204120100_delete_my_account.sql` | The function behind Settings > Account > Delete my account. Apply after the usage backup migration. |
| `20261215120000_desktop_accepting.sql` | `accepting` on desktops: whether that desktop's own Remote switch lets phones in now, so a phone can say Remote is off there. |
| `20261218120000_credential_sync.sql` | Sign-in sync between a person's own Noyce hosts: public keys, version numbers and ciphertext only. Apply after the account-wide access and delete-my-account migrations. |
| `20261225180000_jake_in_the_account.sql` | Storage for Jake: devices and their public keys, his key sealed for each device, which computer runs him, sealed items and waiting messages. Files are never stored. Public keys, counters and ciphertext only. No released Noyce uses it yet. Its header says what a signed-in device that was not approved could still do. Apply last: it replaces `delete_my_account()`. |
| `20261225210000_jake_devices.sql` | Jake, letting a device in: the keyed hashes a waiting device and the one that answers it leave (never the code), the sealed list of approved devices, the closing list of each key that ended (`noyce_jake_closed`), a proof of the current key that every write of Jake's asks for, letting a device in and removing one in one call each, and starting over. A signed-in device writes none of his tables directly. Apply after `20261225180000_jake_in_the_account.sql`. No released Noyce uses it yet. |
| `20261226010000_jake_home.sql` | Which computer has Jake: the time it was last heard of, by the database's clock, and the functions to ask, take, renew and give back, to write several items as one, and to take a waiting message once. No new table, and nothing new that can be read. Apply after `20261225210000_jake_devices.sql`. |
| `20261226020000_lost_device.sql` | I lost a device: `noyce_lost_device()` ends every sign-in of the account but the one that asks and takes every device off Remote; `noyce_session_live()` makes every rule and every `security definer` function refuse a token whose sign-in was ended, also while the token still holds; `noyce_lost` remembers that it happened, so computers ask before they let a device in. Apply last, after every file before it: its rules cover the tables that are there when it runs. A new table or function after it has to ask `noyce_session_live()` itself; `tests/lost_device.test.mjs` fails for one that does not. When you run an older file again, run this one again after it: the older ones put functions back that do not ask. |

Every table uses row-level security so an account sees only its own rows, and only while the sign-in that asks still exists. Optional read-only check that RLS is on:

```sql
select tablename, rowsecurity
from pg_tables
where schemaname = 'public'
  and tablename in ('spawnt_desktops', 'spawnt_device_requests');
```

The files under `tests/` are for a disposable test database, not the production SQL Editor. `jake_account.test.mjs` and `jake_home.test.mjs` each start their own Postgres in Docker, apply every migration, run their checks with several connections at once, and remove the container again:

```sh
node --test supabase/tests/jake_account.test.mjs supabase/tests/jake_home.test.mjs
```

`lost_device.test.mjs` does the same with the real sign-in service (GoTrue) and PostgREST in front, so that signing in, renewing a sign-in and every request are the real ones:

```sh
node --test supabase/tests/lost_device.test.mjs
```
