-- Jake in the account: his messages, memory, lists, tasks, settings and files, sealed so that only
-- the person's own devices can read them (crates/core/src/jake/vault.rs). The account holds public
-- keys, counters, sizes, times and ciphertext. Nothing in Noyce uses these tables yet.
--
-- What the database enforces: rows belong to one account; whoever writes items holds the current
-- epoch and names the version it replaces; positions are given out in the order writes become
-- visible; a message counts once; sizes and counts are limited.
--
-- What it cannot enforce: it knows who is signed in, not which device the person approved. Only
-- the keys know that. `state` on a device is a note for people, never a permission. A device that
-- is signed in but not approved (a stolen password, for example) can read no content, and still can
--   - see the devices with their names, which one runs him, and when and how much is written;
--   - list itself, remove the others, and with them their sealed keys;
--   - take Jake, so the computer that runs him has to stop and take him back;
--   - replace, or mark as deleted, items and waiting messages with bytes nobody can open, add
--     such messages, fill the limits and delete files;
--   - start a key generation or replace the recovery code's copy of the key with bytes nobody can
--     open, so that writes wait until a real device starts another generation, and the code fails;
--   - delete the whole account, as anybody signed in to it can.
-- Devices notice bytes that were not sealed with Jake's key and keep their own copy. What limits
-- the damage here: a public key and a device's sealed key cannot be changed in place (a device can
-- be removed and listed again with another key, which the others notice, because they keep the key
-- they approved), items change one version at a time and only under a new epoch, which the computer
-- that runs him notices, and files cannot be written over.
--
-- Errors are for programs: the message is one word, and PT404, PT409 and PT413 become that HTTP
-- status in the Data API.
--
-- Apply after 20261218120000_credential_sync.sql; delete_my_account() is replaced below.
begin;

create table if not exists public.noyce_jake_devices (
  user_id uuid not null references auth.users(id) on delete cascade,
  id text not null check (id ~ '^[a-f0-9]{32}$'),
  kind text not null check (kind in ('computer','phone','browser')),
  name text not null check (char_length(name) between 1 and 80),
  public_key text not null check (public_key ~ '^[a-f0-9]{64}$'),
  state text not null default 'waiting' check (state in ('waiting','approved')),
  created_at timestamptz not null default now(),
  primary key (user_id,id)
);

-- One row per account: who has Jake, and the counters every write locks.
create table if not exists public.noyce_jake_holder (
  user_id uuid primary key references auth.users(id) on delete cascade,
  holder text,
  epoch bigint not null default 0,
  generation bigint not null default 0,
  position bigint not null default 0,
  items integer not null default 0,
  bytes bigint not null default 0
);

-- Jake's key, sealed once per generation for each device and for the recovery code.
create table if not exists public.noyce_jake_keys (
  user_id uuid not null,
  generation bigint not null check (generation >= 1),
  recipient text not null,
  device_id text generated always as (case when recipient <> 'recovery' then recipient end) stored,
  sender text check ((sender is null) = (recipient = 'recovery')),
  sealed bytea not null check (octet_length(sealed) between 33 and 1024),
  created_at timestamptz not null default now(),
  primary key (user_id,generation,recipient),
  foreign key (user_id) references auth.users(id) on delete cascade,
  -- Removing a device removes its sealed keys.
  foreign key (user_id,device_id) references public.noyce_jake_devices(user_id,id) on delete cascade
);
create index if not exists noyce_jake_keys_device on public.noyce_jake_keys (user_id,device_id);

create table if not exists public.noyce_jake_items (
  user_id uuid not null references auth.users(id) on delete cascade,
  name text not null check (name ~ '^[a-f0-9]{64}$'),
  version bigint not null,
  generation bigint not null,
  format integer not null check (format >= 1),
  epoch bigint not null,
  position bigint not null,
  deleted boolean not null,
  sealed bytea not null check (octet_length(sealed) between 32 and 262176),
  primary key (user_id,name),
  unique (user_id,position)
);

