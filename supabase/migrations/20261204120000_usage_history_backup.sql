-- Opt-in usage history backup (Settings > Account > Back up usage history on the desktop).
-- The desktop writes these with the signed-in user's token (crates/daemon/src/sync.rs):
-- gnomcode_session_meta?on_conflict=user_id,session_id and gnomcode_usage_record?on_conflict=user_id,dedup_key.
-- Usage figures only: never chat text, session titles or file paths.
-- Safe on a database where the tables already exist: nothing here drops or rewrites data.
begin;
create table if not exists public.gnomcode_session_meta (
  user_id uuid not null references auth.users(id) on delete cascade,
  session_id text not null check (char_length(session_id) between 1 and 256),
  agent text not null,
  surface text not null,
  model text,
  project_name text not null,
  started_at timestamptz not null,
  last_event_at timestamptz not null,
  primary key (user_id,session_id)
);
create table if not exists public.gnomcode_usage_record (
  user_id uuid not null references auth.users(id) on delete cascade,
  dedup_key text not null check (char_length(dedup_key) between 1 and 1024),
  desktop_id text,
  session_id text not null,
  "timestamp" timestamptz not null,
  model text not null,
  input_tokens bigint not null default 0,
  output_tokens bigint not null default 0,
  reasoning_tokens bigint not null default 0,
  cache_read_tokens bigint not null default 0,
  cache_write_5m_tokens bigint not null default 0,
  cache_write_1h_tokens bigint not null default 0,
  context_tokens bigint not null default 0,
  context_window bigint,
  cost_usd double precision not null default 0,
  cache_savings_usd double precision not null default 0,
  cost_basis text not null,
  pricing_version text not null,
  primary key (user_id,dedup_key)
);
-- Restore reads each table in time order for one user.
create index if not exists gnomcode_session_meta_user_started on public.gnomcode_session_meta (user_id,started_at);
create index if not exists gnomcode_usage_record_user_timestamp on public.gnomcode_usage_record (user_id,"timestamp");
alter table public.gnomcode_session_meta enable row level security;
alter table public.gnomcode_usage_record enable row level security;
revoke all on public.gnomcode_session_meta,public.gnomcode_usage_record from anon,authenticated;
grant select,insert,update,delete on public.gnomcode_session_meta,public.gnomcode_usage_record to authenticated;
drop policy if exists session_meta_owner on public.gnomcode_session_meta;
create policy session_meta_owner on public.gnomcode_session_meta for all to authenticated
  using ((select auth.uid())=user_id) with check ((select auth.uid())=user_id);
drop policy if exists usage_record_owner on public.gnomcode_usage_record;
create policy usage_record_owner on public.gnomcode_usage_record for all to authenticated
  using ((select auth.uid())=user_id) with check ((select auth.uid())=user_id);
comment on table public.gnomcode_session_meta is 'Opt-in usage history backup: per-session agent, model, project folder name and times. No titles, chat text or paths.';
comment on table public.gnomcode_usage_record is 'Opt-in usage history backup: per-turn token counts and cost with their trust level. No chat text.';
notify pgrst,'reload schema';
commit;
