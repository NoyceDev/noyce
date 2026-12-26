// The containers the tests of Jake's account start, each named by its digest, so every run on
// every machine uses the same bytes. All are the ones a Supabase project runs, from GitHub's own
// store: Amazon's has a limit that all of GitHub's runners share.
// To move to a newer one: pull it, read its digest (docker images --digests) and change it here.

/** Postgres as Supabase ships it, with its roles and auth schema. About 1.7 GB unpacked. */
export const POSTGRES = 'ghcr.io/supabase/postgres:17.6.1.171@sha256:658d1c9b09ae4f61b8e95087b6859181b4b7d6940d769cf7b605609c8aad43e9';
/** The HTTP side of the account's database. About 41 MB unpacked. */
export const POSTGREST = 'ghcr.io/supabase/postgrest:v16.6@sha256:5ce030c153500fe90ba157da4da8ba99ab51d3bc7b95e071bd0b544b67a632f7';
/** The sign-in service. About 50 MB unpacked. Only `lost_device.test.mjs` starts it. */
export const GOTRUE = 'ghcr.io/supabase/gotrue:v2.197.0@sha256:1736a63078f5922b198c4cbe50f80ab9a2d3b54fe8b7b6cfb2e9dc5dbbc12c6b';
/**
 * For a test without the sign-in service: what that leaves in the database and the migrations ask,
 * its table of sign-ins and who asks, out of one JSON setting. To be run as `supabase_admin`,
 * before them. A token of such a test names a row of the table in `session_id`.
 */
export const SIGN_INS = `create table if not exists auth.sessions (id uuid primary key, user_id uuid not null references auth.users(id) on delete cascade, created_at timestamptz default now(), user_agent text);
  alter table auth.refresh_tokens add column if not exists session_id uuid;
  grant all on auth.sessions, auth.refresh_tokens to postgres;
  create or replace function auth.uid() returns uuid language sql stable as $$ select coalesce(nullif(current_setting('request.jwt.claim.sub',true),''),(nullif(current_setting('request.jwt.claims',true),'')::jsonb->>'sub'))::uuid $$;`;