create table if not exists public.noyce_jake_inbox (
  user_id uuid not null references auth.users(id) on delete cascade,
  id text not null check (id ~ '^[a-f0-9]{32}$'),
  sender text not null,
  generation bigint not null,
  format integer not null check (format >= 1),
  sealed bytea check (octet_length(sealed) between 32 and 65568),
  created_at timestamptz not null default now(),
  -- The id stays after the message was taken, so sending it again does not count.
  taken_at timestamptz check ((taken_at is null) = (sealed is not null)),
  primary key (user_id,id)
);
create index if not exists noyce_jake_inbox_waiting on public.noyce_jake_inbox (user_id,created_at) where taken_at is null;

-- Listing a device makes the account's row. After the insert, so row-level security has already
-- refused a row for another account.
create or replace function public.noyce_jake_device_added()
returns trigger
language plpgsql
security definer
set search_path = ''
as $$
begin
  insert into public.noyce_jake_holder(user_id) values (new.user_id) on conflict do nothing;
  perform 1 from public.noyce_jake_holder where user_id = new.user_id for update;
  if (select count(*) from public.noyce_jake_devices where user_id = new.user_id) > 32 then
    raise exception 'full' using errcode = 'PT413';
  end if;
  return null;
end;
$$;
drop trigger if exists noyce_jake_device_added on public.noyce_jake_devices;
create trigger noyce_jake_device_added after insert on public.noyce_jake_devices
  for each row execute function public.noyce_jake_device_added();

-- A removed device that has Jake loses him, and its epoch with him.
create or replace function public.noyce_jake_device_removed()
returns trigger
language plpgsql
security definer
set search_path = ''
as $$
begin
  -- Locked first: the update alone would not see a device that is just taking him.
  perform 1 from public.noyce_jake_holder where user_id = old.user_id for update;
  update public.noyce_jake_holder set holder = null, epoch = epoch + 1
    where user_id = old.user_id and holder = old.id;
  return null;
end;
$$;
drop trigger if exists noyce_jake_device_removed on public.noyce_jake_devices;
create trigger noyce_jake_device_removed after delete on public.noyce_jake_devices
  for each row execute function public.noyce_jake_device_removed();

-- The caller's row, locked until the transaction ends. Everything that writes starts here.
create or replace function public.noyce_jake_lock()
returns public.noyce_jake_holder
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder;
begin
  select * into mine from public.noyce_jake_holder where user_id = (select auth.uid()) for update;
  if not found then
    raise exception 'not_set_up' using errcode = 'PT404';
  end if;
  return mine;
end;
$$;

-- Takes Jake if nobody took him since `p_epoch` was read (0 the first time). Answers the new epoch.
create or replace function public.noyce_jake_take(p_device text, p_epoch bigint)
returns bigint
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_lock();
begin
  if mine.epoch is distinct from p_epoch then
    raise exception 'old_epoch' using errcode = 'PT409';
  end if;
  if not exists (
    select 1 from public.noyce_jake_devices
    where user_id = mine.user_id and id = p_device and kind = 'computer'
  ) then
    raise exception 'not_a_computer' using errcode = 'PT404';
  end if;
  update public.noyce_jake_holder set holder = p_device, epoch = epoch + 1 where user_id = mine.user_id;
  return mine.epoch + 1;
end;
$$;

-- Gives Jake back. Nothing is written with this epoch any more. Too late, it does nothing.
create or replace function public.noyce_jake_release(p_epoch bigint)
returns void
language sql
security definer
set search_path = ''
as $$
  update public.noyce_jake_holder set holder = null where user_id = (select auth.uid()) and epoch = p_epoch;
$$;

