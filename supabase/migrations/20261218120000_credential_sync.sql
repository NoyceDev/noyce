-- Sign-in sync between your own Noyce hosts (Settings > Machines > Sign-in sync).
-- The account holds public keys, version numbers and ciphertext only: each agent sign-in is
-- sealed on the host that sends it, once for every host that receives it, and only that host can
-- open it. Hosts write these with the signed-in user's token (crates/daemon/src/credential_sync.rs):
-- noyce_credential_hosts?on_conflict=user_id,id, and noyce_credential_items with a version filter,
-- so a renewal lands only on the version it replaces (compare-and-swap).
-- Run once in the SQL editor. Noyce keeps working without it; sign-in sync then says it is not set up.
-- Apply after 20261101160844_account_wide_remote_access.sql (spawnt_desktops) and
-- 20261204120100_delete_my_account.sql (replaced below to clear these tables too).
begin;

create table if not exists public.noyce_credential_hosts (
  user_id uuid not null,
  id text not null check (id ~ '^[a-f0-9]{32}$'),
  public_key text not null check (public_key ~ '^[a-f0-9]{64}$'),
  items text[] not null default '{}' check (items <@ array['claude-code','codex','antigravity','opencode']),
  -- Hosts pin this with the key: a host removed and listed again must be approved again.
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  primary key (user_id,id),
  -- Removing a desktop from the account also removes its sign-in sync key.
  foreign key (user_id,id) references public.spawnt_desktops(user_id,id) on delete cascade
);

-- Envelope map: host id -> {salt, ciphertext}, at most 16 hosts, each sign-in at most 64 KiB.
create or replace function public.noyce_credential_envelopes_valid(envelopes jsonb)
returns boolean
language sql
immutable
set search_path = ''
as $$
  select jsonb_typeof(envelopes) = 'object'
    and (select count(*) from jsonb_object_keys(envelopes)) <= 16
    and not exists (
      select 1 from jsonb_each(envelopes) as e(key, value)
      where e.key !~ '^[a-f0-9]{32}$'
        or jsonb_typeof(e.value) <> 'object'
        or coalesce(e.value->>'salt', '') !~ '^[a-f0-9]{32}$'
        or coalesce(e.value->>'ciphertext', '') !~ '^[a-f0-9]+$'
        or length(e.value->>'ciphertext') not between 34 and 131104
        or length(e.value->>'ciphertext') % 2 <> 0
        or (select count(*) from jsonb_object_keys(e.value)) <> 2
    );
$$;

create table if not exists public.noyce_credential_items (
  user_id uuid not null references auth.users(id) on delete cascade,
  item text not null check (item in ('claude-code','codex','antigravity','opencode')),
  version bigint not null check (version >= 1),
  source_id text not null check (source_id ~ '^[a-f0-9]{32}$'),
  envelopes jsonb not null default '{}'::jsonb check (public.noyce_credential_envelopes_valid(envelopes)),
  updated_at timestamptz not null default now(),
  primary key (user_id,item)
);

-- Only listed hosts publish, and only listed hosts get envelopes: an envelope for a host removed
-- while a write was on its way is dropped here, so a removed host cannot get a later renewal.
create or replace function public.noyce_credential_item_guard()
returns trigger
language plpgsql
set search_path = ''
as $$
begin
  if (tg_op = 'INSERT' or new.version is distinct from old.version)
    and not exists (
      select 1 from public.noyce_credential_hosts h
      where h.user_id = new.user_id and h.id = new.source_id
    ) then
    raise exception 'This host is not in sign-in sync.' using errcode = '23503';
  end if;
  new.envelopes := coalesce((
    select jsonb_object_agg(e.key, e.value)
    from jsonb_each(new.envelopes) as e(key, value)
    where exists (
      select 1 from public.noyce_credential_hosts h
      where h.user_id = new.user_id and h.id = e.key
    )
  ), '{}'::jsonb);
  return new;
end;
$$;
drop trigger if exists noyce_credential_item_guard on public.noyce_credential_items;
create trigger noyce_credential_item_guard before insert or update on public.noyce_credential_items
  for each row execute function public.noyce_credential_item_guard();
revoke all on function public.noyce_credential_item_guard() from public, anon, authenticated;

-- Revocation: a host that leaves sign-in sync (or is removed from the account) loses its envelopes
-- at once, so it cannot pick up later renewals. The version stays: other hosts' envelopes are unchanged.
create or replace function public.noyce_credential_host_removed()
returns trigger
language plpgsql
set search_path = ''
as $$
begin
  update public.noyce_credential_items
    set envelopes = envelopes - old.id
    where user_id = old.user_id and envelopes ? old.id;
  return old;
end;
$$;
drop trigger if exists noyce_credential_host_removed on public.noyce_credential_hosts;
create trigger noyce_credential_host_removed after delete on public.noyce_credential_hosts
  for each row execute function public.noyce_credential_host_removed();
revoke all on function public.noyce_credential_host_removed() from public, anon, authenticated;

alter table public.noyce_credential_hosts enable row level security;
alter table public.noyce_credential_items enable row level security;
revoke all on public.noyce_credential_hosts, public.noyce_credential_items from anon, authenticated;
grant select, insert, update, delete on public.noyce_credential_hosts, public.noyce_credential_items to authenticated;
drop policy if exists credential_host_owner on public.noyce_credential_hosts;
create policy credential_host_owner on public.noyce_credential_hosts for all to authenticated
  using ((select auth.uid()) = user_id) with check ((select auth.uid()) = user_id);
drop policy if exists credential_item_owner on public.noyce_credential_items;
create policy credential_item_owner on public.noyce_credential_items for all to authenticated
  using ((select auth.uid()) = user_id) with check ((select auth.uid()) = user_id);
comment on table public.noyce_credential_hosts is 'Opt-in sign-in sync: each host''s public key and which agent sign-ins it syncs. No secrets.';
comment on table public.noyce_credential_items is 'Opt-in sign-in sync: per-agent version and end-to-end encrypted envelopes. Ciphertext only; the server cannot read sign-ins.';

-- Delete my account also clears sign-in sync (same function as 20261204120100, plus two tables).
create or replace function public.delete_my_account()
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  me uuid := (select auth.uid());
begin
  if me is null then
    raise exception 'Sign in to delete your account.' using errcode = '42501';
  end if;
  delete from public.noyce_credential_items where user_id = me;
  delete from public.noyce_credential_hosts where user_id = me;
  delete from public.gnomcode_push_delivery where user_id = me;
  delete from public.gnomcode_push_subscription where user_id = me;
  delete from public.gnomcode_usage_record where user_id = me;
  delete from public.gnomcode_session_meta where user_id = me;
  delete from public.spawnt_device_requests where user_id = me;
  delete from public.spawnt_desktops where user_id = me;
  -- Also removes the sign-in's identities, sessions and refresh tokens (they cascade).
  delete from auth.users where id = me;
end;
$$;
revoke all on function public.delete_my_account() from public, anon;
grant execute on function public.delete_my_account() to authenticated;

notify pgrst,'reload schema';
commit;
