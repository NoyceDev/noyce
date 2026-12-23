# Supabase schema

SQL for the optional Noyce account: the device directory behind account-wide Remote, desktop summaries and push subscriptions, the usage-history backup, and account deletion. Noyce works without any of it.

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

Every table uses row-level security so an account sees only its own rows. Optional read-only check that RLS is on:

```sql
select tablename, rowsecurity
from pg_tables
where schemaname = 'public'
  and tablename in ('spawnt_desktops', 'spawnt_device_requests');
```

The files under `tests/` are for a disposable test database, not the production SQL Editor.