-- Writes version `p_previous` + 1 of an item and answers its position. With `p_inbox` the waiting
-- message that became this item is taken in the same transaction.
--
-- Positions come from the locked row and not from a sequence: a second write gets its number only
-- after the first one is visible, so whoever read up to a position has not missed a lower one.
create or replace function public.noyce_jake_put(
  p_epoch bigint, p_name text, p_previous bigint, p_generation bigint, p_format integer,
  p_deleted boolean, p_sealed bytea, p_inbox text default null
)
returns bigint
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_lock();
  there record;
  known boolean;
  items_after integer;
  bytes_after bigint;
begin
  if mine.holder is null or mine.epoch is distinct from p_epoch then
    raise exception 'old_epoch' using errcode = 'PT409';
  end if;
  if mine.generation is distinct from p_generation then
    raise exception 'old_generation' using errcode = 'PT409';
  end if;
  select version, format, octet_length(sealed) as size into there
    from public.noyce_jake_items where user_id = mine.user_id and name = p_name;
  known := found;
  if (case when known then there.version else 0 end) is distinct from p_previous then
    raise exception 'wrong_version' using errcode = 'PT409';
  end if;
  if known and there.format > p_format then
    raise exception 'newer_format' using errcode = 'PT409';
  end if;
  items_after := mine.items + (case when known then 0 else 1 end);
  bytes_after := mine.bytes + octet_length(p_sealed) - (case when known then there.size else 0 end);
  -- 50,000 items and 64 MiB. A full account can still change items for smaller ones.
  if (items_after > mine.items and items_after > 50000) or (bytes_after > mine.bytes and bytes_after > 67108864) then
    raise exception 'full' using errcode = 'PT413';
  end if;
  insert into public.noyce_jake_items(user_id,name,version,generation,format,epoch,position,deleted,sealed)
    values (mine.user_id,p_name,p_previous + 1,p_generation,p_format,p_epoch,mine.position + 1,p_deleted,p_sealed)
    on conflict (user_id,name) do update set version = excluded.version, generation = excluded.generation,
      format = excluded.format, epoch = excluded.epoch, position = excluded.position,
      deleted = excluded.deleted, sealed = excluded.sealed;
  if p_inbox is not null then
    update public.noyce_jake_inbox set taken_at = now(), sealed = null
      where user_id = mine.user_id and id = p_inbox and taken_at is null;
    if not found then
      raise exception 'already_taken' using errcode = 'PT409';
    end if;
  end if;
  update public.noyce_jake_holder set position = mine.position + 1, items = items_after, bytes = bytes_after
    where user_id = mine.user_id;
  return mine.position + 1;
end;
$$;

-- Leaves a message for Jake. False when it is there already, also after it was taken.
create or replace function public.noyce_jake_send(
  p_device text, p_id text, p_generation bigint, p_format integer, p_sealed bytea
)
returns boolean
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_lock();
begin
  if exists (select 1 from public.noyce_jake_inbox where user_id = mine.user_id and id = p_id) then
    return false;
  end if;
  if not exists (select 1 from public.noyce_jake_devices where user_id = mine.user_id and id = p_device) then
    raise exception 'unknown_device' using errcode = 'PT404';
  end if;
  if mine.generation is distinct from p_generation then
    raise exception 'old_generation' using errcode = 'PT409';
  end if;
  -- Ids are kept for 90 days. A device gives up on a message long before that.
  delete from public.noyce_jake_inbox where user_id = mine.user_id and taken_at < now() - interval '90 days';
  if (select count(*) from public.noyce_jake_inbox where user_id = mine.user_id and taken_at is null) >= 1000
    or (select count(*) from public.noyce_jake_inbox where user_id = mine.user_id) >= 20000 then
    raise exception 'full' using errcode = 'PT413';
  end if;
  insert into public.noyce_jake_inbox(user_id,id,sender,generation,format,sealed)
    values (mine.user_id,p_id,p_device,p_generation,p_format,p_sealed);
  return true;
end;
$$;

-- Adds sealed keys: {"<device id>": "<hex>", "recovery": "<hex>"}. `p_start` begins the generation
-- after the current one, which only one device can do; from then on nothing is written with an
-- older one. To remove a device, start a generation for the others first and delete it then.
create or replace function public.noyce_jake_put_keys(p_sender text, p_generation bigint, p_start boolean, p_sealed jsonb)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_lock();
  added integer;
begin
  if not exists (select 1 from public.noyce_jake_devices where user_id = mine.user_id and id = p_sender) then
    raise exception 'unknown_device' using errcode = 'PT404';
  end if;
  if (case when p_start then p_generation = mine.generation + 1 else p_generation between 1 and mine.generation end) is not true then
    raise exception 'old_generation' using errcode = 'PT409';
  end if;
  insert into public.noyce_jake_keys as old (user_id,generation,recipient,sender,sealed)
    select mine.user_id, p_generation, e.key, case when e.key <> 'recovery' then p_sender end, decode(e.value,'hex')
    from jsonb_each_text(p_sealed) as e(key,value)
    -- A new recovery code replaces the old one. A device's key is never replaced.
    on conflict (user_id,generation,recipient) do update set sealed = excluded.sealed, created_at = now()
      where old.recipient = 'recovery';
  get diagnostics added = row_count;
  if added = 0 or added <> (select count(*) from jsonb_object_keys(p_sealed)) then
    raise exception 'already_sealed' using errcode = 'PT409';
  end if;
  if (select count(*) from public.noyce_jake_keys where user_id = mine.user_id) > 4096 then
    raise exception 'full' using errcode = 'PT413';
  end if;
  if p_start then
    update public.noyce_jake_holder set generation = p_generation where user_id = mine.user_id;
  end if;
end;
$$;

-- Everybody reads their own rows. Only devices are written directly: listed, renamed, removed.
alter table public.noyce_jake_devices enable row level security;
alter table public.noyce_jake_holder enable row level security;
alter table public.noyce_jake_keys enable row level security;
alter table public.noyce_jake_items enable row level security;
alter table public.noyce_jake_inbox enable row level security;
revoke all on public.noyce_jake_devices, public.noyce_jake_holder, public.noyce_jake_keys,
  public.noyce_jake_items, public.noyce_jake_inbox from anon, authenticated;
grant select on public.noyce_jake_devices, public.noyce_jake_holder, public.noyce_jake_keys,
  public.noyce_jake_items, public.noyce_jake_inbox to authenticated;
grant insert (user_id,id,kind,name,public_key), update (name,state), delete on public.noyce_jake_devices to authenticated;
drop policy if exists jake_device_owner on public.noyce_jake_devices;
create policy jake_device_owner on public.noyce_jake_devices for all to authenticated
  using ((select auth.uid()) = user_id) with check ((select auth.uid()) = user_id);
drop policy if exists jake_holder_owner on public.noyce_jake_holder;
create policy jake_holder_owner on public.noyce_jake_holder for select to authenticated using ((select auth.uid()) = user_id);
drop policy if exists jake_key_owner on public.noyce_jake_keys;
create policy jake_key_owner on public.noyce_jake_keys for select to authenticated using ((select auth.uid()) = user_id);
drop policy if exists jake_item_owner on public.noyce_jake_items;
create policy jake_item_owner on public.noyce_jake_items for select to authenticated using ((select auth.uid()) = user_id);
drop policy if exists jake_inbox_owner on public.noyce_jake_inbox;
create policy jake_inbox_owner on public.noyce_jake_inbox for select to authenticated using ((select auth.uid()) = user_id);

-- Sealed files, <account>/<file id>, at most 15 MiB and what sealing adds. Storage checks the size.
insert into storage.buckets(id,name,public,file_size_limit)
  values ('noyce-jake-files','noyce-jake-files',false,15728672)
  on conflict (id) do update set public = false, file_size_limit = excluded.file_size_limit;

-- Whether the caller may add this file: its own folder, an account that has devices, and room left
-- (1,000 files, 300 MiB). Storage asks before it knows the size and does not lock, so files sent at
-- the same moment can each go over the total by themselves.
create or replace function public.noyce_jake_file_fits(p_name text)
returns boolean
language sql
stable
security definer
set search_path = ''
as $$
  select p_name ~ ('^' || (select auth.uid())::text || '/[a-f0-9]{32}$')
    and exists (select 1 from public.noyce_jake_devices where user_id = (select auth.uid()))
    -- A range, so the index on bucket and name is used: '0' is the character after '/'.
    and (
      select count(*) < 1000 and coalesce(sum((metadata->>'size')::bigint),0) < 314572800
      from storage.objects where bucket_id = 'noyce-jake-files'
        and name collate "C" > (select auth.uid())::text || '/' and name collate "C" < (select auth.uid())::text || '0'
    );
$$;
drop policy if exists jake_file_read on storage.objects;
create policy jake_file_read on storage.objects for select to authenticated
  using (bucket_id = 'noyce-jake-files' and (storage.foldername(name))[1] = (select auth.uid())::text);
drop policy if exists jake_file_add on storage.objects;
create policy jake_file_add on storage.objects for insert to authenticated
  with check (bucket_id = 'noyce-jake-files' and public.noyce_jake_file_fits(name));
-- No update policy: a file is never written over.
drop policy if exists jake_file_delete on storage.objects;
create policy jake_file_delete on storage.objects for delete to authenticated
  using (bucket_id = 'noyce-jake-files' and (storage.foldername(name))[1] = (select auth.uid())::text);

revoke all on function public.noyce_jake_device_added(), public.noyce_jake_device_removed(), public.noyce_jake_lock()
  from public, anon, authenticated;
revoke all on function public.noyce_jake_take(text,bigint), public.noyce_jake_release(bigint),
  public.noyce_jake_put(bigint,text,bigint,bigint,integer,boolean,bytea,text),
  public.noyce_jake_send(text,text,bigint,integer,bytea), public.noyce_jake_put_keys(text,bigint,boolean,jsonb),
  public.noyce_jake_file_fits(text) from public, anon;
grant execute on function public.noyce_jake_take(text,bigint), public.noyce_jake_release(bigint),
  public.noyce_jake_put(bigint,text,bigint,bigint,integer,boolean,bytea,text),
  public.noyce_jake_send(text,text,bigint,integer,bytea), public.noyce_jake_put_keys(text,bigint,boolean,jsonb),
  public.noyce_jake_file_fits(text) to authenticated;

comment on table public.noyce_jake_devices is 'Devices that may read Jake once the person approved them: name, kind and public key. No secrets. state is a note, not a permission.';
comment on table public.noyce_jake_holder is 'Which computer runs Jake, and the epoch, key generation, position and size counters of the account.';
comment on table public.noyce_jake_keys is 'Jake''s key, sealed for one device or the recovery code each. The server cannot open it.';
comment on table public.noyce_jake_items is 'Jake''s messages, memory, lists, tasks and settings. Names are keyed hashes and content is ciphertext.';
comment on table public.noyce_jake_inbox is 'Messages waiting for the computer that runs Jake. Ciphertext only; emptied when taken.';

-- Delete my account also clears Jake (same function as 20261218120000, plus five tables and files).
-- SQL removes only the entries of files. The sealed bytes behind them go when they are deleted
-- through the Storage API, which has to happen before this is called.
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
  -- Storage refuses deletes in SQL unless this is set; it is set back right after.
  perform set_config('storage.allow_delete_query','true',true);
  delete from storage.objects where bucket_id = 'noyce-jake-files'
    and name collate "C" > me::text || '/' and name collate "C" < me::text || '0';
  perform set_config('storage.allow_delete_query','false',true);
  delete from public.noyce_jake_inbox where user_id = me;
  delete from public.noyce_jake_items where user_id = me;
  delete from public.noyce_jake_keys where user_id = me;
  delete from public.noyce_jake_devices where user_id = me;
  delete from public.noyce_jake_holder where user_id = me;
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
